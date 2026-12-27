use crate::command::{Change, PRESETS};
use crate::config::{Config, DEFAULTS, overlay, text};
use crate::paint::plain;
use pi_ext_sdk::prelude::*;

pub const PAGES: &[&str] = &[
    "Appearance",
    "Editor",
    "User messages",
    "Thinking",
    "Working line",
    "Tool display",
    "Footer",
    "Extension statuses",
    "Footer > Segments",
    "Footer > Git",
];

pub struct Row {
    pub label: String,
    pub value: String,
    pub next: Change,
}

fn field(config: &Config, path: &str, label: &str, choices: &str) -> Row {
    let value = config.components.pointer(path).unwrap_or(&Value::Null);
    let current = value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string());
    let options: Vec<_> = choices.split_whitespace().collect();
    let next = if options.is_empty() {
        json!(value != true)
    } else {
        let index = options
            .iter()
            .position(|v| *v == current)
            .map_or(0, |i| (i + 1) % options.len());
        let s = options[index];
        s.parse::<u32>().map_or_else(|_| json!(s), Value::from)
    };
    let mut patch = next;
    if path == "/toolDisplay/style" && patch != "native" {
        patch = DEFAULTS["toolPresets"][text(&patch)].clone();
    }
    let mut path = path[1..].split('/').rev();
    if patch.is_object() {
        path.next();
    }
    for key in path {
        patch = json!({(key):patch});
    }
    Row {
        label: label.into(),
        value: match current.as_str() {
            "true" => "enabled".into(),
            "false" => "disabled".into(),
            _ => current,
        },
        next: Change::Patch(json!({"components":patch})),
    }
}

