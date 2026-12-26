//! The selected agent's details and the tail of its conversation.

use pi_ext_sdk::style::{truncate, visible_width};

use super::{Agents, Ink, Paint};
use crate::proto::{SessionInfo, TranscriptItem};
use crate::tui::paint::{ink_of, wrap};
use crate::{util, view};

pub(super) fn peek(
    a: &Agents,
    info: &SessionInfo,
    paint: &dyn Paint,
    width: usize,
    room: usize,
) -> Vec<String> {
    let state = format!(
        "{} · {}",
        view::state_label(info),
        view::age(info, util::now_ms())
    );
    let name = truncate(
        info.label(),
        width.saturating_sub(visible_width(&state) + 6),
    );
    let mut title = format!(
        " {} {} {} ",
        paint.fg(Ink::Border, "──"),
        paint.accent(&name),
        paint.fg(ink_of(info), &state)
    );
    if visible_width(&title) + visible_width(&info.id) + 2 <= width {
        title.push_str(&paint.dim(&info.id));
        title.push(' ');
    }
    let rest = width.saturating_sub(visible_width(&title));
    let mut out = vec![format!("{title}{}", paint.rule(rest))];
    let inner = width.saturating_sub(4);
    if room >= 4 {
        let mut facts = vec![view::place(info)];
        facts.extend(Some(view::usage(info)).filter(|u| !u.is_empty()));
        if !info.clients.is_empty() {
            let hosts = info
                .clients
                .iter()
                .map(|c| c.host.as_deref().unwrap_or(&c.name));
            facts.push(format!("⇄ {}", hosts.collect::<Vec<_>>().join(", ")));
        }
        out.push(format!(
            "  {}",
            paint.dim(&truncate(&facts.join(" · "), inner))
        ));
    }
    if let Some(error) = info
        .status
        .error
        .as_deref()
        .filter(|_| info.attention.is_some())
    {
        out.extend(
            wrap(error, inner, 2)
                .iter()
                .map(|l| format!("  {}", paint.fg(Ink::Bad, l))),
        );
    }
    let mut items = match &a.transcript {
        Some((id, Ok(items))) if id == &info.id => transcript(items, paint, inner),
        Some((id, Err(err))) if id == &info.id => vec![paint.fg(Ink::Bad, err)],
        _ => vec![paint.dim("Loading conversation…")],
    };
    if let Some(tool) = info.status.tool.as_deref().filter(|_| info.state.is_live()) {
        items.push(paint.fg(Ink::Accent, &truncate(&format!("⚙ {tool}"), inner)));
    }
    if let Some(reason) = info
        .exit_reason
        .as_deref()
        .filter(|_| !info.state.is_live())
    {
        items.push(paint.dim(reason));
    }
    if items.is_empty() {
        items.push(paint.dim("No conversation yet."));
    }
    let skip = items.len().saturating_sub(room.saturating_sub(out.len()));
    out.extend(items.into_iter().skip(skip).map(|line| format!("  {line}")));
    // Reserve the same pane while loading, navigating and receiving new messages.
    out.resize(room, String::new());
    out
}

fn transcript(items: &[TranscriptItem], paint: &dyn Paint, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        match item.role.as_str() {
            "user" => {
                for (i, line) in wrap(&item.text, width.saturating_sub(2), 4)
                    .iter()
                    .enumerate()
                {
                    let mark = if i == 0 { "› " } else { "  " };
                    out.push(paint.fg(Ink::Accent, &format!("{mark}{line}")));
                }
            }
            "tool" => {
                let tool = item.tool.as_deref().unwrap_or("tool");
                let text = match item.text.as_str() {
                    "" => format!("  ⚙ {tool}"),
                    text => format!("  ⚙ {tool}: {text}"),
                };
                out.push(paint.dim(&truncate(&text, width)));
            }
            _ => out.extend(wrap(&item.text, width, 12)),
        }
    }
    out
}
