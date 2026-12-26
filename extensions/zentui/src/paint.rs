use crate::config::{Config, text};
use pi_ext_sdk::{Theme, style};
use regex::Regex;
use std::sync::LazyLock;

pub fn plain(s: &str) -> String {
    style::strip(s)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

// Only SGR can pass through a publisher string. Never copy cursor movement,
// clipboard OSC, or an unterminated style into the next field.
pub fn original(s: &str) -> String {
    static SGR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;:]{0,80}m").unwrap());
    let mut result = String::new();
    let mut pos = 0;
    for seq in SGR.find_iter(s) {
        result.push_str(&plain(&s[pos..seq.start()]));
        result.push_str(seq.as_str());
        pos = seq.end();
    }
    result.push_str(&plain(&s[pos..]));
    if pos > 0 && !result.ends_with("\x1b[0m") {
        result.push_str("\x1b[0m");
    }
    result
}

fn color_code(name: &str, bg: bool) -> Option<String> {
    let base = if bg { 48 } else { 38 };
    if let Some(hex) = name
        .strip_prefix('#')
        .filter(|v| v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        let hex = match hex.len() {
            3 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 => hex.to_owned(),
            _ => return None,
        };
        let rgb = u32::from_str_radix(&hex, 16).ok()?;
        return Some(format!(
            "{base};2;{};{};{}",
            rgb >> 16,
            rgb >> 8 & 255,
            rgb & 255
        ));
    }
    if let Ok(n) = name.parse::<u8>() {
        return Some(format!("{base};5;{n}"));
    }
    let names = [
        "black", "red", "green", "yellow", "blue", "purple", "cyan", "white",
    ];
    let n = names
        .iter()
        .position(|&s| s == name.trim_start_matches("bright-"))?;
    Some((base - 8 + n + if name.starts_with("bright-") { 60 } else { 0 }).to_string())
}

pub fn paint(theme: &Theme, themed: bool, spec: &str, s: &str) -> String {
    if s.is_empty() || spec.trim().is_empty() {
        return s.into();
    }
    let mut codes = Vec::new();
    let mut token = None;
    for raw in spec.split_whitespace() {
        let lower = raw.to_ascii_lowercase();
        let name = lower.as_str();
        let modifier = match name {
            "bold" => "1",
            "dim" | "dimmed" => "2",
            "italic" => "3",
            "underline" => "4",
            _ => "",
        };
        if !modifier.is_empty() {
            codes.push(modifier.to_owned());
            continue;
        }
        if themed && !name.contains(':') && !name.starts_with('#') && name.parse::<u8>().is_err() {
            token = Some(match name.trim_start_matches("bright-") {
                "red" => "error",
                "green" => "success",
                "yellow" => "warning",
                "cyan" | "blue" => "syntaxFunction",
                "purple" => "syntaxKeyword",
                "black" => "muted",
                "white" => "text",
                _ => raw,
            });
        } else if let Some(code) = color_code(
            name.trim_start_matches("fg:").trim_start_matches("bg:"),
            name.starts_with("bg:"),
        ) {
            codes.push(code);
        } else if theme.fg.contains_key(raw) {
            token = Some(raw);
        }
    }
    let value = if codes.is_empty() {
        s.to_owned()
    } else {
        format!("\x1b[{}m{s}\x1b[0m", codes.join(";"))
    };
    if let Some(key) = token {
        theme.fg(key, &value)
    } else {
        value
    }
}

pub fn footer(c: &Config, theme: &Theme, key: &str, s: &str) -> String {
    let footer = &c.components["footer"];
    let spec = footer["colors"][key]
        .as_str()
        .unwrap_or(text(&c.colors[key]));
    paint(theme, footer["colorSource"] == "theme", spec, s)
}
