use std::fmt::Write;
use std::path::Path;

use pi_ext_sdk::CompletionItem;
use pi_ext_sdk::prelude::*;

use crate::config::{self, Config, FILE};
use crate::rewrite::{self, Decision, Runtime};
use crate::{Session, Shared, Stats, lock};

pub const COMMANDS: &[(&str, &str)] = &[
    ("show", "Show active settings"),
    ("path", "Show settings paths"),
    ("verify", "Check the RTK executable"),
    ("preview", "Preview a rewrite without running the command"),
    ("stats", "Show session savings"),
    ("clear-stats", "Clear session counts"),
    ("reload", "Reload settings"),
    ("reset", "Reset saved settings"),
    ("help", "List RTK commands"),
];

pub fn complete(prefix: &str) -> Option<Vec<CompletionItem>> {
    let items: Vec<_> = COMMANDS
        .iter()
        .filter(|(name, _)| name.starts_with(prefix.trim()))
        .map(|(name, help)| CompletionItem::new(*name).description(*help))
        .collect();
    (!items.is_empty()).then_some(items)
}

fn show(session: &Session) -> String {
    format!(
        "RTK: {}\nSettings: {}\n{:#}",
        session.runtime.status(),
        session.source,
        json!(session.config)
    )
}

fn stats(stats: &Stats) -> String {
    let mut text = format!(
        "RTK session: {} rewrites, {} suggestions, {} errors",
        stats.rewrites, stats.suggestions, stats.failures
    );
    for (name, savings) in &stats.tools {
        write!(
            text,
            "\n{name}: {} characters saved across {} results",
            savings.saved, savings.results
        )
        .unwrap();
    }
    text
}

fn apply(state: &Shared, dir: &Path, action: Action) -> std::io::Result<String> {
    let mut session = lock(state);
    let (config, source) = match action {
        Action::Reload => config::load(dir)?,
        Action::Reset => (config::save(dir, None)?, FILE),
        Action::Change(key, value) => (config::save(dir, Some((key, value)))?, FILE),
    };
    session.config = config;
    session.source = source;
    session.notices = Default::default();
    session.runtime = Runtime::default();
    Ok(format!("RTK settings loaded from {source}."))
}

