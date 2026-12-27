use crate::config::{Config, DEFAULTS, text};
use crate::layout::{self, join};
use crate::metadata::{self, Data};
use crate::paint::{paint, plain};
use crate::template::{self, Values};
use pi_ext_sdk::{ChatStyle, PromptLayout, Theme, style};

pub fn chat(c: &Config, theme: &Theme) -> ChatStyle {
    let mut chat = ChatStyle::default();
    let editor = &c.components["editor"];
    if editor["enabled"] == true {
        let style = text(&editor["style"]);
        chat.rounded_editor = style != "accent-rail";
        chat.prompt_layout = match style {
            "opencode" | "opencode-copy-friendly" if c.working()["placement"] == "above" => {
                Some(PromptLayout::Harbor)
            }
            "opencode" | "opencode-copy-friendly" => Some(PromptLayout::Caret),
            "minimalist" => Some(PromptLayout::Frame),
            _ => None,
        };
        if editor["borderColorMode"] != "adaptive" {
            let fallback = if style == "accent-rail" {
                "accent"
            } else {
                "borderMuted"
            };
            let border = editor["colors"]["border"]
                .as_str()
                .filter(|s| s.starts_with('#') || theme.fg.contains_key(*s))
                .unwrap_or(fallback);
            chat.editor_border_color = Some(border.to_owned());
        }
    }
    let user = &c.components["userMessages"];
    if user["enabled"] == true {
        chat.user_message_style = Some(text(&user["style"]).to_owned());
        let glyph = match text(&user["style"]) {
            "labeled" => "User",
            "framed-copy-friendly" => "›",
            _ => user[if c.icons["ascii"] == true {
                "asciiRail"
            } else {
                "rail"
            }]
            .as_str()
            .unwrap_or(text(&c.icons["rail"])),
        };
        let themed = user["colorSource"] == "theme";
        let accent =
            user["colors"]["accent"]
                .as_str()
                .unwrap_or(if themed { "accent" } else { "blue" });
        chat.user_prefix = Some(format!(
            "{} ",
            paint(theme, themed, accent, &style::truncate(&plain(glyph), 8))
        ));
    }
    let thinking = &c.components["thinkingSteps"];
    chat.collapse_thinking = thinking["enabled"] == true && thinking["mode"] != "streaming";
    chat
}

pub fn metadata(c: &Config, data: &Data, w: usize) -> Vec<String> {
    let editor = &c.components["editor"];
    let style = text(&editor["style"]);
    if editor["enabled"] != true || style == "accent-rail" {
        return vec![];
    }
    let options = &editor["styles"][style];
    let mut vars = data.values(c, "editor");
    if let Some(model) = &data.snapshot.model {
        vars.insert("model_id".into(), plain(&model.id));
        vars.insert(
            "model_name".into(),
            plain(model.name.as_deref().unwrap_or_default()),
        );
    }
    let (pct, window) = data.context();
    vars.insert(
        "context".into(),
        metadata::context(pct, window, "text", false),
    );
    vars.insert("turn_duration".into(), data.active.clone());
    vars.insert("sep".into(), " · ".into());
    let themed = editor["colorSource"] == "theme";
    for (key, color, default) in [
        ("model", "model", if themed { "accent" } else { "blue" }),
        ("model_id", "model", "blue"),
        ("model_name", "model", "blue"),
        ("provider", "provider", "text"),
        ("thinking", "thinking", "muted"),
    ] {
        if let Some(value) = vars.get_mut(key) {
            let spec = editor["colors"][color].as_str().unwrap_or(default);
            *value = paint(&data.theme, themed, spec, value);
        }
    }
    if style == "minimalist" {
        return minimalist(options, &mut vars, w);
    }
    let mut format = text(&options["metadataFormat"]);
    if format.is_empty() {
        format = text(&DEFAULTS["components"]["editor"]["styles"]["opencode"]["metadataFormat"]);
    }
    let row = template::render(&template::parse(&plain(format)), &vars);
    if style::strip(&row).trim().is_empty() {
        vec![]
    } else {
        vec![style::truncate(&format!("  {row}"), w)]
    }
}

fn minimalist(options: &serde_json::Value, vars: &mut Values, w: usize) -> Vec<String> {
    vars.insert(
        "sep".into(),
        match text(&options["separator"]) {
            "pipe" => " | ",
            "dot" => " · ",
            "none" => " ",
            _ => " ─ ",
        }
        .into(),
    );
    let mut top_left = Vec::new();
    if options["showTimer"] == true {
        top_left.push("$turn_duration");
    }
    if options["showSessionName"] == true {
        top_left.push("$session_name");
    }
    let mut top_right = vec![
        "$extensions",
        "$model",
        "$thinking",
        "$fast_mode",
        "$context",
        "$codex_quota",
    ];
    if options["showCost"] == true {
        top_right.insert(0, "$cost");
    }
    if options["showCacheHit"] == true {
        top_right.push("$cache_hit");
    }
    let mut rows = Vec::new();
    for (slot, left, right) in [
        (
            "top",
            top_left.join("$join_sep"),
            top_right.join("$join_sep"),
        ),
        ("bottom", String::new(), "$cwd".into()),
    ] {
        let zones = [
            ("Left", left.as_str()),
            ("Middle", ""),
            ("Right", right.as_str()),
        ]
        .map(|(key, fallback)| {
            let format = options["formats"][format!("{slot}{key}")]
                .as_str()
                .unwrap_or(fallback);
            template::render(&template::parse(&plain(format)), vars)
        });
        if !join(zones.each_ref().map(String::as_str), "")
            .trim()
            .is_empty()
        {
            if let Some(lines) = layout::wide(&zones, w, true, true) {
                rows.extend(lines);
            } else {
                rows.push(style::truncate(
                    &join(zones.each_ref().map(String::as_str), " "),
                    w,
                ));
            }
        }
    }
    rows
}
