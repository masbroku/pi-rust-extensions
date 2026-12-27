//! The extension against an in-memory pi.

use std::path::PathBuf;
use std::time::Duration;

use pi_ext_sdk::serde_json::{Value, json};
use pi_ext_sdk::test_util::TestHost;

struct Pi {
    host: TestHost,
    next: u64,
    calls: Vec<(String, Value)>,
    /// The session, oldest first; `session.appendEntry` does not add to it.
    entries: Vec<Value>,
    models: Value,
    /// Answers of `ui.select`: the option that contains the text, else none.
    answers: Vec<&'static str>,
    ctx: Value,
    dir: PathBuf,
}

impl Pi {
    async fn start(label: &str, mode: &str, config: Value, entries: Vec<Value>) -> Self {
        let dir =
            std::env::temp_dir().join(format!("pi-turn-stats-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ext")).unwrap();
        std::fs::write(dir.join("ext/turn-stats.json"), config.to_string()).unwrap();
        let path = dir.display().to_string();
        let mut pi = Self {
            host: TestHost::start(pi_ext_turn_stats::extension())
                .cwd(path.clone())
                .agent_dir(path.clone()),
            next: 0,
            calls: Vec::new(),
            entries,
            models: json!([]),
            answers: Vec::new(),
            ctx: json!({ "cwd": path, "mode": mode, "hasUI": matches!(mode, "tui" | "rpc"), "flags": {} }),
            dir,
        };
        pi.host.initialize().await;
        pi.model("anthropic", "claude-opus-4-6", "anthropic-messages");
        pi.event("session_start", json!({ "reason": "resume" }))
            .await;
        // The round trips of the start hook, then the restore.
        pi.until(|pi| pi.count("thinking.get") == 3).await;
        pi
    }

