//! Status line segments: what each one shows, its theme role, and its icon. Codex
//! `[tui] status_line` item names work as aliases, so a Codex list renders as is.

pub mod usage;

mod environment;
use environment::{dir_name, user_and_host};

use crate::model::{RunState, StatusSnapshot, format_cwd, format_tokens};
use crate::themes::Role;

pub use crate::items::{Item, ItemKind};

mod bar;
pub use bar::{BAR_CELLS, bar_cell_parts};
pub(crate) use bar::{STYLES as METER_STYLES, context_bar, meter};

macro_rules! segments {
    ($($variant:ident => $name:literal $(| $alias:literal)*),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Segment { $($variant),* }

        impl Segment {
            pub const ALL: &[Segment] = &[$(Segment::$variant),*];
            pub const NAMES: &[&str] = &[$($name),*];
            #[cfg(test)]
            pub const ALIASES: &[&str] = &[$($($alias,)*)*];

            /// The name used in `statusLine.segments` and `statusLine.colors`.
            pub fn name(self) -> &'static str {
                match self { $(Segment::$variant => $name),* }
            }

            /// A segment name or a Codex item name.
            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($name $(| $alias)* => Some(Segment::$variant),)* _ => None }
            }
        }
    };
}

segments! {
    Cwd => "cwd" | "current-dir",
    Dir => "dir",
    Project => "project" | "project-name",
    Branch => "branch" | "git-branch",
    Session => "session" | "thread-title" | "session-name",
    SessionId => "sessionId" | "session-id" | "thread-id",
    Model => "model",
    ModelWithReasoning => "modelWithReasoning" | "model-with-reasoning",
    Provider => "provider",
    Thinking => "thinking" | "reasoning",
    FastMode => "fastMode" | "fast-mode",
    Tokens => "tokens",
    TokensIn => "tokensIn" | "total-input-tokens",
    TokensOut => "tokensOut" | "total-output-tokens",
    TokensUsed => "tokensUsed" | "used-tokens",
    Cache => "cache",
    CacheHit => "cacheHit",
    Cost => "cost",
    Context => "context",
    ContextUsed => "contextUsed" | "context-used",
    ContextRemaining => "contextRemaining" | "context-remaining",
    ContextWindow => "contextWindow" | "context-window-size",
    ContextBar => "contextBar",
    ContextTokens => "contextTokens" | "context-tokens",
    ContextHeadroom => "contextHeadroom" | "context-headroom" | "tokensRemaining",
    Usage => "usage",
    UsageReset => "usageReset",
    Version => "version" | "codex-version",
    RunState => "runState" | "run-state",
    Subagents => "subagents",
    BackgroundTasks => "backgroundTasks",
    Daemon => "daemon",
    Extensions => "extensions",
    Time => "time",
    User => "user",
    Host => "host",
    Logo => "logo",
    ModelName => "modelName",
    RoutedModel => "routedModel",
    CacheRead => "cacheRead",
    CacheWrite => "cacheWrite",
    ContextRatio => "contextRatio",
    ActiveTools => "activeTools",
    Fill => "fill",
}