pub fn rows(page: usize, c: &Config, keys: &[String]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut fields = |owner: &str, entries: &[(&str, &str, &str)]| {
        for (key, label, choices) in entries {
            rows.push(field(c, &format!("/{owner}/{key}"), label, choices));
        }
    };
    let star = "footer/styles/starship";
    match page {
        0 => {
            let current = PRESETS.iter().position(|id| {
                let mut after = c.components.clone();
                overlay(&mut after, &DEFAULTS["presets"][*id]);
                after == c.components
            });
            let next = current.map_or(0, |i| (i + 1) % PRESETS.len());
            rows.push(Row {
                label: "Preset".into(),
                value: current.map_or("Custom", |i| PRESETS[i]).into(),
                next: Change::Preset(PRESETS[next].into()),
            });
            let mode = text(&c.icons["mode"]);
            let next = match mode {
                "auto" => "nerd",
                "nerd" => "ascii",
                _ => "auto",
            };
            rows.push(Row {
                label: "Icons".into(),
                value: mode.into(),
                next: Change::Patch(json!({"icons":{"mode":next}})),
            });
        }
        1 => fields(
            "editor",
            &[
                ("enabled", "Editor", ""),
                (
                    "style",
                    "Style",
                    "opencode opencode-copy-friendly accent-rail minimalist",
                ),
                ("modelLabel", "Model label", "id name"),
                ("borderColorMode", "Border color", "static adaptive"),
                ("viewportIndicators", "Viewport indicators", ""),
                ("colorSource", "Colors", "terminal theme"),
            ],
        ),
        2 => fields(
            "userMessages",
            &[
                ("enabled", "User messages", ""),
                (
                    "style",
                    "Style",
                    "framed framed-copy-friendly compact labeled",
                ),
            ],
        ),
        3 => fields(
            "thinkingSteps",
            &[
                ("enabled", "Fold thinking", ""),
                ("mode", "Style", "tree rail streaming"),
            ],
        ),
        4 => fields(
            "workingLine",
            &[
                ("enabled", "Working line", ""),
                ("turnSummary", "Turn summary", ""),
                (
                    "spinner",
                    "Spinner",
                    "star-bloom braille pinwheel claude-inspired pulse",
                ),
                (
                    "spinnerIntervalMs",
                    "Spinner speed (ms)",
                    "60 80 100 140 200",
                ),
                ("placement", "Placement", "border above"),
                ("messages/custom", "Custom messages", ""),
                ("segments/tool", "Tool", ""),
                ("segments/elapsed", "Elapsed", ""),
                ("segments/thought", "Thinking time", ""),
                ("segments/tokens", "Tokens", ""),
                ("segments/tokenRate", "Token rate", ""),
            ],
        ),
        5 => fields(
            "toolDisplay",
            &[
                ("enabled", "Tool display", ""),
                ("style", "Preset", "native opencode balanced verbose"),
                ("readOutputMode", "Read output", "hidden summary preview"),
                ("searchOutputMode", "Search output", "hidden count preview"),
                ("bashOutputMode", "Bash output", "opencode summary preview"),
                ("previewLines", "Preview lines", "4 8 12 20"),
                ("diffViewMode", "Diff layout", "auto unified split"),
                ("diffCollapsedLines", "Diff lines", "12 24 48"),
            ],
        ),
        6 => {
            fields("footer", &[("style", "Style", "native starship hidden")]);
            if c.footer_style() == "starship" {
                fields(
                    "footer",
                    &[
                        ("colorSource", "Colors", "terminal theme"),
                        ("modelLabel", "Model label", "id name"),
                    ],
                );
                fields(
                    star,
                    &[
                        ("responsive", "Responsive", ""),
                        ("compactMaxLines", "Compact lines", "1 2 3 unlimited"),
                        ("separator", "Separator", "pipe dot chevron none"),
                        ("contextStyle", "Context", "text gauge text+gauge"),
                        ("pathDisplay/mode", "Path", "basename repository full"),
                        ("pathDisplay/depth", "Depth", "0 1 2 3 4 5"),
                    ],
                );
                for label in ["Segments", "Git"] {
                    rows.push(Row {
                        label: label.into(),
                        value: "→".into(),
                        next: Change::Patch(Value::Null),
                    });
                }
            }
        }
        7 => {
            let hidden = c.footer_style() == "hidden";
            let status = &c.components["extensionStatuses"];
            let mode = if hidden {
                &status["hidden"]
            } else {
                &c.star()["extensionStatuses"]
            };
            let default = mode["defaultPlacement"].as_str().unwrap_or("left");
            let mut all = keys.to_vec();
            for settings in [
                &status["visibility"],
                &mode["placements"],
                &mode["colorModes"],
            ] {
                if let Some(map) = settings.as_object() {
                    all.extend(map.keys().cloned());
                }
            }
            all.sort();
            all.dedup();
            for key in std::iter::once("").chain(all.iter().map(String::as_str)) {
                let is_default = key.is_empty();
                let visibility = status["visibility"][key]
                    .as_str()
                    .unwrap_or(text(&status["defaultVisibility"]));
                let current = if visibility == "hide" {
                    "off"
                } else {
                    mode["placements"][key].as_str().unwrap_or(default)
                };
                let next = match current {
                    "left" => "middle",
                    "middle" => "right",
                    "right" => "off",
                    _ => "left",
                };
                let mut patch = json!({});
                let visible = if next == "off" { "hide" } else { "show" };
                if is_default {
                    patch["extensionStatuses"]["defaultVisibility"] = json!(visible);
                } else {
                    patch["extensionStatuses"]["visibility"][key] = json!(visible);
                }
                let loc = if hidden {
                    &mut patch["extensionStatuses"]["hidden"]
                } else {
                    &mut patch["footer"]["styles"]["starship"]["extensionStatuses"]
                };
                if is_default {
                    loc["defaultPlacement"] = json!(next);
                } else {
                    loc["placements"][key] = json!(next);
                }
                rows.push(Row {
                    label: if is_default {
                        "Default placement".into()
                    } else {
                        plain(key)
                    },
                    value: current.into(),
                    next: Change::Patch(json!({"components":patch})),
                });
            }
        }
        8 | 9 => {
            for key in DEFAULTS["components"]["footer"]["styles"]["starship"]["segments"]
                .as_object()
                .unwrap()
                .keys()
            {
                if key.starts_with("git") == (page == 9) {
                    fields(star, &[(&format!("segments/{key}"), key, "")]);
                }
            }
            if page == 9 {
                fields(
                    star,
                    &[
                        ("gitBranch/maxLength", "Branch length", "full 12 24 48"),
                        ("gitCommit/onlyDetached", "Only detached", ""),
                        ("gitCommit/showTag", "Show tag", ""),
                        ("gitMetrics/onlyNonzero", "Hide zero counts", ""),
                    ],
                );
            }
        }
        _ => unreachable!(),
    }
    rows
}
