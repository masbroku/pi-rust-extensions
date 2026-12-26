//! Renderer slots only. The original tool still owns validation, execution and results.
use crate::App;
use crate::config::text;
use crate::diff;
use crate::paint::plain;
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{ToolCallRender, ToolResultRender};
use std::sync::Arc;

const BUILTINS: &[&str] = &["read", "write", "edit", "bash", "grep", "find", "ls"];

pub(super) fn register(mut ext: Extension, app: &Arc<App>, cfg: &Value) -> Extension {
    if cfg["enabled"] != true || cfg["style"] == "native" {
        return ext;
    }
    let mut names: Vec<_> = BUILTINS
        .iter()
        .copied()
        .filter(|k| cfg["registerToolOverrides"][*k] != false)
        .collect();
    if let Some(custom) = cfg["customToolOverrides"].as_object() {
        for (name, options) in custom.iter().take(100) {
            if !name.is_empty()
                && name.len() <= 200
                && !BUILTINS.contains(&name.as_str())
                && (options == true || (options.is_object() && options["enabled"] != false))
            {
                names.push(name);
            }
        }
    }
    for name in names {
        let (calls, results) = (app.clone(), app.clone());
        ext = ext
            .render_tool_call(name, move |req: ToolCallRender, _| {
                let app = calls.clone();
                async move {
                    let view = app.view.lock().await;
                    Ok(Some(call(&req, view.config.tools(), &view.data.theme)))
                }
            })
            .render_tool_result(name, move |req: ToolResultRender, _| {
                let app = results.clone();
                async move {
                    let view = app.view.lock().await;
                    Ok(Some(result(&req, view.config.tools(), &view.data.theme)))
                }
            })
            .render_shell(name, "self");
    }
    ext
}

