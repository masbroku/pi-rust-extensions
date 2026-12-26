//! Layout shared by the full-screen panel and `pi agents`.

mod list;
mod peek;

use pi_ext_sdk::style::{fit, truncate, visible_width};

use super::{Agents, CLOSED, GroupBy, MORE, Mode, Worktree, input};
use crate::proto::Kind;
use crate::tui::paint::{Ink, Paint, hints, spread, wrap};
use crate::view::Group;
use crate::{util, view};

pub fn render(a: &mut Agents, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let mut out = header(a, paint, width, height);
    let body = height.saturating_sub(out.len() + 1);
    if a.mode == Mode::Help {
        let keys = help(paint, &a.leave_key, width);
        a.page = body.max(1);
        a.help_top = a.help_top.min(keys.len().saturating_sub(body));
        out.extend(keys.into_iter().skip(a.help_top).take(body));
    } else {
        let input = input_box(a, paint, width, body.saturating_sub(1));
        let mut menu = menu(a, paint, width);
        menu.truncate(body.saturating_sub(input.len() + 1));
        let room = body - input.len() - menu.len();
        let peek = match a.current() {
            Some(info) if a.peek && room >= 3 => {
                let lines = (room * 3 / 5).clamp(2, 24).min(room - 1);
                peek::peek(a, info, paint, width, lines)
            }
            _ => Vec::new(),
        };
        let list_room = room - peek.len();
        let mut list = list::list(a, paint, width, list_room);
        list.resize(list_room, String::new());
        out.extend(list);
        out.extend(peek);
        out.extend(menu);
        out.extend(input);
    }
    if height > 1 {
        out.resize(height - 1, String::new());
        out.push(footer(a, paint, width));
    }
    out.into_iter().map(|line| truncate(&line, width)).collect()
}

fn header(a: &Agents, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
    let exit = format!("{} {}", paint.accent("ctrl+d"), paint.dim("shell"));
    if width < 25 {
        return vec![exit];
    }
    // Budget by screen size, not by counts that change during a run.
    let two_rows = (36..56).contains(&width) && height >= 13;
    let mut left = format!(" {}", paint.accent("pi agents"));
    let available = if two_rows {
        width - 1
    } else {
        width - visible_width(&exit) - 3
    };
    let counts = view::counts(a.sessions.iter());
    for (i, (group, count)) in counts.iter().enumerate() {
        let text = format!("{count} {}", group.label().to_lowercase());
        let ink = match group {
            Group::NeedsInput => Ink::Warn,
            Group::Working => Ink::Accent,
            _ => Ink::Muted,
        };
        let gap = if i == 0 { "  " } else { " · " };
        if visible_width(&left) + visible_width(gap) + visible_width(&text) > available {
            break;
        }
        left.push_str(&paint.dim(gap));
        left.push_str(&paint.fg(ink, &text));
    }
    if two_rows {
        let grouping = match a.group_by {
            GroupBy::State => " by state",
            GroupBy::Directory => " by directory",
        };
        return vec![
            left,
            spread(&paint.dim(grouping), &format!("{exit} "), width),
        ];
    }
    let context = match (&a.back, &a.query.text) {
        (_, query) if !query.is_empty() && a.mode != Mode::Find => {
            paint.accent(&format!("find: {query}"))
        }
        (Some(name), _) if a.mode == Mode::Normal && !a.peek && a.input.is_empty() => {
            paint.dim(&format!("esc returns to {name}"))
        }
        _ => String::new(),
    };
    let left = spread(&left, &context, available);
    vec![spread(&left, &format!("{exit} "), width)]
}

fn menu(a: &Agents, paint: &dyn Paint, width: usize) -> Vec<String> {
    if a.mode != Mode::Normal || a.peek {
        return Vec::new();
    }
    input::matching(&a.input.text)
        .iter()
        .map(|command| {
            let usage = format!("{} {}", command.name, command.usage);
            let line = format!(
                "   {}{}",
                paint.fg(Ink::Accent, &fit(&usage, 24)),
                paint.dim(command.help)
            );
            truncate(&line, width)
        })
        .collect()
}

fn input_box(a: &Agents, paint: &dyn Paint, width: usize, room: usize) -> Vec<String> {
    if room == 0 {
        return Vec::new();
    }
    let (field, label, placeholder) = match &a.mode {
        Mode::Find => (
            &a.query,
            "find",
            "name, directory, branch, or prompt".to_owned(),
        ),
        Mode::Rename { .. } => (&a.input, "name", String::new()),
        _ if a.peek => {
            let name = a.current().map_or("", |info| info.label());
            (&a.input, "reply", format!("message for {name}"))
        }
        _ => (&a.input, "new", "describe a task".to_owned()),
    };
    let mark = if width < 20 {
        paint.accent("❯")
    } else {
        paint.accent(&format!("{label} ❯"))
    };
    let indent = visible_width(&mark) + 2;
    let borders = if room >= 7 { 2 } else { usize::from(room >= 3) };
    let limit = (room - borders).min(6).min((room / 2).max(1));
    let mut out = Vec::new();
    if borders > 0 {
        out.push(paint.rule(width));
    }
    if field.is_empty() {
        out.push(format!(
            " {mark} \x1b[7m \x1b[27m{}",
            paint.dim(&placeholder)
        ));
    } else {
        let (lines, cursor) = field.lines(width.saturating_sub(indent + 1), true);
        let start = (cursor + 1).saturating_sub(limit);
        for (i, line) in lines.iter().enumerate().skip(start).take(limit) {
            out.push(if i == start {
                format!(" {mark} {line}")
            } else {
                format!("{}{line}", " ".repeat(indent))
            });
        }
    }
    if borders == 2 {
        out.push(paint.rule(width));
    }
    out
}

