//! The visible part of the agents list.

use pi_ext_sdk::style::{fit, inverse, visible_width};

use super::{Agents, Ink, Paint};
use crate::proto::{Kind, SessionInfo, State};
use crate::tui::agents::{CLOSED, GroupBy, MORE, Row};
use crate::tui::paint::{ink_of, wrap};
use crate::view::Group;
use crate::{util, view};

pub(super) fn list(a: &mut Agents, paint: &dyn Paint, width: usize, room: usize) -> Vec<String> {
    if room == 0 {
        return Vec::new();
    }
    let rows = a.rows();
    if rows.is_empty() {
        let text = if a.sessions.is_empty() {
            "No background agents. Describe a task below and press enter to start one."
        } else {
            "No matches. Press esc to show all agents."
        };
        return wrap(text, width.saturating_sub(4).min(76), room)
            .iter()
            .map(|line| format!("  {}", paint.dim(line)))
            .collect();
    }
    let selected = |row: &Row<'_>| match row {
        Row::Heading(_) => false,
        Row::Agent(info) => a.selected.as_deref() == Some(&info.id),
        Row::More { id, .. } => a.selected.as_deref() == Some(*id),
    };
    let at = rows.iter().position(selected).unwrap_or(0);
    let first = if room > 1 && at > 0 && matches!(rows[at - 1], Row::Heading(_)) {
        at - 1
    } else {
        at
    };
    // Don't recenter on every key. Scroll only when crossing a viewport edge.
    let top = a
        .top
        .min(first)
        .min(rows.len().saturating_sub(room))
        .max((at + 1).saturating_sub(room));
    let now = util::now_ms();
    let mut lines = Vec::with_capacity(room);
    let mut page = 0;
    for (index, row) in rows.iter().enumerate().skip(top).take(room) {
        let active = selected(row);
        let text = match row {
            Row::Heading(label) => {
                let label = match a.group_by {
                    GroupBy::State => label.to_string(),
                    GroupBy::Directory => util::tilde(label),
                };
                let count: usize = rows[index + 1..]
                    .iter()
                    .map_while(|r| match r {
                        Row::Heading(_) | Row::More { id: CLOSED, .. } => None,
                        Row::Agent(_) => Some(1),
                        Row::More { count, .. } => Some(*count),
                    })
                    .sum();
                let head = format!(
                    " {}  {}  ",
                    paint.bold(&label),
                    paint.dim(&count.to_string())
                );
                let rule = paint.rule(width.saturating_sub(visible_width(&head) + 1));
                lines.push(format!("{head}{rule}"));
                continue;
            }
            Row::Agent(info) => agent(info, active, paint, width, now),
            Row::More { id: MORE, count } => paint.fg(Ink::Accent, &format!("… Show {count} more")),
            Row::More { count, .. } => {
                let label = if *count == 1 {
                    "closed connection"
                } else {
                    "closed connections"
                };
                paint.fg(Ink::Accent, &format!("… {count} {label}"))
            }
        };
        page += 1;
        lines.push(if active {
            let mark = paint.accent("❯");
            paint.selected(&format!(" {mark} {text}"), width)
        } else {
            format!("   {text}")
        });
    }
    a.top = top;
    a.page = page.max(1);
    lines
}

fn agent(info: &SessionInfo, selected: bool, paint: &dyn Paint, width: usize, now: u64) -> String {
    let ink = ink_of(info);
    // A steady mark keeps idle panels from redrawing for every spinner frame.
    let glyph = paint.fg(ink, if info.state.is_live() { "✻" } else { "∙" });
    let mut age = match (info.state, info.status.run_started_at) {
        (State::Working, Some(started)) => util::fmt_age(now.saturating_sub(started)),
        _ => view::age(info, now),
    };
    if !info.clients.is_empty() {
        age = format!("⇄ {age}");
    }
    let available = width.saturating_sub(8 + visible_width(&age));
    let name_width = if width < 36 {
        available
    } else if info.kind != Kind::Pty && width < 60 {
        width / 5
    } else {
        (width * 2 / 5).min(28)
    };
    let name = fit(info.label(), name_width);
    let name = if selected {
        paint.accent(&inverse(&name))
    } else if info.state.is_live() || info.attention.is_some() {
        name
    } else {
        paint.dim(&name)
    };
    let mut text = format!("{glyph} {name}");
    if width >= 72 {
        text.push_str("  ");
        text.push_str(&paint.fg(ink, &fit(view::state_label(info), 11)));
    }
    let room = width.saturating_sub(visible_width(&text) + visible_width(&age) + 8);
    if room > 0 {
        let kind = match info.kind {
            Kind::Pty => "",
            Kind::Rpc => "rpc",
            Kind::Acp => "acp",
        };
        let activity = view::activity(info);
        let activity = if activity.is_empty() {
            view::place(info)
        } else {
            activity
        };
        let parts = [view::badges(info), kind.into(), activity];
        let doing = parts
            .iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ");
        let doing = fit(&doing, room);
        text.push_str("  ");
        if selected || view::state_group(info) == Group::NeedsInput {
            text.push_str(&doing);
        } else {
            text.push_str(&paint.dim(&doing));
        }
    }
    format!("{text}  {}", paint.dim(&age))
}
