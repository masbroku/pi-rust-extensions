//! Allow rules that live only for the current session.

use std::path::Path;
use std::sync::Mutex;

use crate::rules::{ClaudeRule, Decision, Kind, Rule, Source, split_claude};

#[derive(Debug, Default)]
pub struct Session {
    id: Option<String>,
    rules: Vec<Rule>,
}

impl Session {
    /// Drops remembered rules when the session changes.
    pub fn sync(&mut self, id: Option<&str>) {
        if self.id.as_deref() != id {
            self.id = id.map(str::to_owned);
            self.rules.clear();
        }
    }

    pub fn clear(&mut self) {
        self.id = None;
        self.rules.clear();
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Remembers a Claude-syntax allow rule until the session ends.
    pub fn allow(&mut self, text: &str, cwd: &Path) {
        let Some((tool, spec)) = split_claude(text) else {
            return;
        };
        if !self.rules.iter().any(|r| r.text == text) {
            self.rules.push(Rule {
                source: Source::PiGlobal,
                decision: Decision::Allow,
                text: text.to_owned(),
                file: "<session>".into(),
                justification: None,
                kind: Kind::Claude(ClaudeRule {
                    tool,
                    spec,
                    anchor: cwd.to_path_buf(),
                }),
            });
        }
    }
}

pub type SharedSession = Mutex<Session>;

pub fn new() -> SharedSession {
    Mutex::new(Session::default())
}
