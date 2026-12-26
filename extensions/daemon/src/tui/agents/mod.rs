//! The agents view: the sessions of the daemon, grouped by what they need from the user, above
//! an input that starts new agents and answers the selected one. This module does no IO: keys
//! become [`Action`]s that `run` carries out.

mod input;
mod keys;
mod preview;
mod render;
mod rows;
mod run;
mod sessions;

use std::time::Instant;

pub use run::{AgentsView, End};

use super::field::Field;
use super::paint::{Note, Tone};
use crate::proto::SessionInfo;
use rows::Row;

/// The id of the row that shows the rest of the completed agents.
const MORE: &str = "\0more";
const CLOSED: &str = "\0closed";

/// A key that needs a second press within two seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Armed {
    Remove(String),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Find,
    Rename { id: String },
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    State,
    Directory,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Worktree {
    #[default]
    Off,
    Auto,
    Branch(String),
}

/// Where and how the view starts new agents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    pub cwd: String,
    /// The git branch of `cwd`.
    pub branch: Option<String>,
    pub model: Option<String>,
    pub worktree: Worktree,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    /// Leave the view; `back` returns to the conversation it was opened from.
    Quit {
        back: bool,
    },
    /// Return to the shell, even when the view was opened from pi.
    Shell,
    Open(String),
    /// Show this agent in the peek panel and mark it as seen.
    Peek(String),
    Start {
        dir: Option<String>,
        text: String,
        open: bool,
    },
    SetCwd(String),
    Reply {
        id: String,
        text: String,
    },
    Abort(String),
    Stop(String),
    Remove(String),
    Rename {
        id: String,
        name: String,
    },
    Pin {
        id: String,
        pinned: bool,
    },
}

pub struct Agents {
    pub sessions: Vec<SessionInfo>,
    pub mode: Mode,
    pub group_by: GroupBy,
    pub input: Field,
    pub query: Field,
    pub selected: Option<String>,
    pub peek: bool,
    pub transcript: Option<(String, preview::Transcript)>,
    pub target: Target,
    pub note: Option<Note>,
    pub frame: usize,
    /// The label of the conversation that Esc returns to.
    pub back: Option<String>,
    /// The key that leaves an open agent running, for the help.
    pub leave_key: String,
    /// Shows every completed agent.
    expanded: bool,
    show_closed: bool,
    top: usize,
    page: usize,
    help_top: usize,
    armed: Option<(Armed, Instant)>,
}

impl Agents {
    pub fn new(cwd: String) -> Agents {
        Agents {
            sessions: Vec::new(),
            mode: Mode::Normal,
            group_by: GroupBy::State,
            input: Field::default(),
            query: Field::default(),
            selected: None,
            peek: false,
            transcript: None,
            target: Target {
                cwd,
                ..Target::default()
            },
            note: None,
            frame: 0,
            back: None,
            leave_key: String::new(),
            expanded: false,
            show_closed: false,
            top: 0,
            page: 10,
            help_top: 0,
            armed: None,
        }
    }

    pub fn current(&self) -> Option<&SessionInfo> {
        let id = self.selected.as_deref()?;
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Shows only the sessions that match `query`.
    pub fn find(&mut self, query: &str) {
        self.query = Field::with(query);
        self.keep_selection(&[]);
    }

    fn move_by(&mut self, delta: isize) -> Action {
        let ids = self.ids();
        if ids.is_empty() {
            return Action::None;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|id| ids.iter().position(|i| i == id))
            .unwrap_or(0) as isize;
        let next = (at + delta).clamp(0, ids.len() as isize - 1) as usize;
        if next == at as usize {
            return Action::None;
        }
        self.selected = Some(ids[next].clone());
        self.peek &= self.current().is_some();
        match self.current() {
            Some(info) if self.peek => Action::Peek(info.id.clone()),
            _ => Action::None,
        }
    }

    pub fn tell(&mut self, tone: Tone, text: impl Into<String>) {
        self.note = Some(Note::new(tone, text));
    }

    /// Whether anything on the screen moves.
    pub fn animating(&self) -> bool {
        self.note.as_ref().is_some_and(|n| n.tone == Tone::Busy)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod render_tests;

#[cfg(all(test, unix))]
mod preview_tests;