impl Segment {
    pub fn role(self, snapshot: &StatusSnapshot) -> Role {
        let percent = snapshot.context_percent().unwrap_or(0.0);
        match self {
            Segment::Cwd | Segment::Dir | Segment::Project => Role::Path,
            Segment::Branch => Role::Git,
            Segment::Session | Segment::SessionId => Role::Session,
            Segment::Model
            | Segment::ModelName
            | Segment::RoutedModel
            | Segment::ModelWithReasoning
            | Segment::Provider
            | Segment::Logo => Role::Model,
            Segment::Thinking => Role::Thinking,
            Segment::FastMode if snapshot.fast_mode.is_some_and(|mode| mode.active) => {
                Role::ContextWarn
            }
            Segment::FastMode => Role::Meta,
            Segment::Tokens | Segment::TokensIn | Segment::TokensOut | Segment::TokensUsed => {
                Role::Tokens
            }
            Segment::Cache | Segment::CacheRead | Segment::CacheWrite | Segment::CacheHit => {
                Role::Cache
            }
            Segment::Cost => Role::Cost,
            Segment::Context
            | Segment::ContextRatio
            | Segment::ContextUsed
            | Segment::ContextRemaining
            | Segment::ContextWindow
            | Segment::ContextTokens
            | Segment::ContextHeadroom
            | Segment::ContextBar => {
                if percent > 90.0 {
                    Role::ContextHigh
                } else if percent > 70.0 {
                    Role::ContextWarn
                } else {
                    Role::ContextOk
                }
            }
            Segment::Usage | Segment::UsageReset => usage::segment_role(snapshot),
            Segment::Version | Segment::User | Segment::Host | Segment::Fill => Role::Meta,
            Segment::RunState | Segment::ActiveTools | Segment::Extensions => Role::State,
            Segment::Subagents => Role::Model,
            Segment::BackgroundTasks => Role::Tokens,
            Segment::Daemon => Role::Session,
            Segment::Time => Role::Time,
        }
    }
}

/// What a segment shows, without its icon; `None` when it has nothing to show.
pub fn segment_text(segment: Segment, snapshot: &StatusSnapshot) -> Option<String> {
    segment_value(segment, snapshot).map(crate::labels::plain)
}

