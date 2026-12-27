//! Times one model response from its stream chunks. Each chunk costs one clock read and a few
//! additions; nothing is stored per chunk.

use std::time::{Duration, Instant};

use pi_ext_sdk::serde_json::Value;

/// Fewer gaps between chunks than this say too little about the speed.
const MIN_GAPS: u32 = 4;
/// Shorter generation time than this is mostly delivery jitter.
const MIN_ACTIVE: Duration = Duration::from_millis(200);
/// Several times the fastest known inference; a higher rate means the chunks were buffered.
const MAX_TOKENS_PER_SECOND: f64 = 10_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chunk {
    Thinking,
    Answer,
    /// A whole tool call in one chunk (Gemini): the wait before it was generation, not a stall.
    WholeCall,
}

/// What a raw provider event (`provider_stream_event`) carries; `None` for events without tokens,
/// such as pings, block starts, and usage.
pub fn raw_chunk(data: &Value) -> Option<Chunk> {
    if let Some(kind) = data.get("type").and_then(Value::as_str) {
        return typed_chunk(kind, data);
    }
    if let Some(choices) = data.get("choices") {
        return delta_chunk(choices.get(0)?.get("delta")?);
    }
    if let Some(block) = data.get("contentBlockDelta") {
        let thinking = block.pointer("/delta/reasoningContent").is_some();
        return Some(pick(thinking));
    }
    let parts = data.pointer("/candidates/0/content/parts")?.as_array()?;
    if parts.iter().any(|part| part.get("functionCall").is_some()) {
        return Some(Chunk::WholeCall);
    }
    let part = parts.iter().find(|part| filled(part.get("text")))?;
    Some(pick(part.get("thought") == Some(&Value::Bool(true))))
}

/// Whether a raw provider event ends its response. pi can send other requests in the same turn,
/// such as cache warming while a tool runs, and their chunks do not count.
pub fn raw_end(data: &Value) -> bool {
    if let Some(kind) = data.get("type").and_then(Value::as_str) {
        return matches!(
            kind,
            "message_stop"
                | "response.completed"
                | "response.incomplete"
                | "response.failed"
                | "done"
                | "error"
        );
    }
    data.get("messageStop").is_some()
        || filled(data.pointer("/choices/0/finish_reason"))
        || filled(data.pointer("/candidates/0/finishReason"))
}

/// Anthropic (`content_block_delta`), OpenAI Responses and Codex (`response.*.delta`), and
/// pi-messages (`text_delta`).
fn typed_chunk(kind: &str, data: &Value) -> Option<Chunk> {
    if kind == "content_block_delta" {
        return match data.pointer("/delta/type")?.as_str()? {
            "thinking_delta" => Some(Chunk::Thinking),
            "text_delta" | "input_json_delta" => Some(Chunk::Answer),
            _ => None,
        };
    }
    match kind.strip_suffix(".delta") {
        Some(name) => Some(pick(name.contains("reasoning"))),
        None => update_chunk(kind),
    }
}

/// OpenAI Chat Completions and Mistral, whose `content` can be a list with `thinking` parts.
fn delta_chunk(delta: &Value) -> Option<Chunk> {
    let content = delta.get("content");
    if let Some(parts) = content.and_then(Value::as_array) {
        let kind = parts.first()?.get("type").and_then(Value::as_str);
        return Some(pick(kind == Some("thinking")));
    }
    if filled(content) || filled(delta.get("tool_calls")) {
        return Some(Chunk::Answer);
    }
    [
        "reasoning_content",
        "reasoning",
        "reasoning_text",
        "reasoning_details",
    ]
    .iter()
    .any(|key| filled(delta.get(key)))
    .then_some(Chunk::Thinking)
}

/// The `assistantMessageEvent.type` of a `message_update` event.
pub fn update_chunk(kind: &str) -> Option<Chunk> {
    match kind {
        "text_delta" | "toolcall_delta" => Some(Chunk::Answer),
        "thinking_delta" => Some(Chunk::Thinking),
        _ => None,
    }
}

fn pick(thinking: bool) -> Chunk {
    if thinking {
        Chunk::Thinking
    } else {
        Chunk::Answer
    }
}

fn filled(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        _ => false,
    }
}

/// The gaps between consecutive chunks, split into generation and stalls.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Gaps {
    active: Duration,
    count: u32,
    stalled: Duration,
    stalls: u32,
}

impl Gaps {
    fn add(&mut self, gap: Duration, stall: bool) {
        let (time, count) = if stall {
            (&mut self.stalled, &mut self.stalls)
        } else {
            (&mut self.active, &mut self.count)
        };
        *time += gap;
        *count += 1;
    }