fn footer(a: &Agents, paint: &dyn Paint, width: usize) -> String {
    let typed = !a.input.is_empty();
    let quit = if a.back.is_some() { "back" } else { "leave" };
    let selected = a.current();
    let terminal = selected.is_some_and(|info| info.kind == Kind::Pty);
    let open = if terminal {
        ("enter", "open")
    } else {
        ("enter", "peek")
    };
    let stop = if selected.is_some_and(|info| info.state.is_live()) {
        "stop"
    } else {
        "remove"
    };
    let pairs: Vec<(&str, &str)> = match &a.mode {
        Mode::Help => vec![("↑↓", "scroll"), ("esc", "back")],
        Mode::Find if selected.is_none() => vec![("esc", "show all")],
        Mode::Find => vec![open, ("↑↓", "move"), ("esc", "show all")],
        Mode::Rename { .. } => vec![("enter", "rename"), ("esc", "cancel")],
        Mode::Normal if a.peek && typed => vec![("enter", "send"), ("esc", "clear")],
        Mode::Normal if a.peek && !terminal => {
            vec![("type", "reply"), ("ctrl+x", stop), ("esc", "close")]
        }
        Mode::Normal if a.peek => vec![("type", "reply"), open, ("ctrl+x", stop), ("esc", "close")],
        Mode::Normal if typed => vec![
            ("enter", "start"),
            ("ctrl+o", "start and open"),
            ("esc", "clear"),
        ],
        Mode::Normal if matches!(a.selected.as_deref(), Some(MORE | CLOSED)) => {
            vec![("enter", "show all"), ("↑↓", "move"), ("esc", quit)]
        }
        Mode::Normal if selected.is_some() => {
            let mut actions = vec![open, ("?", "keys"), ("↑↓", "move")];
            if terminal {
                actions.push(("space", "peek"));
            }
            actions.extend([("ctrl+f", "find"), ("ctrl+x", stop), ("esc", quit)]);
            actions
        }
        Mode::Normal => vec![("?", "keys"), ("esc", quit)],
    };
    if let Some(note) = &a.note {
        return format!(" {}", note.line(paint, a.frame));
    }
    let hints = hints(&pairs, paint, width.saturating_sub(2));
    let target = format!(" {}", target(a, paint));
    if visible_width(&target) + visible_width(&hints) + 3 > width {
        return format!(" {hints}");
    }
    spread(&target, &format!("{hints} "), width)
}

fn target(a: &Agents, paint: &dyn Paint) -> String {
    let target = &a.target;
    let mut parts = vec![match &target.branch {
        Some(branch) => format!("{} ⎇ {branch}", util::tilde(&target.cwd)),
        None => util::tilde(&target.cwd),
    }];
    match &target.worktree {
        Worktree::Off => {}
        Worktree::Auto => parts.push("own worktree".into()),
        Worktree::Branch(branch) => parts.push(format!("worktree {branch}")),
    }
    parts.extend(target.model.clone());
    if !target.args.is_empty() {
        parts.push(target.args.join(" "));
    }
    paint.dim(&parts.join(" · "))
}

fn help(paint: &dyn Paint, leave_key: &str, width: usize) -> Vec<String> {
    const KEYS: &[(&str, &str)] = &[
        ("esc", "Back one step"),
        ("ctrl+d", "Return to the shell"),
        ("↑↓, pgup/pgdn", "Move through agents"),
        ("enter, →", "Open; with text, start"),
        ("space", "Peek and reply"),
        ("ctrl+f", "Find"),
        ("ctrl+s", "Group by directory or state"),
        ("ctrl+t", "Pin or unpin"),
        ("ctrl+r", "Rename"),
        ("ctrl+x", "Stop; again, remove"),
        ("ctrl+o", "Start and open"),
        ("ctrl+j, \\ enter", "New line"),
        ("@DIR task", "Start in a directory"),
        ("/cwd /model", "Set for new agents"),
        ("/worktree /args", "Set for new agents"),
        ("/stop /abort", "Stop agent or current run"),
    ];
    let mut out = vec![format!(" {}", paint.bold("Keyboard shortcuts"))];
    let label_width = width.saturating_sub(19);
    for (key, text) in KEYS {
        for (i, line) in wrap(text, label_width, 4).iter().enumerate() {
            let key = if i == 0 { key } else { "" };
            out.push(format!("  {}{line}", paint.fg(Ink::Accent, &fit(key, 17))));
        }
    }
    let text =
        format!("In an agent, ← opens this view. {leave_key} detaches without stopping the agent.");
    out.extend(
        wrap(&text, width.saturating_sub(4), 5)
            .iter()
            .map(|l| format!("  {}", paint.dim(l))),
    );
    out
}
