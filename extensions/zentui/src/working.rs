use crate::config::text;
use crate::metadata::{count, duration};
use crate::paint::plain;
use crate::summary;
use crate::template::Values;
use pi_ext_sdk::prelude::*;
use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime};

#[derive(Default)]
pub struct Run {
    start: Option<Instant>,
    ended: bool,
    thinking: Option<Instant>,
    thought: Duration,
    usage: [u64; 4],
    live: [u64; 4],
    received: HashSet<String>,
    tools: Vec<(String, String)>,
    message: String,
    response: Option<Instant>,
    generating: Duration,
    estimated: usize,
    pub published: Values,
}

fn elapsed(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m{:02}s", secs / 60, secs % 60),
        _ => format!("{}h{:02}m{:02}s", secs / 3600, secs % 3600 / 60, secs % 60),
    }
}

fn choose(config: &Value) -> String {
    if config["messages"]["custom"] == true {
        let values: Vec<_> = config["messages"]["values"]
            .as_array()
            .into_iter()
            .flatten()
            .take(256)
            .filter_map(Value::as_str)
            .map(|s| plain(s).split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
            .take(48)
            .collect();
        if !values.is_empty() {
            let tick = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos() as usize;
            return style::truncate(&values[tick % values.len()], 43);
        }
    }
    "Working…".into()
}

impl Run {
    fn finish_thinking(&mut self, now: Instant) {
        if let Some(start) = self.thinking.take() {
            self.thought += now.saturating_duration_since(start);
        }
    }
    fn finish_message(&mut self, now: Instant) {
        self.finish_thinking(now);
        for (total, count) in self.usage.iter_mut().zip(std::mem::take(&mut self.live)) {
            *total = total.saturating_add(count);
        }
        if let Some(start) = self.response.take() {
            self.generating += now.saturating_duration_since(start);
        }
        self.estimated = 0;
    }
    fn message(&mut self, event: &Value, now: Instant, finalized: bool) {
        let message = &event["message"];
        if message["role"] != "assistant" {
            return;
        }
        if let Some(id) = message["responseId"].as_str().filter(|id| !id.is_empty()) {
            if self.received.contains(id) {
                return;
            }
            if finalized {
                self.received.insert(id.into());
            }
        }
        let delta = &event["assistantMessageEvent"];
        match text(&delta["type"]) {
            "thinking_start" | "thinking_delta" => {
                self.thinking.get_or_insert(now);
            }
            "thinking_end" | "text_start" | "text_delta" | "toolcall_start" => {
                self.finish_thinking(now)
            }
            _ => {}
        }
        self.estimated = self
            .estimated
            .saturating_add(text(&delta["delta"]).chars().count());
        let usage = &message["usage"];
        if usage.is_object() {
            self.live = ["input", "output", "cacheRead", "cacheWrite"]
                .map(|key| usage[key].as_u64().unwrap_or(0));
        }
        if finalized {
            self.finish_message(now);
        }
    }

    pub fn observe(
        &mut self,
        name: &str,
        event: &Value,
        c: &Value,
        theme: &Theme,
        now: Instant,
    ) -> Option<Value> {
        if name == "agent_start" {
            self.start.get_or_insert(now);
            self.ended = false;
            self.message = choose(c);
        }
        let start = self.start?;
        match name {
            "turn_start" => {
                self.response = Some(now);
            }
            "message_update" | "message_end" => self.message(event, now, name == "message_end"),
            "tool_execution_start" => self.tools.push((
                text(&event["toolCallId"]).into(),
                plain(text(&event["toolName"])),
            )),
            "tool_execution_end" => self
                .tools
                .retain(|(id, _)| id != text(&event["toolCallId"])),
            "agent_end" => {
                self.ended = true;
                self.finish_message(now);
                self.tools.clear();
            }
            "agent_settled" if self.ended => {
                let [input, output, read, write] = self.usage;
                let elapsed = now.saturating_duration_since(start);
                let mut entry = json!({"version":5,"durationMs":elapsed.as_millis() as u64,"thoughtDurationMs":self.thought.as_millis() as u64,
                    "input":input,"output":output,"format":summary::format(text(&c["turnSummaryFormat"])),"stylePrefix":summary::prefix(c,theme)});
                if read > 0 || write > 0 {
                    entry["cacheHitRate"] =
                        json!(100. * read as f64 / (input as f64 + read as f64 + write as f64));
                }
                if self.generating.as_millis() >= 1 && output > 0 {
                    entry["averageTokenRate"] =
                        json!(output as f64 / self.generating.as_secs_f64());
                }
                *self = Self {
                    published: std::mem::take(&mut self.published),
                    ..Default::default()
                };
                return (c["enabled"] == true && c["turnSummary"] == true).then_some(entry);
            }
            _ => {}
        }
        None
    }

    pub fn active(&self) -> bool {
        self.start.is_some() && !self.ended
    }
    pub fn time(&self) -> String {
        self.start
            .map_or(String::new(), |start| duration(start.elapsed().as_secs()))
    }
    pub fn rate(&self) -> String {
        let Some(start) = self.response else {
            return String::new();
        };
        let elapsed = start.elapsed().as_secs_f64();
        let estimate = self.live[1] == 0;
        let output = if estimate {
            self.estimated.div_ceil(4) as u64
        } else {
            self.live[1]
        };
        if elapsed < 0.3 || output == 0 {
            return String::new();
        }
        let rate = (output as f64 / elapsed).round();
        if rate < 1. {
            return String::new();
        }
        format!("{}{rate} tok/s", if estimate { "~" } else { "" })
    }

    pub fn row(&self, c: &Value, w: usize) -> String {
        let on = |k: &str| c["segments"][k] == true;
        let mut parts = vec![self.message.clone()];
        if on("tool")
            && let Some((_, name)) = self.tools.last()
        {
            parts.push(style::truncate(name, 18));
        }
        if on("elapsed")
            && let Some(start) = self.start
        {
            parts.push(elapsed(start.elapsed().as_secs()));
        }
        let thought = self.thought + self.thinking.map_or(Duration::ZERO, |t| t.elapsed());
        if on("thought") && (!thought.is_zero() || self.thinking.is_some()) {
            parts.push(format!(
                "{} {}",
                if self.thinking.is_some() {
                    "thinking"
                } else {
                    "thought for"
                },
                elapsed(thought.as_secs())
            ));
        }
        let mut tail = Vec::new();
        if on("tokens") {
            let input = self.usage[0].saturating_add(self.live[0]);
            let output =
                self.usage[1].saturating_add(self.live[1].max(self.estimated.div_ceil(4) as u64));
            tail.push(format!("↑{} ↓{}", count(input), count(output)));
        }
        if on("tokenRate") {
            let rate = self.rate();
            if !rate.is_empty() {
                tail.push(rate);
            }
        }
        for s in self.published.values() {
            if style::visible_width(&tail.join(" · ")) + style::visible_width(s) + 7 <= w {
                tail.push(plain(s));
            }
        }
        let tail = tail.join(" · ");
        let budget =
            w.saturating_sub(style::visible_width(&tail) + if tail.is_empty() { 0 } else { 3 });
        while parts.len() > 1 && style::visible_width(&parts.join(" · ")) > budget {
            parts.remove(1);
        }
        let head = style::truncate(&parts.join(" · "), budget);
        style::truncate(&crate::layout::join([head.as_str(), &tail], " · "), w)
    }
}