    fn plus(self, other: Gaps) -> Gaps {
        Gaps {
            active: self.active + other.active,
            count: self.count + other.count,
            stalled: self.stalled + other.stalled,
            stalls: self.stalls + other.stalls,
        }
    }

    /// Counts the stalls as generation.
    fn without_stalls(self) -> Gaps {
        Gaps {
            active: self.active + self.stalled,
            count: self.count + self.stalls,
            ..Gaps::default()
        }
    }

    /// When most gaps are long, the model is slow; it does not stall.
    fn settled(self) -> Gaps {
        if self.stalls > self.count && self.stalls + self.count >= MIN_GAPS {
            self.without_stalls()
        } else {
            self
        }
    }

    /// The speed of `tokens` spread over these chunks. The first chunk, and the first one after a
    /// stall, were generated before the measured time, so their share of the tokens is left out.
    fn speed(self, tokens: u64, floor: Duration) -> Option<Speed> {
        let chunks = self.count + self.stalls + 1;
        let burst = self.active < floor * self.count;
        if chunks <= MIN_GAPS || self.active < MIN_ACTIVE || burst {
            return None;
        }
        let speed = Speed {
            tokens: tokens as f64 * f64::from(self.count) / f64::from(chunks),
            ms: ms(self.active),
        };
        (tokens > 0 && speed.per_second() <= MAX_TOKENS_PER_SECOND).then_some(speed)
    }
}

/// Tokens and the time that generated them; turns add up.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Speed {
    pub tokens: f64,
    pub ms: f64,
}

impl Speed {
    pub fn per_second(self) -> f64 {
        self.tokens / self.ms * 1_000.0
    }
}

/// The result of one response.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Timing {
    /// `None` when the chunks do not show the speed: too few, too short, or delivered at once.
    pub speed: Option<Speed>,
    pub ttft_ms: Option<f64>,
    /// First to last chunk.
    pub stream_ms: Option<f64>,
    pub stall_ms: f64,
    pub stalls: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Meter {
    started: Instant,
    stall_after: Duration,
    first: Option<Instant>,
    last: Option<(Chunk, Instant)>,
    answer: Gaps,
    thinking: Gaps,
}

impl Meter {
    pub fn new(started: Instant, stall_after: Duration) -> Self {
        Self {
            started,
            stall_after,
            first: None,
            last: None,
            answer: Gaps::default(),
            thinking: Gaps::default(),
        }
    }

    pub fn started(&self) -> Instant {
        self.started
    }

    pub fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    pub fn chunk(&mut self, chunk: Chunk, now: Instant) {
        self.first.get_or_insert(now);
        if let Some((previous, at)) = self.last {
            let gap = now.saturating_duration_since(at);
            let stall = gap >= self.stall_after && chunk != Chunk::WholeCall;
            // The gap between thinking and the answer belongs to the thinking.
            if previous == Chunk::Thinking || chunk == Chunk::Thinking {
                self.thinking.add(gap, stall);
            } else {
                self.answer.add(gap, stall);
            }
        }
        self.last = Some((chunk, now));
    }

    /// `output` includes the `reasoning` tokens, when the provider reports them. `floor` is the
    /// shortest mean gap that pi's own delivery cannot explain.
    pub fn finish(&self, output: u64, reasoning: u64, floor: Duration) -> Timing {
        let answer = self.answer.settled();
        let all = self.answer.plus(self.thinking);
        let (speed, shown) = if reasoning == 0 {
            let all = all.settled();
            (all.speed(output, floor), all)
        } else {
            // Providers hide or shorten the thinking, so only the answer shows the speed. When the
            // answer is too short, the whole stream gives a lower bound if the thinking streamed.
            let speed = answer
                .speed(output.saturating_sub(reasoning), floor)
                .or_else(|| {
                    let streamed = self.thinking.count + self.thinking.stalls >= MIN_GAPS;
                    streamed
                        .then(|| all.without_stalls().speed(output, floor))
                        .flatten()
                });
            (speed, answer)
        };
        let since = |from: Instant, to: Instant| ms(to.saturating_duration_since(from));
        Timing {
            speed,
            ttft_ms: self.first.map(|first| since(self.started, first)),
            stream_ms: self
                .first
                .zip(self.last)
                .map(|(first, (_, last))| since(first, last)),
            stall_ms: ms(shown.stalled),
            stalls: shown.stalls,
        }
    }
}

pub fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

#[cfg(test)]
#[path = "meter_tests.rs"]
mod tests;
