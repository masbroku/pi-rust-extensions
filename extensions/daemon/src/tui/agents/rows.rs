//! Grouping, filtering and selection order in the agents view.

use super::{Agents, CLOSED, GroupBy, MORE};
use crate::proto::SessionInfo;
use crate::view::{self, Group};

/// Completed agents shown before the expansion row.
const COMPLETED_SHOWN: usize = 8;

/// A line of the list.
#[derive(Debug, Clone, Copy)]
pub(super) enum Row<'a> {
    Heading(&'a str),
    Agent(&'a SessionInfo),
    More { id: &'static str, count: usize },
}

impl Agents {
    pub(super) fn rows(&self) -> Vec<Row<'_>> {
        let query = self.query.text.to_lowercase();
        let shown: Vec<&SessionInfo> = self
            .sessions
            .iter()
            .filter(|s| query.is_empty() || matches(s, &query))
            .collect();
        let mut rows = Vec::with_capacity(shown.len() + 4);
        if self.group_by == GroupBy::Directory {
            let mut dirs: Vec<&str> = Vec::new();
            for session in &shown {
                if !dirs.contains(&session.cwd.as_str()) {
                    dirs.push(&session.cwd);
                }
            }
            for dir in dirs {
                rows.push(Row::Heading(dir));
                rows.extend(shown.iter().filter(|s| s.cwd == dir).map(|s| Row::Agent(s)));
            }
            return rows;
        }
        for group in Group::ALL {
            let members: Vec<&SessionInfo> = shown
                .iter()
                .filter(|s| view::group(s) == group)
                .copied()
                .collect();
            if members.is_empty() {
                continue;
            }
            if group == Group::Closed && !self.show_closed && query.is_empty() {
                rows.push(Row::More {
                    id: CLOSED,
                    count: members.len(),
                });
                continue;
            }
            rows.push(Row::Heading(group.label()));
            let folded = group == Group::Completed
                && !self.expanded
                && query.is_empty()
                && members.len() > COMPLETED_SHOWN + 1;
            let limit = if folded {
                COMPLETED_SHOWN
            } else {
                members.len()
            };
            rows.extend(members[..limit].iter().map(|s| Row::Agent(s)));
            if folded {
                rows.push(Row::More {
                    id: MORE,
                    count: members.len() - limit,
                });
            }
        }
        rows
    }

    /// The ids of the rows that can be selected, in display order.
    pub(super) fn ids(&self) -> Vec<String> {
        self.rows()
            .iter()
            .filter_map(|row| match row {
                Row::Heading(_) => None,
                Row::Agent(info) => Some(info.id.clone()),
                Row::More { id, .. } => Some((*id).to_owned()),
            })
            .collect()
    }
}

pub(super) fn matches(info: &SessionInfo, query: &str) -> bool {
    info.name.to_lowercase().contains(query)
        || info.id.starts_with(query)
        || info.cwd.to_lowercase().contains(query)
        || [
            info.worktree.as_deref(),
            info.status.git_branch.as_deref(),
            info.status.session_name.as_deref(),
            info.status.last_prompt.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|value| value.to_lowercase().contains(query))
}
