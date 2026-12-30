//! Argument completions of `/agents`.

use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{CompletionItem, complete_words};

use crate::app::App;
use crate::ui;

/// The subcommands. A trailing space marks one that takes a run or an agent.
pub(crate) const WORDS: [&str; 16] = [
    "runs",
    "list",
    "fleet",
    "observe ",
    "output ",
    "steer ",
    "stop ",
    "resume ",
    "bg ",
    "settings",
    "schedules",
    "workflows",
    "enable ",
    "disable ",
    "eject ",
    "help",
];

pub(crate) async fn completions(
    app: &App,
    host: &Host,
    prefix: &str,
) -> Result<Option<Vec<CompletionItem>>> {
    let action = prefix.split_whitespace().next().unwrap_or_default();
    let mut items: Vec<CompletionItem> = WORDS.into_iter().map(CompletionItem::new).collect();
    if ui::has_background(host).await? {
        items.push(CompletionItem::new("background"));
    }
    items.extend(agent_items(app, host, "", |_| true));
    items.extend(run_items(app, "", ""));
    items.extend(match action {
        "enable" | "disable" => agent_items(app, host, action, |_| true),
        "eject" => agent_items(app, host, action, |agent| agent.read_only()),
        "observe" | "output" | "stop" | "bg" => run_items(app, action, ""),
        "steer" | "resume" => run_items(app, action, " "),
        _ => Vec::new(),
    });
    Ok(complete_words(prefix, items))
}

/// `<action> <name>`, or only the name without an action.
fn argument(action: &str, name: &str) -> String {
    format!("{action} {name}").trim_start().to_owned()
}

fn agent_items(
    app: &App,
    host: &Host,
    action: &str,
    offered: impl Fn(&crate::agent::AgentDef) -> bool,
) -> Vec<CompletionItem> {
    let agents = app.agents(host).into_iter();
    agents
        .filter(offered)
        .map(|agent| {
            CompletionItem::new(argument(action, &agent.name)).description(agent.description)
        })
        .collect()
}

fn run_items(app: &App, action: &str, end: &str) -> Vec<CompletionItem> {
    let runs = app.runs.all().into_iter();
    runs.map(|run| {
        CompletionItem::new(format!("{}{end}", argument(action, &run.handle))).description(run.task)
    })
    .collect()
}
