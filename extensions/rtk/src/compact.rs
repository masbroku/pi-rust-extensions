use std::borrow::Cow;

use pi_ext_sdk::prelude::*;
use pi_ext_tool_results::clean::strip_ansi;

use crate::config::{Compaction, Filter};
use crate::filters::{self, Kind};
use crate::{Shared, lock};

const GAP: &str = "\n[RTK: middle omitted]\n";
const READ_GAP: &str = "\n[RTK: middle omitted; use offset and limit for exact lines]\n";

#[derive(Default)]
pub struct Savings {
    pub results: u64,
    pub saved: u64,
}

#[derive(Default)]
struct Changes {
    techniques: Vec<&'static str>,
    before: usize,
    after: usize,
    truncated: bool,
}

impl Changes {
    fn mark(&mut self, technique: &'static str) {
        if !self.techniques.contains(&technique) {
            self.techniques.push(technique);
        }
    }
}

struct Plan {
    kind: Option<Kind>,
    read: bool,
}

fn plan(event: &Value, cfg: &Compaction) -> Option<Plan> {
    if !cfg.enabled
        || event["isError"] == true
        || !event["details"]["toolResults"].is_null()
        || !event["details"]["rtkCompaction"].is_null()
    {
        return None;
    }
    let input = &event["input"];
    let tool = event["toolName"].as_str()?;
    let kind = match tool {
        "bash" => {
            let cmd = input["command"].as_str()?;
            if cmd.split_ascii_whitespace().take(2).eq(["rtk", "recall"]) {
                return None;
            }
            filters::bash(cmd, cfg)
        }
        "grep" => cfg.group_search_output.then_some(Kind::Search),
        "read" if cfg.read_compaction.enabled => {
            if !input["offset"].is_null() || !input["limit"].is_null() {
                return None;
            }
            let path = input["path"].as_str()?;
            if cfg.preserve_exact_skill_reads
                && path
                    .split(['/', '\\'])
                    .any(|s| s.eq_ignore_ascii_case("skills"))
            {
                return None;
            }
            (cfg.source_code_filtering_enabled && cfg.source_code_filtering != Filter::None)
                .then_some(Kind::Source(cfg.source_code_filtering))
        }
        _ => return None,
    };
    Some(Plan {
        kind,
        read: tool == "read",
    })
}

fn by_lines(text: &str, max: usize) -> Option<String> {
    text.lines().nth(max)?;
    let head = max / 2;
    let tail = max - head - 1;
    let end = text.match_indices('\n').nth(head - 1)?.0;
    let start = text
        .strip_suffix('\n')
        .unwrap_or(text)
        .rmatch_indices('\n')
        .nth(tail - 1)?
        .0
        + 1;
    Some(format!("{}{READ_GAP}{}", &text[..end], &text[start..]))
}

fn by_chars(text: &str, max: usize, read: bool, search: bool) -> Option<String> {
    if text.len() <= max {
        return None;
    }
    let gap = if read { READ_GAP } else { GAP };
    let keep = max - gap.len();
    let left = keep / 2;
    let right = keep - left;
    let (head, tail) = if text.is_ascii() {
        (left, text.len() - right)
    } else {
        text.chars().nth(max)?;
        (
            text.char_indices().nth(left)?.0,
            text.char_indices().rev().nth(right - 1)?.0,
        )
    };
    let mut first = &text[..head];
    let mut last = &text[tail..];
    if read || search {
        // Never manufacture partial edit anchors. Keep the location even for a giant first hit.
        first = first
            .rsplit_once('\n')
            .map_or(if read { "" } else { first }, |(left, _)| left);
        if !text[..tail].ends_with('\n') {
            last = last.split_once('\n').map_or("", |(_, right)| right);
        }
    }
    Some(format!("{first}{gap}{last}"))
}

fn shrink(raw: &str, plan: &Plan, cfg: &Compaction, changes: &mut Changes) -> Option<String> {
    if plan.read && raw.lines().nth(80).is_none() {
        return None;
    }
    let mut text = Cow::Borrowed(raw);
    if !plan.read && cfg.strip_ansi {
        if let Some(clean) = strip_ansi(raw) {
            text = Cow::Owned(clean);
            changes.mark("ansi");
        }
    }
    let search = matches!(plan.kind, Some(Kind::Search));
    if let Some(kind) = plan.kind {
        if let Some(short) = kind.apply(&text) {
            // Cutting grouped hits can omit the filename for the retained tail.
            if !search || !cfg.truncate.enabled || short.chars().count() <= cfg.truncate.max_chars {
                text = Cow::Owned(short);
                changes.mark(kind.name());
            }
        }
    }
    if plan.read && cfg.smart_truncate.enabled {
        if let Some(short) = by_lines(&text, cfg.smart_truncate.max_lines) {
            text = Cow::Owned(short);
            changes.mark("smart-truncate");
            changes.truncated = true;
        }
    }
    if cfg.truncate.enabled {
        if let Some(short) = by_chars(&text, cfg.truncate.max_chars, plan.read, search) {
            text = Cow::Owned(short);
            changes.mark("truncate");
            changes.truncated = true;
        }
    }
    match text {
        Cow::Owned(text) if !text.is_empty() && text.len() < raw.len() => {
            changes.before += raw.chars().count();
            changes.after += text.chars().count();
            Some(text)
        }
        _ => None,
    }
}

fn compact(event: &Value, cfg: &Compaction) -> Option<(EventReply, usize)> {
    let plan = plan(event, cfg)?;
    let blocks = event["content"].as_array()?;
    let mut changes = Changes::default();
    let mut patched = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        if block["type"] != "text" {
            continue;
        }
        if let Some(text) = block["text"]
            .as_str()
            .and_then(|raw| shrink(raw, &plan, cfg, &mut changes))
        {
            // A changed text block can be much larger than the reply. Copy only its other fields.
            patched.extend_from_slice(&blocks[patched.len()..i]);
            let mut fields = serde_json::Map::new();
            for (key, value) in block.as_object()? {
                if key != "text" {
                    fields.insert(key.clone(), value.clone());
                }
            }
            fields.insert("text".into(), Value::String(text));
            patched.push(Value::Object(fields));
        }
    }
    if patched.is_empty() {
        return None;
    }
    patched.extend_from_slice(&blocks[patched.len()..]);
    let mut patch = json!({});
    patch["content"] = Value::Array(patched);
    if event["details"].is_null() || event["details"].is_object() {
        patch["details"] = json!({"rtkCompaction": {
            "applied": true, "techniques": changes.techniques, "truncated": changes.truncated,
            "originalCharCount": changes.before, "compactedCharCount": changes.after
        }});
    }
    Some((
        EventReply::patch(patch),
        changes.before.saturating_sub(changes.after),
    ))
}

pub async fn handle(state: Shared, ev: EventCtx) -> Result<EventReply> {
    let config = lock(&state).config;
    if config.enabled {
        let output = config.output_compaction;
        if let Some((reply, saved)) = compact(ev.event(), &output) {
            if output.track_savings {
                let mut session = lock(&state);
                let stats = session
                    .stats
                    .tools
                    .entry(ev.event()["toolName"].as_str().unwrap().to_owned())
                    .or_default();
                stats.results += 1;
                stats.saved += saved as u64;
            }
            return Ok(reply);
        }
    }
    Ok(EventReply::none())
}

#[cfg(test)]
#[path = "compact_tests.rs"]
mod tests;