    fn model(&mut self, provider: &str, id: &str, api: &str) {
        self.ctx["model"] = json!({ "provider": provider, "id": id, "api": api });
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let (calls, entries, models) = (&mut self.calls, &self.entries, &self.models);
        let answers = &mut self.answers;
        let answer = |method: &str, params: &Value| {
            calls.push((method.to_owned(), params.clone()));
            match (method, params["method"].as_str()) {
                ("pi.call", Some("getLeafId")) => entries
                    .last()
                    .map_or(Value::Null, |entry| entry["id"].clone()),
                ("pi.call", Some("getEntry")) => {
                    let id = &params["args"][0];
                    entries
                        .iter()
                        .find(|entry| entry["id"] == *id)
                        .cloned()
                        .unwrap_or_default()
                }
                ("pi.call", Some("getModelsOfType")) => models.clone(),
                ("ui.select", _) if !answers.is_empty() => {
                    let wanted = answers.remove(0);
                    let options = params["options"].as_array().unwrap();
                    let found = options
                        .iter()
                        .find(|o| o.as_str().unwrap().contains(wanted));
                    found
                        .unwrap_or_else(|| panic!("no {wanted} in {options:?}"))
                        .clone()
                }
                _ => Value::Null,
            }
        };
        let response = self.host.drive(self.next, method, params, answer).await;
        for message in self.host.notifications.drain(..) {
            let method = message["method"].as_str().unwrap().to_owned();
            self.calls.push((method, message["params"].clone()));
        }
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    /// Serves the background work of the extension until `done`.
    async fn until(&mut self, done: impl Fn(&Self) -> bool) {
        for _ in 0..500 {
            if done(self) {
                return;
            }
            let ping = json!({ "name": "turn-stats", "prefix": "" });
            self.request("command.complete", ping).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the extension did not get there: {:?}", self.calls);
    }

    async fn event(&mut self, name: &str, mut event: Value) {
        event["type"] = json!(name);
        let params = json!({ "name": name, "event": event, "ctx": self.ctx });
        self.request("event", params).await;
    }

    async fn bill(&mut self, channel: &str, turn: u64, usd: f64) {
        let data = json!({ "turnIndex": turn, "costUsd": usd });
        let params = json!({ "channel": channel, "data": data });
        self.host.notify("events.message", params).await;
    }

    async fn stream(&mut self, chunks: usize, gap: u64) {
        for _ in 0..chunks {
            // Even an empty sleep lasts about a millisecond.
            if gap > 0 {
                tokio::time::sleep(Duration::from_millis(gap)).await;
            }
            let data = json!({ "type": "content_block_delta", "delta": { "type": "text_delta" } });
            self.event("provider_stream_event", json!({ "data": data }))
                .await;
        }
    }

    async fn turn_start(&mut self, index: u64) {
        self.event("turn_start", json!({ "turnIndex": index }))
            .await;
    }

    async fn turn_end(&mut self, index: u64, usage: Value) {
        let model = &self.ctx["model"];
        let message = json!({
            "role": "assistant", "content": [], "stopReason": "stop", "usage": usage,
            "provider": model["provider"], "model": model["id"], "api": model["api"], "durationMs": 400
        });
        self.event(
            "turn_end",
            json!({ "turnIndex": index, "message": message, "toolResults": [] }),
        )
        .await;
    }

    async fn turn(&mut self, index: u64) {
        self.turn_start(index).await;
        self.stream(1, 0).await;
        self.turn_end(index, usage()).await;
    }

    async fn settled(&mut self, aborted: bool) {
        self.event("agent_settled", json!({ "aborted": aborted }))
            .await;
    }

    async fn command(&mut self, name: &str, args: &str) {
        let params = json!({ "name": name, "args": args, "ctx": self.ctx });
        self.request("command.run", params).await;
    }

    fn params(&self, method: &str) -> Vec<&Value> {
        let calls = self.calls.iter().filter(|(name, _)| name == method);
        calls.map(|(_, params)| params).collect()
    }

    fn count(&self, method: &str) -> usize {
        self.params(method).len()
    }

    /// The banners since the last look.
    fn banners(&mut self) -> Vec<String> {
        let texts = self.params("ui.notify");
        let texts = texts
            .iter()
            .map(|p| p["message"].as_str().unwrap().to_owned())
            .collect();
        self.calls.retain(|(method, _)| method != "ui.notify");
        texts
    }

    fn stats(&self) -> Vec<&Value> {
        let entries = self.params("session.appendEntry");
        entries
            .into_iter()
            .map(|p| {
                assert_eq!(p["customType"], "tps");
                &p["data"]
            })
            .collect()
    }

    fn subscribed(&self, event: &str) -> bool {
        let calls = self.params("register.events");
        calls
            .iter()
            .any(|p| p["events"].as_array().unwrap().contains(&json!(event)))
    }
}

impl Drop for Pi {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 1,000 tokens in, 100 out, for $0.0075: $6.82 per million tokens.
fn usage() -> Value {
    json!({ "input": 1000, "output": 100, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 1100,
        "cost": { "input": 0.005, "output": 0.0025, "cacheRead": 0, "cacheWrite": 0, "total": 0.0075 } })
}

fn unpriced() -> Value {
    json!({ "input": 1000, "output": 100, "cacheRead": 0, "cacheWrite": 0, "cost": { "total": 0 } })
}

#[tokio::test]
async fn a_turn_gives_a_banner_an_entry_and_an_event() {
    let mut pi = Pi::start("turn", "tui", json!({}), vec![]).await;
    pi.turn_start(0).await;
    pi.stream(21, 20).await;
    pi.turn_end(0, usage()).await;
    let banners = pi.banners();
    assert_eq!(banners.len(), 1);
    assert!(banners[0].starts_with("TPS "), "{banners:?}");
    assert!(
        banners[0].contains(" · in 1K · out 100 · $6.82/M"),
        "{banners:?}"
    );

    let stats = pi.stats()[0].clone();
    // 100 tokens over 21 chunks, at least 20 ms apart; a busy machine can only be slower.
    let tps = stats["tps"].as_f64().unwrap();
    assert!((20.0..=238.1).contains(&tps), "{tps}");
    let ttft = stats["timing"]["ttftMs"].as_f64().unwrap();
    assert!((20.0..1_000.0).contains(&ttft), "{ttft}");
    assert_eq!(stats["timing"]["generationMs"], 400.0);
    assert_eq!(stats["cost"]["source"], "list");
    let event = pi.params("events.emit")[0];
    assert_eq!(event["channel"], "turn:telemetry");
    assert_eq!(event["data"], stats);

    pi.settled(false).await;
    let banners = pi.banners();
    assert_eq!(banners.len(), 1);
    assert!(banners[0].contains("/M · done "), "{banners:?}");
    assert!(!pi.subscribed("message_update"));
}

#[tokio::test]
async fn a_burst_shows_a_dash() {
    let mut pi = Pi::start("burst", "tui", json!({}), vec![]).await;
    pi.turn_start(0).await;
    pi.stream(200, 0).await;
    pi.turn_end(0, usage()).await;
    assert!(pi.banners()[0].starts_with("TPS — · TTFT "));
    assert_eq!(pi.stats()[0]["tps"], Value::Null);
}

#[tokio::test]
async fn requests_that_pi_sends_while_a_tool_runs_do_not_count() {
    let mut pi = Pi::start("warm", "tui", json!({ "stallMs": 1000 }), vec![]).await;
    pi.turn_start(0).await;
    pi.stream(6, 20).await;
    let stop = json!({ "data": { "type": "message_stop" } });
    pi.event("provider_stream_event", stop).await;
    // The tool runs, and pi warms the cache.
    pi.stream(1, 1_100).await;
    pi.turn_end(0, usage()).await;
    let timing = &pi.stats()[0]["timing"];
    assert_eq!(timing["stallCount"], 0, "{timing}");
    assert!(timing["streamMs"].as_f64().unwrap() < 1_100.0, "{timing}");
}

#[tokio::test]
async fn the_done_banner_adds_up_the_run_and_skips_cancelled_runs() {
    let mut pi = Pi::start("done", "tui", json!({ "clock": "12h" }), vec![]).await;
    pi.turn(0).await;
    pi.turn(1).await;
    pi.turn(2).await;
    assert_eq!(pi.banners().len(), 3);
    pi.settled(false).await;
    let done = pi.banners().remove(0);
    assert!(
        done.contains("in 3K · out 300 · $6.82/M · 3 turns · done "),
        "{done}"
    );
    assert!(done.ends_with("AM") || done.ends_with("PM"), "{done}");

    pi.turn(0).await;
    assert!(
        !pi.banners()[0].contains("turns"),
        "a new run starts at zero"
    );
    pi.settled(true).await;
    assert!(pi.banners().is_empty());

    // A cancelled request without output leaves no trace.
    let before = pi.stats().len();
    pi.turn_start(0).await;
    let message = json!({ "role": "assistant", "stopReason": "aborted", "usage": { "output": 0 } });
    pi.event("turn_end", json!({ "message": message })).await;
    pi.settled(true).await;
    assert_eq!((pi.stats().len(), pi.banners().len()), (before, 0));
}

#[tokio::test]
async fn clients_get_one_banner_per_run_unless_configured() {
    let mut pi = Pi::start("remote", "rpc", json!({ "timestamps": true }), vec![]).await;
    pi.turn(0).await;
    pi.turn(1).await;
    assert!(pi.banners().is_empty());
    pi.settled(false).await;
    let banners = pi.banners();
    assert_eq!(banners.len(), 1);
    assert!(banners[0].starts_with("20"), "date first: {banners:?}");
    assert!(banners[0].ends_with("· 2 turns · done"), "{banners:?}");
    // A cancelled run shows its numbers without the notice.
    pi.turn(0).await;
    pi.settled(true).await;
    assert!(pi.banners()[0].ends_with("$6.82/M"));

    let config = json!({ "remote": { "show": "turns", "style": "ascii" } });
    let mut pi = Pi::start("remote-turns", "rpc", config, vec![]).await;
    pi.turn(0).await;
    assert!(pi.banners()[0].starts_with("TPS - | "));
    pi.settled(false).await;
    let done = pi.banners();
    assert!(
        done[0].starts_with("done "),
        "the numbers are not repeated: {done:?}"
    );
}

#[tokio::test]
async fn banners_can_wait_for_several_turns_or_stay_off() {
    let mut pi = Pi::start("every", "tui", json!({ "every": 3 }), vec![]).await;
    pi.turn(0).await;
    pi.turn(1).await;
    pi.settled(false).await;
    assert!(pi.banners().is_empty(), "no banner, so no done notice");
    pi.turn(0).await;
    assert!(pi.banners()[0].contains("in 3K · out 300 · $6.82/M · 3 turns"));
    pi.settled(false).await;
    assert_eq!(pi.banners().len(), 1);

    let mut pi = Pi::start("off", "tui", json!({ "show": "off" }), vec![]).await;
    pi.turn(0).await;
    pi.settled(false).await;
    assert!(pi.banners().is_empty());
    assert_eq!(pi.stats().len(), 1, "the stats are still recorded");
}

#[tokio::test]
async fn nothing_shows_without_a_ui() {
    let mut pi = Pi::start("print", "print", json!({}), vec![]).await;
    pi.turn(0).await;
    pi.settled(false).await;
    assert!(pi.banners().is_empty());
    assert_eq!(pi.stats().len(), 1);
}

#[tokio::test]
async fn a_bill_replaces_the_list_price() {
    let mut pi = Pi::start("bill", "tui", json!({}), vec![]).await;
    pi.until(|pi| pi.count("events.subscribe") == 2).await;
    pi.turn_start(4).await;
    pi.bill("neuralwatt:turn-energy", 3, 9.0).await;
    pi.bill("neuralwatt:turn-energy", 4, 0.0011).await;
    pi.turn_end(4, usage()).await;
    assert!(pi.banners()[0].ends_with("$1.00/M"));
    assert_eq!(pi.stats()[0]["cost"]["source"], "billed");

    // This one comes from an extension that handles turn_end later.
    pi.turn(5).await;
    assert!(pi.banners()[0].ends_with("$6.82/M"));
    pi.bill("turn:billed-cost", 5, 0.0033).await;
    pi.settled(false).await;
    let done = pi.banners().remove(0);
    assert!(
        done.contains("$2.00/M · 2 turns"),
        "$0.0044 for 2,200 tokens: {done}"
    );
    let stats = pi.stats();
    assert_eq!(stats.len(), 3, "the revised turn is written again");
    assert_eq!(stats[1]["timestamp"], stats[2]["timestamp"]);
    assert_eq!(stats[2]["rateUsdPerMTokens"], 3.0);
}

#[tokio::test]
async fn the_cost_of_the_provider_counts_as_exact() {
    let mut pi = Pi::start("provider", "tui", json!({}), vec![]).await;
    let mut usage = usage();
    usage["cost"]["totalFromProvider"] = json!(true);
    pi.turn_start(0).await;
    pi.turn_end(0, usage).await;
    assert!(pi.banners()[0].ends_with(" · $6.82/M"));
    assert_eq!(pi.stats()[0]["cost"]["source"], "provider");
}

#[tokio::test]
async fn models_without_a_price_get_an_estimate() {
    let mut pi = Pi::start("estimate", "tui", json!({}), vec![]).await;
    pi.models = json!([
        { "id": "claude-opus-4-5", "cost": { "input": 1, "output": 1 } },
        { "id": "claude-opus-4-6", "cost": { "input": 5, "output": 25, "cacheRead": 0.5, "cacheWrite": 6.25 } }
    ]);
    pi.model("kiro-acp", "claude-opus-4.6", "acp");
    for index in 0..2 {
        pi.turn_start(index).await;
        pi.turn_end(index, unpriced()).await;
        assert!(pi.banners()[0].ends_with("~$6.82/M"));
    }
    assert_eq!(pi.stats()[1]["cost"]["source"], "estimate");
    let lookups = |pi: &Pi| {
        let calls = pi.params("pi.call");
        calls
            .iter()
            .filter(|p| p["method"] == "getModelsOfType")
            .count()
    };
    assert_eq!(lookups(&pi), 1, "the price is kept");
    assert!(!pi.subscribed("message_update"));

    pi.model("ollama", "claude-opus-4.6", "openai-completions");
    pi.ctx["model"]["baseUrl"] = json!("http://localhost:11434/v1");
    pi.turn_start(3).await;
    pi.turn_end(3, unpriced()).await;
    assert!(
        pi.banners()[0].ends_with("out 100"),
        "local models are free"
    );
    assert_eq!(lookups(&pi), 1);
}

#[tokio::test]
async fn an_agent_without_usage_still_shows_its_time() {
    let mut pi = Pi::start("no-usage", "tui", json!({}), vec![]).await;
    pi.model("kiro-acp", "auto", "acp");
    pi.turn_start(0).await;
    pi.turn_end(
        0,
        json!({ "input": 0, "output": 0, "cost": { "total": 0 } }),
    )
    .await;
    assert_eq!(pi.banners(), ["0.0s"]);
}

#[tokio::test]
async fn message_updates_time_providers_without_raw_events() {
    let update = json!({ "assistantMessageEvent": { "type": "text_delta" } });
    let config = json!({ "measure": "all", "stallMs": 120 });
    let mut pi = Pi::start("updates", "tui", config, vec![]).await;
    pi.model("kiro-acp", "claude-opus-4.6", "acp");
    pi.turn_start(0).await;
    assert!(pi.subscribed("message_update"));
    for gap in [60, 60, 60, 60, 60, 150, 60, 60, 60] {
        tokio::time::sleep(Duration::from_millis(gap)).await;
        pi.event("message_update", update.clone()).await;
    }
    pi.turn_end(0, usage()).await;
    let stats = pi.stats()[0].clone();
    assert!(stats["tps"].is_f64(), "{stats}");
    assert_eq!(
        stats["timing"]["stallCount"], 0,
        "agents run tools in their pauses"
    );

    // An unknown API is found out by its first turn.
    let mut pi = Pi::start("custom", "tui", json!({}), vec![]).await;
    pi.model("mine", "m1", "my-api");
    pi.turn_start(0).await;
    pi.turn_end(0, usage()).await;
    assert!(pi.subscribed("provider_stream_event") && !pi.subscribed("message_update"));
    pi.turn_start(1).await;
    assert!(pi.subscribed("message_update"));
    // Raw events win when a response has both.
    pi.stream(2, 0).await;
    pi.event("message_update", update).await;
    pi.turn_end(1, usage()).await;
    pi.turn(2).await;
    assert_eq!(
        pi.count("register.events"),
        2,
        "each event is asked for once"
    );

    let mut pi = Pi::start("unmeasured", "tui", json!({ "measure": "off" }), vec![]).await;
    pi.turn_start(0).await;
    pi.turn_end(0, usage()).await;
    assert_eq!(pi.count("register.events"), 0);
    assert_eq!(pi.banners(), ["0.0s · in 1K · out 100 · $6.82/M"]);
}

fn message(id: &str, parent: Option<&str>) -> Value {
    json!({ "type": "message", "id": id, "parentId": parent })
}

fn stored(id: &str, parent: &str, data: Value) -> Value {
    json!({ "type": "custom", "customType": "tps", "id": id, "parentId": parent, "data": data })
}

fn old_stats(tps: f64) -> Value {
    json!({
        "model": { "provider": "openai", "modelId": "gpt-5" },
        "tokens": { "input": 567, "output": 1234, "cacheRead": 0, "cacheWrite": 0, "total": 1801 },
        "timing": { "ttftMs": 1234.5, "totalMs": 29700, "generationMs": 20000, "streamMs": 18000,
            "stallMs": 4300, "stallCount": 1, "messageCount": 1 },
        "tps": tps, "cost": null, "rateUsdPerMTokens": 3.6, "timestamp": 1766700000000_i64
    })
}

#[tokio::test]
async fn the_last_stats_come_back() {
    let entries = vec![
        message("a", None),
        stored(
            "old",
            "a",
            json!({ "message": "TPS 25.3 tok/s. out 1,234", "timestamp": 1 }),
        ),
        message("b", Some("old")),
        stored("new", "b", old_stats(42.5)),
        message("c", Some("new")),
        message("d", Some("c")),
    ];
    let mut pi = Pi::start("restore", "tui", json!({}), entries.clone()).await;
    pi.until(|pi| pi.count("ui.notify") == 1).await;
    let line = "TPS 42.5 tok/s · TTFT 1.2s · 29.7s · in 567 · out 1.2K · stall 4.3s×1 · $3.60/M";
    assert_eq!(pi.banners(), [line]);
    assert!(pi.stats().is_empty(), "a restored banner is no new turn");

    pi.event(
        "session_tree",
        json!({ "newLeafId": "b", "oldLeafId": "d" }),
    )
    .await;
    pi.until(|pi| pi.count("ui.notify") == 1).await;
    assert_eq!(pi.banners(), ["TPS 25.3 tok/s. out 1,234"]);

    pi.entries.truncate(3);
    pi.command("turn-stats", "").await;
    assert_eq!(pi.banners(), ["TPS 25.3 tok/s. out 1,234"]);

    let mut pi = Pi::start("restore-remote", "rpc", json!({}), entries).await;
    pi.command("turn-stats", "").await;
    let report = pi.banners();
    assert_eq!(report.len(), 1, "clients keep their own timeline");
    assert!(
        report[0].ends_with("$3.60/M · $0.0065 · gpt-5"),
        "{report:?}"
    );
}

#[tokio::test]
async fn popups_go_away_and_status_lines_stay() {
    let config = json!({ "placement": "popup", "popupSeconds": 1 });
    let mut pi = Pi::start("popup", "tui", config, vec![]).await;
    pi.turn(0).await;
    assert!(pi.banners().is_empty());
    let line = pi.params("ui.setWidget")[0]["lines"][0]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(line.starts_with(" TPS — "), "{line}");
    pi.until(|pi| pi.count("ui.setWidget") == 2).await;
    assert_eq!(pi.params("ui.setWidget")[1]["lines"], Value::Null);

    let config = json!({ "remote": { "show": "turns", "placement": "status" } });
    let mut pi = Pi::start("status", "rpc", config, vec![]).await;
    pi.turn(0).await;
    let status = pi.params("ui.setStatus")[0];
    assert_eq!(status["key"], "turn-stats");
    assert!(status["text"].as_str().unwrap().starts_with("TPS — "));
}

fn saved(pi: &Pi) -> Value {
    let text = std::fs::read_to_string(pi.dir.join("ext/turn-stats.json")).unwrap();
    text.parse().unwrap()
}

#[tokio::test]
async fn the_menu_of_a_client_writes_the_remote_settings() {
    let mut pi = Pi::start("menu", "rpc", json!({ "style": "words" }), vec![]).await;
    pi.answers = vec![
        "Show:",
        "every 5 turns",
        "Style:",
        "compact:",
        "Icons:",
        "unicode: ↯ 42.5 t/s",
        "Fields:",
        "Model ID",
        "Measure:",
        "all:",
        "Close",
    ];
    pi.command("turn-stats", "settings").await;
    let fields = [
        "tps", "ttft", "time", "in", "out", "cache", "stall", "rate", "model",
    ];
    let remote = json!({ "show": "turns", "every": 5, "style": "compact", "icons": "unicode", "fields": fields });
    assert_eq!(
        saved(&pi),
        json!({ "style": "words", "remote": remote, "measure": "all" })
    );
}

/// Answers requests with `null` until `method` arrives; returns its id and params.
async fn until(host: &mut TestHost, method: &str) -> (Option<Value>, Value) {
    loop {
        let message = host.recv().await;
        let id = message.get("id").cloned();
        if message["method"] == method {
            return (id, message["params"].clone());
        }
        if let Some(id) = id.filter(|_| message["method"].is_string()) {
            host.answer(&id, Value::Null).await;
        }
    }
}

#[tokio::test]
async fn the_panel_stays_open_while_settings_change() {
    let mut pi = Pi::start("panel", "tui", json!({ "stallMs": 900 }), vec![]).await;
    let run = json!({ "name": "turn-stats", "args": "settings", "ctx": pi.ctx });
    pi.host.request(9_000, "command.run", run).await;
    let (panel, opened) = until(&mut pi.host, "ui.custom").await;
    let surface = &opened["surface"];
    // Show, Placement, then a field; the same surface updates after each key.
    for data in ["\x1b[C", "\x1b[B", "\x1b[C", "\t", " "] {
        let key = json!({ "surface": surface, "data": data });
        pi.host.notify("ui.key", key).await;
        let (_, update) = until(&mut pi.host, "ui.update").await;
        assert_eq!(update["surface"], *surface);
    }
    let fields = ["ttft", "time", "in", "out", "cache", "stall", "rate"];
    assert_eq!(
        saved(&pi),
        json!({ "stallMs": 900, "show": "turns", "every": 2, "placement": "popup", "fields": fields })
    );
    let key = json!({ "surface": surface, "data": "\x1b" });
    pi.host.notify("ui.key", key).await;
    until(&mut pi.host, "ui.close").await;
    pi.host.answer(&panel.unwrap(), Value::Null).await;
    assert_eq!(pi.host.expect_response(9_000).await["result"], Value::Null);
}
