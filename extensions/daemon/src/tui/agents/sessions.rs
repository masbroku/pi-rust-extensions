//! Live updates to the list and its selection.

use super::rows::matches;
use super::{Agents, CLOSED, Field};
use crate::proto::SessionInfo;
use crate::view;

impl Agents {
    pub fn set_sessions(&mut self, mut sessions: Vec<SessionInfo>) {
        view::sort(&mut sessions);
        let before = self.ids();
        self.sessions = sessions;
        self.keep_selection(&before);
    }

    pub fn upsert(&mut self, info: SessionInfo) {
        let group = view::group(&info);
        let at = self.sessions.iter().position(|s| s.id == info.id);
        // Recency orders the initial snapshot, not every tool call or status update.
        if let Some(at) = at
            && view::group(&self.sessions[at]) == group
        {
            let before = (!self.query.is_empty()).then(|| self.ids());
            self.sessions[at] = info;
            if let Some(before) = before {
                self.keep_selection(&before);
            }
            return;
        }
        let before = self.ids();
        if let Some(at) = at {
            self.sessions.remove(at);
        }
        let first = self.sessions.partition_point(|s| view::group(s) < group);
        self.sessions.insert(first, info);
        self.keep_selection(&before);
    }

    pub fn remove(&mut self, id: &str) {
        let before = self.ids();
        self.sessions.retain(|s| s.id != id);
        self.keep_selection(&before);
    }

    /// Reveal the newly started agent or the one we just left.
    pub fn select(&mut self, id: String) {
        self.selected = Some(id);
        if !self.query.is_empty()
            && self
                .current()
                .is_some_and(|s| !matches(s, &self.query.text.to_lowercase()))
        {
            self.query = Field::default();
        }
        self.keep_selection(&[]);
    }

    pub(super) fn keep_selection(&mut self, before: &[String]) {
        let ids = self.ids();
        if self.selected.as_ref().is_some_and(|id| ids.contains(id)) {
            return;
        }
        if self.query.is_empty()
            && let Some(info) = self.current()
        {
            if view::group(info) == view::Group::Closed {
                self.selected = Some(CLOSED.into());
                self.peek = false;
            } else {
                // The selected session slipped below the fold of completed agents.
                self.expanded = true;
            }
            return;
        }
        let place = self
            .selected
            .as_ref()
            .and_then(|id| before.iter().position(|b| b == id))
            .unwrap_or(0);
        self.selected = ids.get(place.min(ids.len().saturating_sub(1))).cloned();
        self.peek = false;
    }
}