enum Action {
    Reload,
    Reset,
    Change(&'static str, Value),
}

const OPTIONS: &[(&str, &str)] = &[
    ("Enabled", "enabled"),
    ("Mode", "mode"),
    ("Rewrite notices", "showRewriteNotifications"),
    ("Missing RTK guard", "guardWhenRtkMissing"),
    ("Compact results", "outputCompaction.enabled"),
    ("Strip ANSI", "outputCompaction.stripAnsi"),
    ("Summarize tests", "outputCompaction.aggregateTestOutput"),
    ("Filter builds", "outputCompaction.filterBuildOutput"),
    ("Compact git status", "outputCompaction.compactGitOutput"),
    (
        "Group lint output",
        "outputCompaction.aggregateLinterOutput",
    ),
    ("Group search results", "outputCompaction.groupSearchOutput"),
    ("Track savings", "outputCompaction.trackSavings"),
    ("Limit characters", "outputCompaction.truncate.enabled"),
    ("Maximum characters", "outputCompaction.truncate.maxChars"),
    ("Compact reads", "outputCompaction.readCompaction.enabled"),
    (
        "Keep skills exact",
        "outputCompaction.preserveExactSkillReads",
    ),
    (
        "Filter source",
        "outputCompaction.sourceCodeFilteringEnabled",
    ),
    ("Source filter", "outputCompaction.sourceCodeFiltering"),
    ("Limit read lines", "outputCompaction.smartTruncate.enabled"),
    ("Maximum lines", "outputCompaction.smartTruncate.maxLines"),
];

async fn menu(host: &Host, config: Config) -> Result<Option<Action>> {
    let current = json!(config);
    let values: Vec<_> = OPTIONS
        .iter()
        .map(|(_, key)| key.split('.').fold(&current, |value, field| &value[field]))
        .collect();
    let labels: Vec<_> = OPTIONS
        .iter()
        .zip(&values)
        .map(|((label, _), value)| format!("{label}: {value}"))
        .collect();
    let Some(choice) = host.select("RTK settings", &labels).await? else {
        return Ok(None);
    };
    let Some(index) = labels.iter().position(|item| item == &choice) else {
        return Ok(None);
    };
    let (label, key) = OPTIONS[index];
    let value = match values[index] {
        Value::Bool(on) => json!(!on),
        Value::Number(n) => {
            let Some(raw) = host.input(label, Some(&n.to_string())).await? else {
                return Ok(None);
            };
            let Ok(value) = raw.trim().parse::<usize>() else {
                host.notify_error("Enter a positive whole number.").await?;
                return Ok(None);
            };
            json!(value)
        }
        _ => {
            let options: &[&str] = if key == "mode" {
                &["rewrite", "suggest"]
            } else {
                &["none", "minimal", "aggressive"]
            };
            let Some(value) = host.select(label, options).await? else {
                return Ok(None);
            };
            json!(value)
        }
    };
    Ok(Some(Action::Change(key, value)))
}

async fn probe(state: &Shared, cwd: &Path, preview: Option<&str>) -> std::io::Result<String> {
    let path = {
        let mut session = lock(state);
        session.runtime = Runtime::default();
        session.runtime.path(false)?.expect("guard disabled")
    };
    if let Some(command) = preview {
        if !rewrite::eligible(command) {
            return Ok("No rewrite.".into());
        }
        return Ok(match rewrite::decide(&path, cwd, command).await? {
            Decision::Keep => "No rewrite.".into(),
            Decision::Block(reason) => format!("Blocked: {reason}"),
            Decision::Replace(text) => text,
        });
    }
    let version = rewrite::verify(&path, cwd).await?;
    Ok(format!("{version}\n{}", path.display()))
}

pub async fn run(state: Shared, args: String, ctx: CommandCtx) -> Result<()> {
    let host = ctx.host();
    let dir = host.agent_dir();
    let response = match args.trim() {
        "" if host.has_ui() => {
            let config = lock(&state).config;
            let Some(action) = menu(host, config).await? else {
                return Ok(());
            };
            apply(&state, &dir, action)
        }
        "" | "show" => Ok(show(&lock(&state))),
        "path" => {
            let source = lock(&state).source;
            Ok(format!(
                "Read: {}\nWrite: {}",
                dir.join(source).display(),
                dir.join(FILE).display()
            ))
        }
        "stats" => Ok(stats(&lock(&state).stats)),
        "clear-stats" => {
            lock(&state).stats = Stats::default();
            Ok("RTK session counts cleared.".into())
        }
        "verify" => probe(&state, &host.cwd(), None).await,
        "preview" => Ok("Usage: /rtk preview <command>".into()),
        s if s.starts_with("preview ") => {
            probe(&state, &host.cwd(), Some(s[8..].trim_start())).await
        }
        "reload" => apply(&state, &dir, Action::Reload),
        "reset" => {
            if host.has_ui()
                && !host
                    .confirm(
                        "Reset RTK settings",
                        "Replace saved native settings with defaults?",
                    )
                    .await?
            {
                return Ok(());
            }
            apply(&state, &dir, Action::Reset)
        }
        "help" => Ok(COMMANDS
            .iter()
            .map(|(name, help)| format!("/rtk {name}: {help}"))
            .collect::<Vec<_>>()
            .join("\n")),
        _ => {
            return host
                .notify_error("Unknown RTK command. Use /rtk help.")
                .await;
        }
    };
    match response {
        Ok(message) => host.notify_info(message).await,
        Err(err) => {
            pi_ext_sdk::warn!("RTK command failed: {err}");
            host.notify_error(format!("RTK: {err}")).await
        }
    }
}
