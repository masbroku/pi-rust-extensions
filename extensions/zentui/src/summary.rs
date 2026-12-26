use crate::config::{DEFAULTS, text};
use crate::metadata::{count, duration};
use crate::paint::{paint, plain};
use crate::template::{self, Values};
use pi_ext_sdk::EntryRender;
use pi_ext_sdk::prelude::*;
use regex::Regex;
use std::sync::LazyLock;

pub const KIND: &str = "zentui-turn-summary";

pub fn format(s: &str) -> String {
    let mut depth = 0usize;
    let safe = plain(s);
    let too_deep = safe.chars().any(|ch| {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth > 8
    });
    if too_deep || safe.trim().is_empty() || s.encode_utf16().count() > 2048 {
        text(&DEFAULTS["components"]["workingLine"]["turnSummaryFormat"]).into()
    } else {
        safe
    }
}

pub fn prefix(config: &Value, theme: &Theme) -> String {
    let themed = config["colorSource"] == "theme";
    let spec = config["colors"]["turnSummary"]
        .as_str()
        .unwrap_or(if themed { "accent" } else { "bold cyan" });
    let sample = paint(theme, themed, spec, "X");
    sample
        .split_once('X')
        .map_or("", |(prefix, _)| prefix)
        .to_owned()
}

pub fn render(req: &EntryRender) -> Option<Vec<String>> {
    static SGR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:\x1b\[[0-9;:]*m){0,4}$").unwrap());
    let entry = &req.entry["data"];
    let v = entry["version"].as_u64()?;
    if !(1..=5).contains(&v) {
        return None;
    }
    let prefix = if v == 1 {
        "\x1b[1;36m"
    } else {
        entry["stylePrefix"].as_str()?
    };
    if prefix.len() > 96 || !SGR.is_match(prefix) {
        return None;
    }
    let mut values = Values::new();
    values.insert("sep".into(), " · ".into());
    values.insert(
        "turn_duration".into(),
        duration(entry["durationMs"].as_u64()? / 1000),
    );
    if let Some(ms) = entry["thoughtDurationMs"].as_u64().filter(|n| *n > 0) {
        values.insert("thought_duration".into(), duration(ms / 1000));
    }
    values.insert("input_tokens".into(), count(entry["input"].as_u64()?));
    values.insert("output_tokens".into(), count(entry["output"].as_u64()?));
    if let Some(rate) = entry["averageTokenRate"].as_f64().filter(|r| *r >= 0.) {
        values.insert("token_rate".into(), format!("{} tok/s avg", rate.round()));
    }
    if let Some(rate) = entry["cacheHitRate"].as_f64().filter(|r| *r >= 0.) {
        values.insert("cache_hit".into(), format!("{rate:.1}%"));
    }
    let format = if v >= 4 {
        format(entry["format"].as_str()?)
    } else {
        "Turn took $turn_duration( · thought for $thought_duration) · ↑$input_tokens ↓$output_tokens".into()
    };
    let row = template::render(&template::parse(&format), &values);
    let margin = if row.starts_with(' ') { "" } else { " " };
    Some(vec![style::truncate(
        &format!("{prefix}{margin}{row}\x1b[0m"),
        req.width,
    )])
}