fn segment_value(segment: Segment, snapshot: &StatusSnapshot) -> Option<String> {
    let totals = &snapshot.totals;
    let percent = snapshot.context_percent();
    let join = |parts: Vec<Option<String>>| {
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    };
    let level = || {
        snapshot
            .model
            .as_ref()
            .filter(|model| model.reasoning)
            .map(|_| match snapshot.thinking.as_str() {
                "off" => "thinking off".to_string(),
                level => level.to_string(),
            })
    };
    match segment {
        Segment::Cwd => Some(format_cwd(&snapshot.cwd, snapshot.home.as_deref())),
        Segment::Dir => Some(dir_name(&snapshot.cwd, snapshot.home.as_deref())),
        Segment::Project => snapshot
            .project
            .clone()
            .or_else(|| Some(dir_name(&snapshot.cwd, None))),
        Segment::Branch => snapshot.branch.clone(),
        Segment::Session => snapshot.session_name.clone(),
        Segment::SessionId => {
            Some(snapshot.session_id.chars().take(8).collect()).filter(|id: &String| !id.is_empty())
        }
        Segment::Model | Segment::ModelWithReasoning => {
            let mut text = snapshot
                .model
                .as_ref()
                .map_or_else(|| "no-model".into(), |m| m.id.clone());
            let reasoning = segment == Segment::ModelWithReasoning;
            if reasoning && let Some(level) = level() {
                text.push_str(&format!(" {level}"));
            }
            if let Some((id, routed_level)) = &snapshot.routed {
                text.push_str(&format!(" → {id}"));
                if reasoning && let Some(level) = routed_level {
                    text.push_str(&format!(" {level}"));
                }
            }
            Some(text)
        }
        Segment::FastMode => {
            let mode = snapshot.fast_mode?;
            mode.available
                .then(|| if mode.active { "FAST" } else { "Fast off" }.into())
        }
        Segment::ModelName => snapshot.model.as_ref().map(|m| m.name.clone()),
        Segment::RoutedModel => snapshot.routed.as_ref().map(|(id, level)| match level {
            Some(level) => format!("→ {id} {level}"),
            None => format!("→ {id}"),
        }),
        Segment::ActiveTools => match snapshot.active_tools.as_slice() {
            [] => None,
            [name] => Some(name.clone()),
            [name, rest @ ..] => Some(format!("{name} +{}", rest.len())),
        },
        Segment::Provider => snapshot.model.as_ref().map(|model| model.provider.clone()),
        Segment::Thinking => level(),
        Segment::Tokens => join(vec![
            (totals.input > 0).then(|| format!("↑{}", format_tokens(totals.input))),
            (totals.output > 0).then(|| format!("↓{}", format_tokens(totals.output))),
        ]),
        Segment::TokensIn => Some(format!("{} in", format_tokens(totals.input))),
        Segment::TokensOut => Some(format!("{} out", format_tokens(totals.output))),
        Segment::TokensUsed => {
            let used = totals.input + totals.output + totals.cache_read + totals.cache_write;
            Some(format!("{} used", format_tokens(used)))
        }
        Segment::Cache => join(vec![
            (totals.cache_read > 0).then(|| format!("R{}", format_tokens(totals.cache_read))),
            (totals.cache_write > 0).then(|| format!("W{}", format_tokens(totals.cache_write))),
            segment_text(Segment::CacheHit, snapshot),
        ]),
        Segment::CacheRead => {
            (totals.cache_read > 0).then(|| format!("{} read", format_tokens(totals.cache_read)))
        }
        Segment::CacheWrite => (totals.cache_write > 0)
            .then(|| format!("{} written", format_tokens(totals.cache_write))),
        Segment::CacheHit => snapshot
            .cache_hit_rate
            .filter(|_| totals.cache_read > 0 || totals.cache_write > 0)
            .map(|rate| format!("CH{rate:.1}%")),
        Segment::Cost => (totals.cost != 0.0 || snapshot.subscription).then(|| {
            format!(
                "${:.3}{}",
                totals.cost,
                if snapshot.subscription { " (sub)" } else { "" }
            )
        }),
        Segment::Context => {
            let window = format_tokens(snapshot.context_window?);
            let auto = if snapshot.auto_compact { " (auto)" } else { "" };
            Some(match percent {
                Some(percent) => format!("{percent:.1}%/{window}{auto}"),
                None => format!("?/{window}{auto}"),
            })
        }
        Segment::ContextUsed => percent.map(|percent| format!("{percent:.0}% used")),
        Segment::ContextRemaining => {
            percent.map(|percent| format!("{:.0}% left", (100.0 - percent).max(0.0)))
        }
        Segment::ContextWindow => snapshot
            .context_window
            .map(|window| format!("{} window", format_tokens(window))),
        Segment::ContextTokens => snapshot
            .context
            .as_ref()?
            .tokens
            .map(|tokens| format!("{} context", format_tokens(tokens))),
        Segment::ContextHeadroom => snapshot
            .context_headroom()
            .map(|tokens| format!("{} tokens left", format_tokens(tokens))),
        Segment::ContextRatio => Some(format!(
            "{} / {}",
            format_tokens(snapshot.context.as_ref()?.tokens?),
            format_tokens(snapshot.context_window?)
        )),
        Segment::ContextBar => context_bar(snapshot, "braille"),
        Segment::Usage => usage::segment_text(snapshot, false),
        Segment::UsageReset => usage::segment_text(snapshot, true),
        Segment::Version => {
            (!snapshot.version.is_empty()).then(|| format!("v{}", snapshot.version))
        }
        Segment::RunState => Some(
            match snapshot.run_state {
                RunState::Idle => "○ idle",
                RunState::Working => "● working",
                RunState::Compacting => "◐ compacting",
                RunState::Blocked => "◆ blocked",
                RunState::Done => "✓ done",
                RunState::Error => "✗ error",
            }
            .to_string(),
        ),
        Segment::Subagents => snapshot.activity.get("subagents").cloned(),
        Segment::BackgroundTasks => snapshot.activity.get("background-tasks").cloned(),
        Segment::Daemon => snapshot.activity.get("daemon").cloned(),
        Segment::Extensions => {
            let others: Vec<_> = snapshot
                .activity
                .iter()
                .filter(|(id, _)| {
                    !matches!(id.as_str(), "subagents" | "background-tasks" | "daemon")
                })
                .map(|(_, text)| text.as_str())
                .collect();
            (!others.is_empty()).then(|| others.join(" · "))
        }
        Segment::Time => Some(crate::clock::local_hhmm()),
        Segment::User => user_and_host().0.clone(),
        Segment::Host => user_and_host().1.clone(),
        Segment::Logo => Some("π".to_string()),
        Segment::Fill => None,
    }
}
