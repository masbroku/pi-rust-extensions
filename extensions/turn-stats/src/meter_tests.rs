use pi_ext_sdk::serde_json::json;

use super::*;

const FLOOR: Duration = Duration::from_millis(1);

/// Feeds chunks after the given gaps in milliseconds, the first one 300 ms after the start.
fn stream(chunks: impl IntoIterator<Item = (Chunk, f64)>) -> Meter {
    let start = Instant::now();
    let mut now = start + Duration::from_millis(300);
    let mut meter = Meter::new(start, Duration::from_millis(500));
    for (index, (chunk, gap)) in chunks.into_iter().enumerate() {
        if index > 0 {
            now += Duration::from_secs_f64(gap / 1_000.0);
        }
        meter.chunk(chunk, now);
    }
    meter
}

fn even(chunk: Chunk, count: usize, gap: f64) -> impl Iterator<Item = (Chunk, f64)> {
    std::iter::repeat_n((chunk, gap), count)
}

fn rate(timing: Timing) -> Option<f64> {
    timing.speed.map(|speed| speed.per_second().round())
}

#[test]
fn an_even_stream_gives_its_speed_without_the_first_token_wait() {
    // 101 chunks of 5 tokens, 20 ms apart: 250 tokens per second.
    let timing = stream(even(Chunk::Answer, 101, 20.0)).finish(505, 0, FLOOR);
    assert_eq!(rate(timing), Some(250.0));
    assert_eq!(timing.ttft_ms, Some(300.0));
    assert_eq!(timing.stream_ms.map(f64::round), Some(2_000.0));
    assert_eq!((timing.stall_ms, timing.stalls), (0.0, 0));
}

#[test]
fn stalls_are_counted_and_left_out_of_the_speed() {
    let mut chunks: Vec<_> = even(Chunk::Answer, 101, 20.0).collect();
    chunks[30].1 = 2_000.0;
    chunks[60].1 = 500.0;
    chunks[80].1 = 499.0;
    let timing = stream(chunks).finish(505, 0, FLOOR);
    assert_eq!(timing.stalls, 2);
    assert_eq!(timing.stall_ms.round(), 2_500.0);
    // 98 gaps with 5 tokens each in 97 × 20 + 499 ms.
    assert_eq!(rate(timing), Some((98.0_f64 * 5.0 / 2.439).round()));
}

#[test]
fn a_slow_model_is_not_one_long_stall() {
    let timing = stream(even(Chunk::Answer, 11, 800.0)).finish(11, 0, FLOOR);
    assert_eq!((timing.stall_ms, timing.stalls), (0.0, 0));
    assert_eq!(timing.speed.unwrap().per_second(), 1.25);
}

#[test]
fn bursts_and_short_streams_have_no_speed() {
    // Everything at once, as fast as pi delivers events.
    let burst = stream(even(Chunk::Answer, 1_000, 0.45));
    assert_eq!(burst.finish(4_000, 0, FLOOR).speed, None);
    // A proxy that flushes a buffer once per second.
    let pulses = (0..500).map(|i| (Chunk::Answer, if i % 50 == 0 { 1_000.0 } else { 0.45 }));
    assert_eq!(stream(pulses).finish(2_000, 0, FLOOR).speed, None);
    let few = stream(even(Chunk::Answer, 4, 100.0));
    assert_eq!(few.finish(40, 0, FLOOR).speed, None);
    let short = stream(even(Chunk::Answer, 10, 10.0));
    assert_eq!(short.finish(40, 0, FLOOR).speed, None);
    // One chunk, and no chunk at all.
    let one = stream(even(Chunk::Answer, 1, 0.0)).finish(900, 0, FLOOR);
    assert_eq!((one.speed, one.ttft_ms), (None, Some(300.0)));
    let none = stream([]).finish(900, 0, FLOOR);
    assert_eq!(none, Timing::default());
    // 50,000 tokens in one second were not generated in that second.
    let absurd = stream(even(Chunk::Answer, 101, 10.0));
    assert_eq!(absurd.finish(50_000, 0, FLOOR).speed, None);
}

#[test]
fn a_slow_host_raises_the_burst_floor() {
    let meter = stream(even(Chunk::Answer, 200, 4.0));
    assert!(meter.finish(1_000, 0, FLOOR).speed.is_some());
    let floor = Duration::from_millis(6);
    assert_eq!(meter.finish(1_000, 0, floor).speed, None);
}

#[test]
fn reported_reasoning_is_measured_on_the_answer_only() {
    // 2,000 hidden reasoning tokens behind three summary chunks, then 200 answer tokens.
    let thinking = even(Chunk::Thinking, 3, 4_000.0);
    let answer = even(Chunk::Answer, 101, 20.0).enumerate();
    let answer = answer.map(|(i, (chunk, gap))| (chunk, if i == 0 { 5_000.0 } else { gap }));
    let timing = stream(thinking.chain(answer)).finish(2_202, 2_000, FLOOR);
    assert_eq!(rate(timing), Some(100.0));
    assert_eq!(timing.stalls, 0, "waiting for hidden reasoning is no stall");
}

