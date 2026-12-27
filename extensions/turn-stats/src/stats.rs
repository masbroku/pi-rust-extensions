//! The numbers of one turn, their sum over several turns, and their JSON form.
//!
//! The JSON is a superset of what `@monotykamary/pi-tps` stores under the same entry type, so its
//! sessions restore here, ours restore there, and its web viewers open the exports of both.

use pi_ext_sdk::serde_json::{Value, json};

use crate::meter::{Speed, Timing};

/// The `customType` of the session entries.
pub const ENTRY: &str = "tps";

/// Where a cost comes from, from the most to the least exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Another extension reported the bill of the turn.
    Billed,
    /// The provider sent the cost with the response.
    Provider,
    /// pi's list price of the model.
    List,
    /// The list price of the catalog model with the closest name.
    Estimate,
}

const SOURCES: [(Source, &str); 4] = [
    (Source::Billed, "billed"),
    (Source::Provider, "provider"),
    (Source::List, "list"),
    (Source::Estimate, "estimate"),
];

impl Source {
    pub fn name(self) -> &'static str {
        SOURCES[self as usize].1
    }

    fn parse(name: &str) -> Option<Self> {
        SOURCES.iter().find(|(_, n)| *n == name).map(|(s, _)| *s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cost {
    /// USD for input, output, cache reads, and cache writes; zero when only the total is known.
    pub parts: [f64; 4],
    pub total: f64,
    pub source: Source,
    /// The tokens that `total` paid for.
    pub tokens: u64,
}

impl Cost {
    pub fn total_only(total: f64, source: Source, tokens: u64) -> Self {
        Self {
            parts: [0.0; 4],
            total,
            source,
            tokens,
        }
    }

    pub fn per_million(&self) -> Option<f64> {
        (self.tokens > 0).then_some(self.total / self.tokens as f64 * 1_000_000.0)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Part of `output`, when the provider reports it.
    pub reasoning: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn from_usage(usage: &Value) -> Self {
        Self::read(usage)
    }

    fn read(value: &Value) -> Self {
        let count = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
        Self {
            input: count("input"),
            output: count("output"),
            cache_read: count("cacheRead"),
            cache_write: count("cacheWrite"),
            reasoning: count("reasoning"),
        }
    }
}

/// One turn, or the sum of several.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Stats {
    pub provider: String,
    pub model: String,
    pub tokens: Tokens,
    pub speed: Option<Speed>,
    pub ttft_ms: Option<f64>,
    /// Wall time, tools included.
    pub total_ms: f64,
    pub generation_ms: f64,
    pub stream_ms: Option<f64>,
    pub stall_ms: f64,
    pub stalls: u32,
    pub turns: u32,
    pub cost: Option<Cost>,
    /// Unix milliseconds.
    pub timestamp: i64,
}

impl Stats {
    pub fn set_timing(&mut self, timing: Timing) {
        self.speed = timing.speed;
        self.ttft_ms = timing.ttft_ms;
        self.stream_ms = timing.stream_ms;
        self.stall_ms = timing.stall_ms;
        self.stalls = timing.stalls;
    }

    pub fn tps(&self) -> Option<f64> {
        self.speed.map(|speed| round(speed.per_second(), 10.0))
    }

    /// Adds the next turn. The first token of the sum is the one of its first turn.
    pub fn add(&mut self, next: &Stats) {
        if self.turns == 0 {
            *self = next.clone();
            return;
        }
        let (sum, more) = (&mut self.tokens, &next.tokens);
        sum.input += more.input;
        sum.output += more.output;
        sum.cache_read += more.cache_read;
        sum.cache_write += more.cache_write;
        sum.reasoning += more.reasoning;
        self.speed = merge(self.speed, next.speed, |a, b| Speed {
            tokens: a.tokens + b.tokens,
            ms: a.ms + b.ms,
        });
        self.stream_ms = merge(self.stream_ms, next.stream_ms, |a, b| a + b);
        self.cost = merge(self.cost, next.cost, |a, b| Cost {
            parts: std::array::from_fn(|i| a.parts[i] + b.parts[i]),
            total: a.total + b.total,
            source: a.source.max(b.source),
            tokens: a.tokens + b.tokens,
        });
        self.total_ms += next.total_ms;
        self.generation_ms += next.generation_ms;
        self.stall_ms += next.stall_ms;
        self.stalls += next.stalls;
        self.turns += next.turns;
        self.timestamp = next.timestamp;
        if self.model != next.model {
            self.provider.clone_from(&next.provider);
            self.model.clone_from(&next.model);
        }
    }

    pub fn to_json(&self) -> Value {
        let tokens = &self.tokens;
        let ms = |value: f64| round(value, 1_000.0);
        json!({
            "model": { "provider": self.provider, "modelId": self.model },
            "tokens": {
                "input": tokens.input,
                "output": tokens.output,
                "cacheRead": tokens.cache_read,
                "cacheWrite": tokens.cache_write,
                "reasoning": tokens.reasoning,
                "total": tokens.total(),
            },
            "timing": {
                "ttftMs": self.ttft_ms.map(ms),
                "totalMs": ms(self.total_ms),
                "generationMs": ms(self.generation_ms),
                "streamMs": self.stream_ms.map(ms),
                "stallMs": ms(self.stall_ms),
                "stallCount": self.stalls,
                "messageCount": self.turns,
            },
            "tps": self.tps(),
            "cost": self.cost.map(|cost| json!({
                "input": cost.parts[0],
                "output": cost.parts[1],
                "cacheRead": cost.parts[2],
                "cacheWrite": cost.parts[3],
                "total": cost.total,
                "source": cost.source.name(),
            })),
            "rateUsdPerMTokens": self.cost.and_then(|cost| cost.per_million()).map(|r| round(r, 100.0)),
            "timestamp": self.timestamp,
        })
    }

    /// Reads a stored entry, also one of pi-tps. `None` without a model.
    pub fn from_json(data: &Value) -> Option<Self> {
        let text = |path: &str| data.pointer(path).and_then(Value::as_str);
        let number = |path: &str| data.pointer(path).and_then(Value::as_f64);
        let tokens = Tokens::read(&data["tokens"]);
        // pi-tps applies a bill to the rate only, so the rate decides what the tokens cost.
        let paid = number("/rateUsdPerMTokens")
            .map(|rate| rate * tokens.total() as f64 / 1_000_000.0)
            .or_else(|| number("/cost/total"));
        let part = |key: &str| number(&format!("/cost/{key}")).unwrap_or(0.0);
        let source = text("/cost/source")
            .and_then(Source::parse)
            .unwrap_or(Source::List);
        Some(Self {
            provider: text("/model/provider")?.to_owned(),
            model: text("/model/modelId")?.to_owned(),
            tokens,
            speed: number("/tps").map(|tokens| Speed {
                tokens,
                ms: 1_000.0,
            }),
            ttft_ms: number("/timing/ttftMs"),
            total_ms: number("/timing/totalMs").unwrap_or(0.0),
            generation_ms: number("/timing/generationMs").unwrap_or(0.0),
            stream_ms: number("/timing/streamMs"),
            stall_ms: number("/timing/stallMs").unwrap_or(0.0),
            stalls: number("/timing/stallCount").unwrap_or(0.0) as u32,
            turns: 1,
            cost: paid.map(|total| Cost {
                parts: ["input", "output", "cacheRead", "cacheWrite"].map(part),
                total,
                source,
                tokens: tokens.total(),
            }),
            timestamp: data["timestamp"].as_i64().unwrap_or(0),
        })
    }
}

fn merge<T>(a: Option<T>, b: Option<T>, both: impl FnOnce(T, T) -> T) -> Option<T> {
    match (a, b) {
        (Some(a), Some(b)) => Some(both(a, b)),
        (a, b) => a.or(b),
    }
}

fn round(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(output: u64, tokens_per_second: f64, cost: Option<Cost>) -> Stats {
        Stats {
            provider: "anthropic".into(),
            model: "claude-opus-4-6".into(),
            tokens: Tokens {
                input: 100,
                output,
                cache_read: 1_000,
                ..Tokens::default()
            },
            speed: Some(Speed {
                tokens: output as f64,
                ms: output as f64 / tokens_per_second * 1_000.0,
            }),
            ttft_ms: Some(1_200.0),
            total_ms: 5_000.0,
            generation_ms: 3_000.0,
            stream_ms: Some(2_000.0),
            stall_ms: 600.0,
            stalls: 1,
            turns: 1,
            cost,
            timestamp: 1_766_700_000_000,
        }
    }

    #[test]
    fn turns_add_up_and_weigh_the_speed_by_time() {
        let mut sum = Stats::default();
        let paid = Cost::total_only(0.01, Source::List, 1_200);
        sum.add(&turn(100, 100.0, Some(paid)));
        let estimate = Cost::total_only(0.03, Source::Estimate, 1_400);
        sum.add(&turn(300, 50.0, Some(estimate)));
        let mut unknown = turn(10, 1.0, None);
        unknown.speed = None;
        unknown.ttft_ms = Some(9.0);
        sum.add(&unknown);
        // 400 tokens in 1 s + 6 s.
        assert_eq!(sum.tps(), Some(57.1));
        assert_eq!(sum.tokens.output, 410);
        assert_eq!(sum.tokens.total(), 410 + 3 * 1_100);
        assert_eq!(sum.ttft_ms, Some(1_200.0));
        assert_eq!((sum.turns, sum.stalls, sum.total_ms), (3, 3, 15_000.0));
        let cost = sum.cost.unwrap();
        assert_eq!(cost.source, Source::Estimate, "the least exact source wins");
        assert_eq!(cost.tokens, 2_600, "only turns with a cost set the rate");
    }

    #[test]
    fn json_round_trips_what_the_banner_shows() {
        let cost = Cost {
            parts: [0.001, 0.002, 0.0, 0.0],
            total: 0.003,
            source: Source::Provider,
            tokens: 1_200,
        };
        let stats = turn(100, 42.5, Some(cost));
        let json = stats.to_json();
        assert_eq!(json["tps"], 42.5);
        assert_eq!(json["rateUsdPerMTokens"], 2.5);
        assert_eq!(json["cost"]["source"], "provider");
        let read = Stats::from_json(&json).unwrap();
        assert_eq!(read.tps(), stats.tps());
        assert_eq!(read.tokens, stats.tokens);
        assert_eq!(read.cost.unwrap().source, Source::Provider);
        assert_eq!(read.cost.unwrap().per_million(), Some(2.5));
        assert_eq!(read.to_json()["timing"], json["timing"]);
    }

    #[test]
    fn reads_entries_of_pi_tps() {
        let data = json!({
            "model": { "provider": "neuralwatt", "modelId": "kimi" },
            "tokens": { "input": 291, "output": 46, "cacheRead": 0, "cacheWrite": 0, "total": 337 },
            "timing": { "ttftMs": null, "totalMs": 1300, "generationMs": 900, "streamMs": null,
                "stallMs": 0, "stallCount": 0, "messageCount": 1 },
            "tps": null, "isPrimaryBranch": false, "cost": null, "rateUsdPerMTokens": 2.59,
            "timestamp": 1766700000000_i64
        });
        let stats = Stats::from_json(&data).unwrap();
        assert_eq!((stats.tps(), stats.ttft_ms), (None, None));
        let rate = stats.cost.unwrap().per_million().unwrap();
        assert!((rate - 2.59).abs() < 1e-9);
        assert_eq!(
            Stats::from_json(&json!({ "message": "TPS 25.3 tok/s" })),
            None
        );
    }
}