fn path(args: &Value, default: &str) -> String {
    let s = args["file_path"]
        .as_str()
        .or(args["path"].as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default);
    let home = pi_ext_sdk::paths::home_dir();
    let s = if !home.as_os_str().is_empty()
        && let Ok(rest) = std::path::Path::new(s).strip_prefix(home)
    {
        format!("~/{}", rest.display())
    } else {
        s.into()
    };
    plain(&s)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
fn lines(n: usize) -> String {
    plural(n, "line", "lines")
}
fn size(n: usize) -> String {
    match n {
        0..1024 => format!("{n}B"),
        1024..1048576 => format!("{:.1}KB", n as f64 / 1024.),
        _ => format!("{:.1}MB", n as f64 / 1048576.),
    }
}
fn edit_count(item: &Value) -> usize {
    if let Some(lines) = item["lines"].as_array() {
        return lines.len();
    }
    item["newText"]
        .as_str()
        .or(item["lines"].as_str())
        .unwrap_or_default()
        .lines()
        .count()
}

fn call(req: &ToolCallRender, cfg: &Value, theme: &Theme) -> Vec<String> {
    let name = req.tool_name.as_str();
    let a = &req.args;
    let title = theme.fg("toolTitle", &style::bold(&plain(name)));
    let accent = |s: &str| theme.fg("accent", s);
    let muted = |s: &str| theme.fg("muted", s);
    let limit = a["limit"].as_u64();
    let scope = path(a, ".");
    let row = match name {
        "bash" => {
            let cmd = text(&a["command"]);
            let cap = cfg["bashCommandPreviewLines"].as_u64().unwrap_or(1).min(80) as usize;
            let limit = if req.context.expanded || cap == 0 {
                20000
            } else {
                cap
            };
            let mut rows = Vec::new();
            for (i, line) in cmd.lines().take(limit).enumerate() {
                let marker = if i == 0 { "$ " } else { "  " };
                rows.push(style::truncate(
                    &format!("{}{}", accent(marker), plain(&line.replace('\t', "   "))),
                    req.width,
                ));
            }
            if rows.is_empty() {
                rows.push(style::truncate("$ ...", req.width));
            }
            let extra = cmd.lines().count().saturating_sub(limit);
            if extra > 0 {
                rows.push(style::truncate(
                    &muted(&format!("  ⎿  +{}", lines(extra))),
                    req.width,
                ));
            }
            return rows;
        }
        "read" => {
            let offset = a["offset"].as_u64();
            let first = offset.unwrap_or(1);
            let suffix = if let Some(n) = limit {
                format!(":{first}-{}", first.saturating_add(n).saturating_sub(1))
            } else if offset.is_some() {
                format!(":{first}")
            } else {
                String::new()
            };
            format!(
                "{title} {}{}",
                accent(&path(a, "...")),
                theme.fg("warning", &suffix)
            )
        }
        "grep" | "find" | "ls" => {
            let pattern = plain(text(&a["pattern"]));
            let (target, mut suffix) = match name {
                "grep" => (format!("/{pattern}/"), format!(" in {scope}")),
                "find" => (pattern, format!(" in {scope}")),
                _ => (scope, String::new()),
            };
            if name == "grep"
                && let Some(glob) = a["glob"].as_str()
            {
                suffix.push_str(&format!(" ({})", plain(glob)));
            }
            if let Some(n) = limit {
                suffix.push_str(&if name == "grep" {
                    format!(" limit {n}")
                } else {
                    format!(" (limit {n})")
                });
            }
            format!("{title} {}{}", accent(&target), muted(&suffix))
        }
        "write" | "edit" => {
            let suffix = if name == "edit" {
                let n = a["edits"].as_array().map_or_else(
                    || edit_count(a),
                    |edits| edits.iter().take(4000).map(edit_count).sum(),
                );
                format!(" ({})", lines(n))
            } else if let Some(content) = a["content"].as_str() {
                format!(
                    " ({} • {})",
                    lines(content.lines().count()),
                    size(content.len())
                )
            } else {
                String::new()
            };
            format!("{title} {}{}", accent(&path(a, "...")), muted(&suffix))
        }
        _ => {
            let args = a
                .as_object()
                .into_iter()
                .flatten()
                .take(32)
                .map(|(k, v)| plain(&format!("{k}: {v}")))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{title} ({args})")
        }
    };
    vec![style::truncate(&row, req.width)]
}

fn result(req: &ToolResultRender, cfg: &Value, theme: &Theme) -> Vec<String> {
    let name = req.tool_name.as_str();
    let search = matches!(name, "grep" | "find" | "ls");
    let mode = match name {
        "read" => text(&cfg["readOutputMode"]),
        "grep" | "find" | "ls" => text(&cfg["searchOutputMode"]),
        "bash" => text(&cfg["bashOutputMode"]),
        _ => cfg["customToolOverrides"][name]["outputMode"]
            .as_str()
            .unwrap_or("summary"),
    };
    let partial = req.options.is_partial || req.context.is_partial;
    let error = req.context.is_error || req.result["isError"] == true;
    let expanded = req.options.expanded || req.context.expanded;
    let mut rows = Vec::new();
    let text = req.text();
    let mut output = Vec::new();
    for line in text.lines().take(20000) {
        let clean = plain(&line.replace('\t', "   "));
        if !expanded && clean.is_empty() && output.last().is_some_and(String::is_empty) {
            continue;
        }
        output.push(clean);
    }
    if partial && name != "bash" {
        let action = match name {
            "read" => "reading...",
            "write" => "writing...",
            "edit" => "editing...",
            _ => "running...",
        };
        rows.push(theme.fg("warning", action));
    } else if error {
        if output.is_empty() {
            rows.push(theme.fg("error", &format!("{} failed.", plain(name))));
        }
        rows.extend(
            output
                .iter()
                .take(if expanded { 20000 } else { 10 })
                .map(|s| theme.fg("error", s)),
        );
    } else if matches!(name, "edit" | "write") {
        rows = diff::render(req, cfg, theme);
    } else if mode == "hidden" {
        return vec![];
    } else if output.is_empty() && name == "bash" {
        rows.push(theme.fg(
            "muted",
            if partial {
                "running..."
            } else {
                "↳ (no output)"
            },
        ));
    } else if !expanded && !partial && matches!(mode, "summary" | "count") {
        let n = if search {
            output.iter().filter(|l| !l.trim().is_empty()).count()
        } else {
            text.lines().count()
        };
        let label = match name {
            "read" => format!("loaded {}", lines(n)),
            "grep" => format!("{} returned", plural(n, "match", "matches")),
            "find" => format!("{} returned", plural(n, "result", "results")),
            "ls" => format!("{} returned", plural(n, "entry", "entries")),
            _ => format!("{} returned", lines(n)),
        };
        let hint = if cfg["showTruncationHints"] == true
            && req.result["details"]["truncation"]["truncated"] == true
        {
            " • truncated"
        } else {
            ""
        };
        rows.push(theme.fg("muted", &format!("↳ {label}{hint} • Ctrl+O to expand")));
    } else {
        let cap = if expanded {
            cfg["expandedPreviewMaxLines"]
                .as_u64()
                .filter(|n| *n > 0 && mode != "opencode")
                .unwrap_or(20000)
                .min(20000)
        } else if mode == "opencode" {
            cfg["bashCollapsedLines"].as_u64().unwrap_or(10).min(80)
        } else {
            cfg["previewLines"].as_u64().unwrap_or(8).clamp(1, 80)
        } as usize;
        let remaining = output.len().saturating_sub(cap);
        rows.extend(output.into_iter().take(cap));
        if cap == 0 {
            rows.push(theme.fg("muted", "↳ output hidden"));
        } else if remaining > 0 {
            let hint = if expanded {
                ""
            } else {
                " • Ctrl+O to expand"
            };
            rows.push(theme.fg(
                "muted",
                &format!(
                    "... ({remaining} more {}{hint})",
                    if remaining == 1 { "line" } else { "lines" }
                ),
            ));
        }
    }
    if search && !rows.is_empty() {
        rows.insert(0, String::new());
    }
    rows.into_iter()
        .map(|s| style::truncate(&s, req.width))
        .collect()
}
