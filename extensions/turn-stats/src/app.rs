//! Follows the turns of a run: times each response, records its stats, and shows banners.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use pi_ext_clock::now_ms;
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{Snapshot, Subscription};

use crate::config::{self, Config, FIELDS, Measure, NAME, Placement, Show, Style, View};
use crate::format::{Extras, banner, done_notice};
use crate::meter::{self, Meter};
use crate::price::{self, Price};
use crate::stats::{Cost, ENTRY, Source, Stats, Tokens};

/// The event for other extensions, with the JSON of [`Stats::to_json`] for each turn.
pub const TELEMETRY: &str = "turn:telemetry";
/// Channels on which other extensions report what a turn really cost: `{ turnIndex, costUsd }`.
const BILLS: [&str; 2] = ["turn:billed-cost", "neuralwatt:turn-energy"];

/// APIs of agents that run their own tools inside one response.
const AGENT_APIS: [&str; 2] = ["acp", "antigravity-acp"];
/// A model API without raw events.
const CURSOR_API: &str = "cursor-agent";

/// The raw events of the provider, one per chunk.
pub const RAW: &str = "provider_stream_event";
/// The whole message so far with every chunk, so it is only for providers without raw events.
pub const UPDATES: &str = "message_update";

/// pi's delivery of a burst is about this many times slower than its fastest round trip.
const BURST_FACTOR: u32 = 4;
const MIN_FLOOR: Duration = Duration::from_millis(1);
const MAX_FLOOR: Duration = Duration::from_millis(10);

/// Entries to look at for the last stats, from the leaf up.
const MAX_RESTORE_STEPS: usize = 256;

/// Several turns whose last one can still get another cost.
#[derive(Default)]
struct Sum {
    before: Stats,
    last: Stats,
}

impl Sum {
    fn push(&mut self, turn: Stats) {
        let last = std::mem::replace(&mut self.last, turn);
        if last.turns > 0 {
            self.before.add(&last);
        }
    }

    fn total(&self) -> Stats {
        let mut total = self.before.clone();
        total.add(&self.last);
        total
    }

    fn turns(&self) -> u32 {
        self.before.turns + self.last.turns
    }
}

/// The response that streams now.
struct Response {
    meter: Meter,
    index: Option<u64>,
    /// pi sends the raw provider events of this response, so message updates add nothing.
    raw: bool,
    /// The raw events that follow belong to another request.
    ended: bool,
}

struct State {
    config: Config,
    /// The shortest mean gap between chunks that pi's delivery cannot explain.
    floor: Duration,
    response: Option<Response>,
    /// The turns since the prompt; empty between runs.
    run: Sum,
    /// The turns since the last banner.
    batch: Sum,
    /// A banner of this run was shown.
    shown: bool,
    last: Option<Stats>,
    last_index: Option<u64>,
    /// This session's provider sends no raw events.
    without_raw: bool,
    /// The chunk events that pi sends; a subscription lasts as long as the session.
    subscribed: Vec<&'static str>,
    popup: u64,
    prices: HashMap<String, Option<Price>>,
}

#[derive(Clone)]
pub struct App(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    bills: tokio::sync::Mutex<Vec<Subscription>>,
}

impl Default for App {
    fn default() -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new(State {
                config: Config::default(),
                floor: MIN_FLOOR,
                response: None,
                run: Sum::default(),
                batch: Sum::default(),
                shown: false,
                last: None,
                last_index: None,
                without_raw: false,
                subscribed: Vec::new(),
                popup: 0,
                prices: HashMap::new(),
            }),
            bills: tokio::sync::Mutex::default(),
        }))
    }
}

struct Bill {
    index: Option<u64>,
    usd: f64,
}

impl Bill {
    fn read(data: &Value) -> Option<Self> {
        let usd = data.get("costUsd")?.as_f64().filter(|usd| *usd >= 0.0)?;
        let index = data.get("turnIndex").and_then(Value::as_u64);
        Some(Self { index, usd })
    }