#[test]
fn a_short_answer_after_streamed_thinking_uses_the_whole_stream() {
    let thinking = even(Chunk::Thinking, 100, 20.0);
    let timing = stream(thinking.chain([(Chunk::Answer, 20.0)])).finish(505, 500, FLOOR);
    assert_eq!(rate(timing), Some(250.0));
    // Hidden thinking leaves nothing to measure.
    let hidden = stream(even(Chunk::Answer, 3, 20.0)).finish(505, 500, FLOOR);
    assert_eq!(hidden.speed, None);
}

#[test]
fn a_whole_tool_call_is_generation_time() {
    let text = even(Chunk::Answer, 21, 50.0);
    let timing = stream(text.chain([(Chunk::WholeCall, 4_000.0)])).finish(220, 0, FLOOR);
    assert_eq!(timing.stalls, 0);
    assert_eq!(rate(timing), Some(42.0));
}

#[test]
fn raw_events_of_each_api() {
    use Chunk::{Answer, Thinking, WholeCall};
    let choice = |delta: Value| json!({ "choices": [{ "index": 0, "delta": delta }] });
    let block = |kind: &str| json!({ "type": "content_block_delta", "delta": { "type": kind } });
    let parts = |parts: Value| json!({ "candidates": [{ "content": { "parts": parts } }] });
    let typed = |kind: &str| json!({ "type": kind });
    for (data, expected) in [
        (typed("message_start"), None),
        (typed("ping"), None),
        (typed("content_block_start"), None),
        (typed("message_delta"), None),
        (block("text_delta"), Some(Answer)),
        (block("input_json_delta"), Some(Answer)),
        (block("thinking_delta"), Some(Thinking)),
        (block("signature_delta"), None),
        (typed("response.created"), None),
        (typed("response.output_item.added"), None),
        (typed("response.output_text.delta"), Some(Answer)),
        (typed("response.output_text.done"), None),
        (
            typed("response.function_call_arguments.delta"),
            Some(Answer),
        ),
        (
            typed("response.reasoning_summary_text.delta"),
            Some(Thinking),
        ),
        (typed("response.completed"), None),
        (typed("text_delta"), Some(Answer)),
        (typed("thinking_delta"), Some(Thinking)),
        (typed("toolcall_start"), None),
        (choice(json!({ "role": "assistant", "content": "" })), None),
        (choice(json!({ "content": "Hi" })), Some(Answer)),
        (choice(json!({ "tool_calls": [{}] })), Some(Answer)),
        (
            choice(json!({ "content": null, "reasoning_content": "Hm" })),
            Some(Thinking),
        ),
        (
            choice(json!({ "content": [{ "type": "thinking", "thinking": [] }] })),
            Some(Thinking),
        ),
        (
            json!({ "choices": [], "usage": { "completion_tokens": 5 } }),
            None,
        ),
        (parts(json!([{ "text": "Hi" }])), Some(Answer)),
        (
            parts(json!([{ "text": "Hm", "thought": true }])),
            Some(Thinking),
        ),
        (
            parts(json!([{ "functionCall": { "name": "read" } }])),
            Some(WholeCall),
        ),
        (
            parts(json!([{ "text": "", "thoughtSignature": "x" }])),
            None,
        ),
        (
            json!({ "contentBlockDelta": { "delta": { "text": "Hi" } } }),
            Some(Answer),
        ),
        (
            json!({ "contentBlockDelta": { "delta": { "reasoningContent": {} } } }),
            Some(Thinking),
        ),
        (json!({ "metadata": { "usage": {} } }), None),
        (json!(null), None),
    ] {
        assert_eq!(raw_chunk(&data), expected, "{data}");
    }
}

#[test]
fn raw_events_that_end_a_response() {
    for data in [
        json!({ "type": "message_stop" }),
        json!({ "type": "response.completed" }),
        json!({ "type": "response.incomplete" }),
        json!({ "type": "done", "reason": "stop" }),
        json!({ "messageStop": { "stopReason": "end_turn" } }),
        json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }] }),
        json!({ "candidates": [{ "content": { "parts": [{ "text": "." }] }, "finishReason": "STOP" }] }),
    ] {
        assert!(raw_end(&data), "{data}");
    }
    for data in [
        json!({ "type": "content_block_stop" }),
        json!({ "type": "response.output_text.done" }),
        json!({ "choices": [{ "delta": { "content": "Hi" }, "finish_reason": null }] }),
        json!({ "choices": [], "usage": {} }),
        json!({ "candidates": [{ "content": {} }] }),
    ] {
        assert!(!raw_end(&data), "{data}");
    }
}
