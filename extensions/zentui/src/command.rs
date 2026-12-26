use crate::config::{self, Config, DEFAULTS, overlay, text};
use crate::{App, menu};
use pi_ext_sdk::CompletionItem;
use pi_ext_sdk::prelude::*;

pub const PRESETS: &[&str] = &["opencode", "opencode-copy-friendly", "rail", "minimalist"];
pub const ACTIONS: &[&str] = &["enable", "disable", "toggle"];
const ROUTES: &[&str] = &[
    "appearance",
    "editor",
    "messages",
    "user-messages",
    "thinking",
    "thinking-steps",
    "working-line",
    "tool-display",
    "footer",
    "statusline",
    "status",
    "status-line",
    "segments",
    "git",
    "extensions",
];

pub fn completions(prefix: &str) -> Option<Vec<CompletionItem>> {
    let prefix = prefix.trim_start().to_lowercase();
    let mut values: Vec<_> = ROUTES.iter().map(|s| s.to_string()).collect();
    values.push("migrate".into());
    values.extend(PRESETS.iter().map(|s| format!("preset {s}")));
    for target in ["editor", "messages", "statusline", "viewport-indicators"] {
        values.extend(ACTIONS.iter().map(|s| format!("{target} {s}")));
    }
    values.extend([
        "format clear".into(),
        "format $cwd on $git_branch $fill $context".into(),
    ]);
    let items: Vec<_> = values
        .into_iter()
        .filter(|s| s.starts_with(&prefix))
        .map(|s| {
            let label = match s.as_str() {
                "segments" => "segments — Footer > Segments",
                "git" => "git — Footer > Git",
                _ => &s,
            };
            CompletionItem::new(&s).label(label)
        })
        .collect();
    (!items.is_empty()).then_some(items)
}

pub enum Change {
    Patch(Value),
    Preset(String),
    Migrate,
}

fn remove(raw: &mut Value, path: &str, key: &str) {
    if let Some(map) = raw.pointer_mut(path).and_then(Value::as_object_mut) {
        map.remove(key);
    }
}

impl Change {
    pub fn apply(&self, raw: &mut Value) {
        let mut patch = match self {
            Self::Preset(id) => json!({"components": DEFAULTS["presets"][id]}),
            Self::Patch(p) => p.clone(),
            Self::Migrate => json!({"components": Config::new(raw).components}),
        };
        if !matches!(self, Self::Preset(_)) {
            let normalized = Config::new(raw);
            if let Some(components) = patch.get_mut("components").and_then(Value::as_object_mut) {
                for (owner, value) in components {
                    if !DEFAULTS["components"][owner].is_object() || !value.is_object() {
                        continue;
                    }
                    let mut selection = normalized.components[owner].clone();
                    if (value["style"].is_null() || matches!(self, Self::Migrate))
                        && let Some(style) = raw["components"][owner]["style"].as_str()
                        && !style.starts_with("polished")
                        && style != text(&selection["style"])
                    {
                        value["style"] = json!(style);
                    }
                    overlay(&mut selection, value);
                    *value = selection;
                }
            }
        }
        overlay(raw, &patch);
        if !patch["components"]["editor"]["style"].is_null() {
            remove(raw, "/components/editor/styles/polished", "copyFriendly");
        }
        if !patch["components"]["footer"]["style"].is_null() {
            remove(raw, "/components/footer", "enabled");
        }
        if !patch["components"]["userMessages"]["style"].is_null() {
            remove(
                raw,
                "/components/userMessages/styles/framed",
                "copyFriendly",
            );
        }
    }
}

fn direct(args: &str, config: &Config) -> Option<(Change, String)> {
    let mut words = args.split_whitespace();
    let first = words.next()?;
    if first.eq_ignore_ascii_case("preset") {
        let id = words.next()?;
        if !PRESETS.contains(&id) || words.next().is_some() {
            return None;
        }
        let label = match id {
            "rail" => "Rail",
            "minimalist" => "Minimalist",
            "opencode-copy-friendly" => "Opencode (copy-friendly)",
            _ => "Opencode",
        };
        return Some((Change::Preset(id.into()), format!("Preset saved: {label}")));
    }
    if first.eq_ignore_ascii_case("format") {
        let rest = args[first.len()..].trim();
        let (format, message) = if rest.is_empty() || rest.eq_ignore_ascii_case("clear") {
            (
                "",
                "Footer wide format cleared (using built-in segments; compactFormat unchanged)"
                    .into(),
            )
        } else {
            let value = rest
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(rest);
            (
                value,
                format!("Footer format: {}", crate::paint::plain(value)),
            )
        };
        let patch = json!({"components":{"footer":{"styles":{"starship":{"format":format}}}}});
        return Some((Change::Patch(patch), message));
    }
    let normalized = args.to_lowercase().replace(['_', '-'], " ");
    let mut action = None;
    let mut target = Vec::new();
    for word in normalized.split_whitespace() {
        match word {
            "toggle" => action = Some("toggle"),
            "enable" | "enabled" | "on" if action != Some("toggle") => action = Some("on"),
            "disable" | "disabled" | "off" => {
                action.get_or_insert("off");
            }
            _ => target.push(word),
        }
    }
    let (owner, key, label) = match target.join(" ").as_str() {
        "editor" => ("editor", "enabled", "Editor"),
        "messages" | "user messages" => ("userMessages", "enabled", "User messages"),
        "viewport indicators" | "viewportindicators" => {
            ("editor", "viewportIndicators", "Editor viewport indicators")
        }
        "status" | "status line" | "statusline" | "footer" => ("footer", "style", "Footer"),
        _ => return None,
    };
    let current = &config.components[owner][key];
    let enabled = match action? {
        "toggle" => current != true && current != "starship",
        "on" => true,
        _ => false,
    };
    let value = if owner == "footer" {
        json!(if enabled { "starship" } else { "native" })
    } else {
        json!(enabled)
    };
    let patch = json!({"components":{(owner):{(key):value}}});
    Some((
        Change::Patch(patch),
        format!("{label}: {}", if enabled { "enabled" } else { "disabled" }),
    ))
}

pub async fn run(app: &App, args: &str, ctx: &CommandCtx) -> Result<()> {
    let host = ctx.host();
    let ui = ctx.snapshot().has_ui;
    let args = args.trim();
    let config = app.config().await;
    let (change, message) = if args.eq_ignore_ascii_case("migrate") {
        if !ui
            || !host
                .confirm(
                    "Migrate Zentui settings?",
                    "Save the current settings for every component in zentui.json?",
                )
                .await?
        {
            return Ok(());
        }
        (Change::Migrate, "Zentui settings migrated".into())
    } else if let Some(direct) = direct(args, &config) {
        direct
    } else {
        let route = args.to_lowercase().replace(['_', ' '], "-");
        if !route.is_empty() && !ROUTES.contains(&route.as_str()) {
            if ui {
                host.notify_warning("Usage: /zentui [section] [enable|disable|toggle], /zentui preset <name>, or /zentui format <template>").await?;
            }
            return Ok(());
        }
        if ui && ctx.snapshot().mode.as_deref().is_none_or(|s| s == "tui") {
            return menu::show(app, ctx, &route).await;
        }
        return Ok(());
    };
    app.change(host, change).await?;
    if ui {
        host.notify_info(message).await?;
    }
    Ok(())
}

pub fn persist(host: &Host, change: Change) -> Result<Config> {
    let dir = host.agent_dir();
    let mut raw = config::read(&dir)?;
    change.apply(&mut raw);
    config::save(&dir, &raw)?;
    Ok(Config::new(&raw))
}