    fn is_for(&self, turn: Option<u64>) -> bool {
        self.index.is_none() || self.index == turn
    }
}

pub fn in_tui(snapshot: &Snapshot) -> bool {
    snapshot.mode.as_deref() == Some("tui")
}

impl App {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("turn-stats state")
    }

    /// Reads the config files again, so edits apply from the next run on.
    pub fn reload(&self, host: &Host) -> Config {
        let config = config::load(&host.agent_dir(), &host.cwd());
        self.state().config = config.clone();
        config
    }

    /// Runs once, in the background: listens for bills and measures pi's round trip.
    pub async fn start(&self, host: &Host) -> Result<()> {
        for channel in BILLS {
            let subscription = host.subscribe(channel).await?;
            self.0.bills.lock().await.push(subscription);
        }
        let mut fastest = MAX_FLOOR;
        for _ in 0..3 {
            let sent = Instant::now();
            host.call("thinking.get", json!({})).await?;
            fastest = fastest.min(sent.elapsed());
        }
        self.state().floor = (fastest * BURST_FACTOR).clamp(MIN_FLOOR, MAX_FLOOR);
        Ok(())
    }

    /// The bills that have arrived. pi sends a bill before the event that follows it, so the
    /// handler of that event finds it here.
    async fn arrived_bills(&self) -> Vec<Bill> {
        let mut bills = Vec::new();
        for subscription in self.0.bills.lock().await.iter_mut() {
            while let Some(Some(data)) = now_or_never(subscription.recv()) {
                bills.extend(Bill::read(&data));
            }
        }
        bills
    }

    pub async fn turn_start(&self, ev: &EventCtx) -> Result<()> {
        let started = Instant::now();
        self.apply_late_bills(ev.host()).await?;
        let new_run = self.state().run.turns() == 0;
        if new_run {
            self.reload(ev.host());
        }
        let api = ev.snapshot().model.as_ref().and_then(|m| m.api.as_deref());
        let subscribe = {
            let mut state = self.state();
            let meter = Meter::new(started, state.config.stall_after);
            state.response = Some(Response {
                meter,
                index: ev.get("turnIndex").and_then(Value::as_u64),
                raw: false,
                ended: false,
            });
            let agent = api.is_some_and(|api| AGENT_APIS.contains(&api));
            let updates = agent || api == Some(CURSOR_API) || state.without_raw;
            let wanted = match state.config.measure {
                Measure::Off => None,
                Measure::Models if agent => None,
                _ if updates => Some(UPDATES),
                _ => Some(RAW),
            };
            let new = wanted.filter(|event| !state.subscribed.contains(event));
            state.subscribed.extend(new);
            new
        };
        if let Some(event) = subscribe {
            ev.host().subscribe_events(&[event]).await?;
        }
        Ok(())
    }

    /// Runs for every chunk of a response.
    pub fn raw_event(&self, ev: &EventCtx) {
        let now = Instant::now();
        let Some(data) = ev.get("data") else { return };
        let (chunk, end) = (meter::raw_chunk(data), meter::raw_end(data));
        if let Some(response) = &mut self.state().response
            && !response.ended
        {
            response.raw = true;
            response.ended = end;
            if let Some(chunk) = chunk {
                response.meter.chunk(chunk, now);
            }
        }
    }

    pub fn message_update(&self, ev: &EventCtx) {
        let now = Instant::now();
        let kind = ev.event().pointer("/assistantMessageEvent/type");
        let chunk = kind.and_then(Value::as_str).and_then(meter::update_chunk);
        if let (Some(chunk), Some(response)) = (chunk, &mut self.state().response)
            && !response.raw
        {
            response.meter.chunk(chunk, now);
        }
    }

    pub async fn turn_end(&self, ev: &EventCtx) -> Result<()> {
        let bills = self.arrived_bills().await;
        let Some(response) = self.state().response.take() else {
            return Ok(());
        };
        let Some(message) = ev.get("message").filter(|m| m["role"] == "assistant") else {
            return Ok(());
        };
        let tokens = Tokens::from_usage(&message["usage"]);
        let failed = matches!(message["stopReason"].as_str(), Some("error" | "aborted"));
        if failed && tokens.output == 0 {
            return Ok(());
        }
        let agent = message["api"]
            .as_str()
            .is_some_and(|api| AGENT_APIS.contains(&api));
        let mut stats = Stats {
            provider: message["provider"].as_str().unwrap_or_default().to_owned(),
            model: message["model"].as_str().unwrap_or_default().to_owned(),
            tokens,
            total_ms: meter::ms(response.meter.started().elapsed()),
            turns: 1,
            timestamp: now_ms(),
            ..Stats::default()
        };
        {
            let mut state = self.state();
            let mut timing = response
                .meter
                .finish(tokens.output, tokens.reasoning, state.floor);
            if agent {
                // The agent ran its tools in these pauses.
                (timing.stall_ms, timing.stalls) = (0.0, 0);
            }
            stats.set_timing(timing);
            let silent = !response.raw && response.meter.is_empty() && tokens.output > 0;
            state.without_raw |= silent && !agent && state.subscribed.contains(&RAW);
        }
        stats.generation_ms = message["durationMs"]
            .as_f64()
            .or(stats.stream_ms)
            .unwrap_or(0.0);
        let bill = bills.iter().rfind(|bill| bill.is_for(response.index));
        stats.cost = match bill {
            Some(bill) => Some(Cost::total_only(bill.usd, Source::Billed, tokens.total())),
            None => self.cost(ev, message, &tokens).await,
        };
        self.record(ev.host(), &stats)?;

        let due = {
            let mut state = self.state();
            state.last_index = response.index;
            state.run.push(stats.clone());
            state.batch.push(stats);
            let view = state.config.view(in_tui(ev.snapshot())).clone();
            let due = view.show == Show::Turns
                && ev.snapshot().has_ui
                && state.batch.turns() >= view.every;
            state.shown |= due;
            due.then(|| (std::mem::take(&mut state.batch).total(), view))
        };
        if let Some((stats, view)) = due {
            self.show(ev, &stats, &view, false).await?;
        }
        Ok(())
    }

    /// Writes the session entry and tells other extensions. Notifications keep their order and
    /// need no round trip, so the turn does not wait for them.
    fn record(&self, host: &Host, stats: &Stats) -> Result<()> {
        let data = stats.to_json();
        let entry = json!({ "customType": ENTRY, "data": data });
        host.notify("session.appendEntry", entry)?;
        let event = json!({ "channel": TELEMETRY, "data": data });
        host.notify("events.emit", event)?;
        self.state().last = Some(stats.clone());
        Ok(())
    }

    /// What the provider or pi's price list says, else an estimate from the model name.
    async fn cost(&self, ev: &EventCtx, message: &Value, tokens: &Tokens) -> Option<Cost> {
        let cost = &message["usage"]["cost"];
        let usd = |key: &str| cost[key].as_f64().unwrap_or(0.0);
        if usd("total") > 0.0 {
            let provider = cost["totalFromProvider"] == true;
            return Some(Cost {
                parts: ["input", "output", "cacheRead", "cacheWrite"].map(usd),
                total: usd("total"),
                source: if provider {
                    Source::Provider
                } else {
                    Source::List
                },
                tokens: tokens.total(),
            });
        }
        if tokens.total() == 0 {
            return None;
        }
        let (provider, id) = (message["provider"].as_str()?, message["model"].as_str()?);
        let model = ev.snapshot().model.as_ref().filter(|m| m.id == id);
        if price::is_free(id, model.and_then(|m| m.base_url.as_deref())) {
            return None;
        }
        let key = format!("{provider}/{id}");
        let known = self.state().prices.get(&key).copied();
        let price = match known {
            Some(price) => price,
            None => {
                let mut names: Vec<&str> = message["responseModel"].as_str().into_iter().collect();
                names.push(id);
                names.extend(model.and_then(|m| m.name.as_deref()));
                let price = price::estimate(ev.host(), &names).await;
                self.state().prices.insert(key, price);
                price
            }
        };
        price.map(|price| price.cost(tokens))
    }

    /// A bill can arrive after the turn when its extension handles `turn_end` after this one. The
    /// turn then gets a second entry, which replaces the first one in exports.
    async fn apply_late_bills(&self, host: &Host) -> Result<()> {
        let bills = self.arrived_bills().await;
        let revised = {
            let mut state = self.state();
            let index = state.last_index;
            let bill = bills.iter().rfind(|bill| bill.is_for(index));
            match (bill, state.run.last.cost.map(|cost| cost.source)) {
                (None, _) | (_, Some(Source::Billed)) => return Ok(()),
                _ if state.run.last.turns == 0 => return Ok(()),
                (Some(bill), _) => {
                    let tokens = state.run.last.tokens.total();
                    let cost = Some(Cost::total_only(bill.usd, Source::Billed, tokens));
                    state.run.last.cost = cost;
                    if state.batch.last.turns > 0 {
                        state.batch.last.cost = cost;
                    }
                    state.run.last.clone()
                }
            }
        };
        self.record(host, &revised)
    }

    pub async fn settled(&self, ev: &EventCtx) -> Result<()> {
        self.apply_late_bills(ev.host()).await?;
        let aborted = ev.get("aborted") == Some(&Value::Bool(true));
        let tui = in_tui(ev.snapshot());
        let (run, shown, view) = {
            let mut state = self.state();
            state.response = None;
            let run = std::mem::take(&mut state.run);
            let shown = std::mem::take(&mut state.shown);
            (run, shown, state.config.view(tui).clone())
        };
        if run.turns() == 0 || !ev.snapshot().has_ui {
            return Ok(());
        }
        let done = view.done && !aborted;
        match view.show {
            Show::Off => Ok(()),
            Show::Idle => self.show(ev, &run.total(), &view, done).await,
            Show::Turns if !done || !shown => Ok(()),
            // The TUI replaces the banner of the turn in place; a client would show it twice.
            Show::Turns if !tui && run.turns() == 1 => {
                self.place(ev.host(), &view, done_notice(&view, now_ms()))
            }
            Show::Turns => self.show(ev, &run.total(), &view, done).await,
        }
    }

    async fn show(&self, ev: &EventCtx, stats: &Stats, view: &View, done: bool) -> Result<()> {
        let extras = Extras { done, at: now_ms() };
        let theme = match view.style {
            Style::Color if in_tui(ev.snapshot()) => ev.host().theme().await.ok(),
            _ => None,
        };
        let text = banner(stats, view, extras, theme.as_ref());
        self.place(ev.host(), view, text)
    }

    fn place(&self, host: &Host, view: &View, text: String) -> Result<()> {
        match view.placement {
            Placement::Chat => host.notify("ui.notify", json!({ "message": text, "type": "info" })),
            Placement::Status => host.notify("ui.setStatus", json!({ "key": NAME, "text": text })),
            Placement::Popup => {
                set_popup(host, Some(text))?;
                let (popup, limit) = {
                    let mut state = self.state();
                    state.popup += 1;
                    (state.popup, state.config.popup)
                };
                let (app, host) = (self.clone(), host.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(limit).await;
                    if app.state().popup == popup {
                        let _ = set_popup(&host, None);
                    }
                });
                Ok(())
            }
        }
    }

    /// Takes the banner off the status line and the space above the editor.
    pub fn clear(&self, host: &Host) -> Result<()> {
        self.state().popup += 1;
        set_popup(host, None)?;
        host.notify("ui.setStatus", json!({ "key": NAME, "text": null }))
    }

    /// Forgets the turns of the branch that was left.
    pub fn reset(&self) {
        let mut state = self.state();
        (state.run, state.batch, state.shown) = Default::default();
        (state.response, state.last, state.last_index) = (None, None, None);
    }

    /// Shows the last stats of the branch that ends at `leaf`, or at the current leaf.
    pub async fn restore(&self, host: &Host, leaf: Option<String>) -> Result<()> {
        let Some(snapshot) = host.snapshot().filter(|s| s.has_ui) else {
            return Ok(());
        };
        let view = self.reload(host).view(in_tui(&snapshot)).clone();
        if !view.restore || view.show == Show::Off {
            return Ok(());
        }
        match self.last(host, leaf).await? {
            Some(Last::Stats(stats)) => {
                let extras = Extras {
                    done: false,
                    at: stats.timestamp,
                };
                let theme = match view.style {
                    Style::Color => host.theme().await.ok(),
                    _ => None,
                };
                self.place(host, &view, banner(&stats, &view, extras, theme.as_ref()))
            }
            Some(Last::Text(text)) => self.place(host, &view, text),
            None => Ok(()),
        }
    }

    /// `/turn-stats`: every number of the last turn.
    pub async fn report(&self, host: &Host) -> Result<()> {
        let known = self.state().last.clone();
        let known = known.map(|stats| Last::Stats(Box::new(stats)));
        let last = match known {
            Some(last) => Some(last),
            None => self.last(host, None).await?,
        };
        let text = match last {
            Some(Last::Stats(stats)) => {
                let tui = host.snapshot().is_some_and(|s| in_tui(&s));
                let view = View {
                    fields: FIELDS.map(|(field, _, _)| field).to_vec(),
                    timestamps: true,
                    ..self.reload(host).view(tui).clone()
                };
                let extras = Extras {
                    done: false,
                    at: stats.timestamp,
                };
                banner(&stats, &view, extras, None)
            }
            Some(Last::Text(text)) => text,
            None => "No turn stats in this session yet.".into(),
        };
        host.notify_info(text).await
    }

    /// Walks up from the leaf, so a long session is not copied to read its last entry.
    async fn last(&self, host: &Host, leaf: Option<String>) -> Result<Option<Last>> {
        const SESSION: &str = "ctx.sessionManager";
        let mut next = match leaf {
            Some(leaf) => Some(leaf),
            None => {
                let leaf = host.pi_call(SESSION, "getLeafId", Vec::new()).await?;
                leaf.as_str().map(str::to_owned)
            }
        };
        for _ in 0..MAX_RESTORE_STEPS {
            let Some(id) = next else { break };
            let entry = host.pi_call(SESSION, "getEntry", vec![json!(id)]).await?;
            if entry["type"] == "custom" && entry["customType"] == ENTRY {
                let data = &entry["data"];
                if let Some(stats) = Stats::from_json(data) {
                    // A turn that ended meanwhile is newer.
                    self.state().last.get_or_insert_with(|| stats.clone());
                    return Ok(Some(Last::Stats(Box::new(stats))));
                }
                // Entries of old pi-tps versions hold the banner itself.
                if let Some(text) = data["message"].as_str() {
                    return Ok(Some(Last::Text(text.to_owned())));
                }
            }
            next = entry["parentId"].as_str().map(str::to_owned);
        }
        Ok(None)
    }
}

enum Last {
    Stats(Box<Stats>),
    Text(String),
}

fn set_popup(host: &Host, text: Option<String>) -> Result<()> {
    let lines = text.map(|text| vec![format!(" {text}")]);
    let params = json!({ "key": NAME, "lines": lines, "placement": "aboveEditor" });
    host.notify("ui.setWidget", params)
}

/// Polls `future` once.
fn now_or_never<F: Future>(future: F) -> Option<F::Output> {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut context) {
        std::task::Poll::Ready(output) => Some(output),
        std::task::Poll::Pending => None,
    }
}
