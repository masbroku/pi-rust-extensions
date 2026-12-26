use pi_ext_sdk::Key;
use pi_ext_sdk::style::{strip, visible_width};

use super::render::render;
use super::tests::session;
use super::{Agents, Mode};
use crate::proto::{Attention, CONNECTION_CLOSED, Kind, SessionInfo, State, TranscriptItem};
use crate::tui::field::Field;
use crate::tui::paint::AnsiPaint;

fn agents(count: usize) -> Agents {
    let mut agents = Agents::new("/work/app".into());
    let mut sessions = Vec::new();
    for i in 0..count {
        let mut info = session(&format!("id{i}"), State::Working, i as u64);
        info.name = format!("a-rather-long-agent-name-{i}");
        info.status.last_prompt = Some("a long prompt that says what this agent does ".repeat(4));
        sessions.push(info);
    }
    agents.set_sessions(sessions);
    agents
}

fn text(agents: &mut Agents, width: usize, height: usize) -> String {
    let lines = render(agents, &AnsiPaint, width, height);
    lines
        .iter()
        .map(|l| strip(l))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_line_fits_the_width_and_the_screen_fills_the_height() {
    let mut a = agents(30);
    a.input = Field::with(&"words of a long task ".repeat(12));
    for peek in [false, true] {
        a.peek = peek;
        for mode in [Mode::Normal, Mode::Find, Mode::Help] {
            a.mode = mode;
            for (width, height) in [(12, 1), (18, 4), (30, 10), (60, 24), (95, 30), (160, 50)] {
                let lines = render(&mut a, &AnsiPaint, width, height);
                assert!(strip(&lines[0]).contains("ctrl+d"));
                assert_eq!(lines.len(), height, "{width}x{height} {:?}", a.mode);
                for line in &lines {
                    assert!(visible_width(line) <= width, "{width}: {:?}", strip(line));
                }
            }
        }
    }
}

#[test]
fn the_viewport_stays_put_until_selection_reaches_an_edge() {
    let mut a = agents(30);
    let first = text(&mut a, 80, 12);
    assert_eq!(a.top, 0);
    assert!(first.contains("Working  30"));
    for _ in 0..8 {
        a.key(&Key::Down);
        text(&mut a, 80, 12);
    }
    let top = a.top;
    assert!(top > 0);
    a.key(&Key::Up);
    let shown = text(&mut a, 80, 12);
    assert_eq!(a.top, top);
    assert!(
        shown
            .lines()
            .any(|line| line.contains("❯") && line.contains("name-22"))
    );
    let page = a.page;
    a.key(&Key::PageDown);
    assert_eq!(a.current().unwrap().id, format!("id{}", 22 - page));
    a.key(&Key::Home);
    text(&mut a, 80, 12);
    assert_eq!(a.top, 0);
}

#[test]
fn short_screens_keep_the_selection_and_exit_above_wrapped_input() {
    let mut a = agents(30);
    a.key(&Key::End);
    for draft in ["/".to_owned(), "draft ".repeat(64)] {
        a.input = Field::with(&draft);
        for height in 4..=12 {
            let shown = text(&mut a, 38, height);
            assert!(shown.lines().next().unwrap().contains("ctrl+d shell"));
            assert!(shown.lines().any(|l| l.starts_with(" ❯ ✻")), "{shown}");
            assert!(shown.lines().last().unwrap().contains("esc clear"));
        }
    }
}

#[test]
fn help_scrolls_on_short_screens() {
    let mut a = agents(2);
    a.key(&Key::Char('?'));
    let first = text(&mut a, 38, 10);
    assert!(first.contains("Keyboard shortcuts"));
    a.key(&Key::PageDown);
    let second = text(&mut a, 38, 10);
    assert!(!second.contains("Keyboard shortcuts"));
    assert!(second.contains("ctrl+d shell"));
    a.key(&Key::Escape);
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn the_selected_agent_stays_in_sight() {
    let mut a = agents(30);
    a.key(&Key::End);
    let shown = text(&mut a, 100, 14);
    assert!(shown.contains("❯"), "{shown}");
    assert!(shown.contains("a-rather-long-agent-name-0 "), "{shown}");
}

#[test]
fn the_header_counts_and_the_footer_says_where_agents_start() {
    let mut a = agents(2);
    let mut asking = session("ddd", State::Asking, 1);
    asking.attention = Some(Attention::Input);
    asking.status.tool = Some("Which database?".into());
    a.upsert(asking);
    a.target.branch = Some("main".into());
    let shown = text(&mut a, 120, 20);
    assert!(
        shown.starts_with(" pi agents  1 needs input · 2 working"),
        "{shown}"
    );
    assert!(shown.contains("Which database?"), "{shown}");
    let footer = shown.lines().last().unwrap();
    assert!(footer.starts_with(" /work/app ⎇ main"), "{footer}");
    assert!(footer.trim_end().ends_with("esc leave"), "{footer}");
    a.back = Some("api".into());
    let shown = text(&mut a, 44, 12);
    assert!(
        shown.lines().last().unwrap().ends_with("esc back"),
        "{shown}"
    );
}

#[test]
fn peek_shows_the_end_of_the_conversation_and_offers_a_reply() {
    let mut a = agents(1);
    a.peek = true;
    let item = |role: &str, text: &str| TranscriptItem {
        role: role.into(),
        text: text.into(),
        tool: None,
        at: None,
    };
    let loading = text(&mut a, 100, 24);
    let split = |s: &str| {
        s.lines()
            .position(|l| l.contains("── a-rather-long"))
            .unwrap()
    };
    assert!(loading.contains("Loading conversation"));
    a.transcript = Some((
        "id0".into(),
        Ok(vec![item("user", "do it"), item("assistant", "Done.")]),
    ));
    let shown = text(&mut a, 100, 24);
    assert_eq!(split(&loading), split(&shown));
    assert!(shown.contains("› do it\n  Done."), "{shown}");
    assert!(
        shown.contains("message for a-rather-long-agent-name-0"),
        "{shown}"
    );
}

#[test]
fn agents_without_terminals_offer_a_preview_instead_of_attach() {
    let mut a = agents(1);
    a.sessions[0].kind = crate::proto::Kind::Rpc;
    let shown = text(&mut a, 80, 20);
    assert!(shown.contains("enter peek"));
    assert_eq!(a.key(&Key::Enter), super::Action::Peek("id0".into()));
    assert!(!text(&mut a, 80, 20).contains("enter open"));
}

#[test]
fn an_empty_view_says_what_to_do_and_a_slash_lists_the_commands() {
    let mut a = agents(0);
    assert!(text(&mut a, 80, 14).contains("Describe a task below"));
    a.input = Field::with("/");
    let shown = text(&mut a, 80, 14);
    assert!(shown.contains("/worktree [BRANCH|off]"), "{shown}");
}

fn disconnected(id: &str, kind: Kind) -> SessionInfo {
    let mut info = session(id, State::Stopped, crate::util::now_ms());
    info.cwd = "/root".into();
    info.name = format!("root-{id}");
    info.kind = kind;
    info.transient = true;
    info.exit_reason = Some(CONNECTION_CLOSED.into());
    info
}

#[test]
fn editor_connections_show_the_task_and_keep_the_exit_reason_in_peek() {
    let mut a = agents(0);
    let mut rpc = disconnected("18", Kind::Rpc);
    rpc.status.session_name = Some("Release notes".into());
    rpc.status.last_prompt = Some("Write a draft".into());
    rpc.status.last_text = Some("Done".into());
    let mut acp = disconnected("19", Kind::Acp);
    acp.status.session_name = Some("  ".into());
    acp.status.last_prompt = Some("Fix login\nMore details".into());
    a.set_sessions(vec![rpc, acp]);
    for width in [40, 120] {
        let shown = text(&mut a, width, 14);
        assert!(shown.contains("rpc · Release notes"), "{shown}");
        assert!(shown.contains("acp · Fix login"), "{shown}");
        assert!(!shown.contains("More details"));
        assert!(!shown.contains(CONNECTION_CLOSED));
    }
    a.find("RELEASE");
    assert_eq!(a.current().unwrap().id, "18");
    assert!(!text(&mut a, 80, 14).contains("root-19"));
    a.peek = true;
    assert!(text(&mut a, 80, 24).contains(CONNECTION_CLOSED));
}

#[test]
fn empty_connections_fold_behind_tasks_and_remain_searchable() {
    use pi_ext_sdk::Key;

    let mut a = agents(0);
    let mut sessions: Vec<_> = (2..=21)
        .map(|n| {
            let kind = if n % 2 == 0 { Kind::Rpc } else { Kind::Acp };
            let mut info = disconnected(&n.to_string(), kind);
            info.ended_at = Some(info.created_at - (22 - n) * 60000);
            info
        })
        .collect();
    let mut task = session("release", State::Idle, crate::util::now_ms());
    task.name = "have-paseo-start-pi".into();
    task.status.last_text = Some("Neither release is out yet".into());
    sessions.push(task);
    a.set_sessions(sessions);
    a.key(&Key::End);
    for width in [40, 90, 120] {
        let shown = text(&mut a, width, 14);
        assert!(
            shown.lines().take(2).any(|s| s.contains("ctrl+d shell")),
            "{shown}"
        );
        assert!(shown.contains("Completed  1  "), "{shown}");
        assert!(
            shown.starts_with(" pi agents  1 completed · 20 closed"),
            "{shown}"
        );
        assert!(shown.contains("Neither"), "{shown}");
        assert!(shown.contains("❯ … 20 closed connections"), "{shown}");
        assert!(shown.contains("enter show all"), "{shown}");
        assert!(!shown.contains("root-"));
    }
    a.key(&Key::Ctrl('s'));
    assert!(a.current().is_some());
    assert_eq!(a.ids().len(), 21);
    a.key(&Key::Ctrl('s'));
    a.find("root-18");
    assert_eq!(a.current().unwrap().id, "18");
    a.find("");
    assert_eq!(a.selected.as_deref(), Some(super::CLOSED));
    a.key(&Key::End);
    assert_eq!(a.key(&Key::Enter), super::Action::None);
    assert_eq!(a.current().unwrap().name, "root-21");
    assert_eq!(a.ids().len(), 21);
    let expanded = text(&mut a, 90, 14);
    assert!(expanded.contains("acp · disconnected · 21"), "{expanded}");
    assert!(!expanded.contains(CONNECTION_CLOSED));
}

#[test]
fn closed_connections_do_not_displace_older_tasks() {
    let mut a = agents(0);
    let mut sessions: Vec<_> = (2..=16)
        .map(|n| disconnected(&n.to_string(), Kind::Rpc))
        .collect();
    sessions[0].pinned = true;
    sessions[1].name = "custom".into();
    sessions[2].attention = Some(Attention::Error);
    sessions[3].status.last_text = Some("An answer".into());
    sessions[4].kind = Kind::Pty;
    sessions[5].exit_reason = Some("killed".into());
    sessions[6].transient = false;
    sessions.push(session("old", State::Exited, 1));
    a.set_sessions(sessions);
    let shown = text(&mut a, 90, 24);
    for label in [
        "root-2 ",
        "custom",
        "root-4 ",
        "An answer",
        "root-6 ",
        "killed",
        "root-8 ",
        "old-name",
        "8 closed connections",
    ] {
        assert!(shown.contains(label), "{label}: {shown}");
    }
    a.find("root-");
    assert_eq!(a.ids().len(), 14);
}

#[test]
fn completed_and_closed_rows_expand_independently() {
    use pi_ext_sdk::Key;

    let mut a = agents(0);
    let mut sessions: Vec<_> = (0..10)
        .map(|n| session(&n.to_string(), State::Exited, n))
        .collect();
    sessions.push(disconnected("18", Kind::Rpc));
    a.set_sessions(sessions);
    a.key(&Key::End);
    a.key(&Key::Up);
    a.key(&Key::Enter);
    assert_eq!(a.current().unwrap().id, "1");
    let shown = text(&mut a, 80, 24);
    assert!(shown.contains("1 closed connection"), "{shown}");
    a.key(&Key::End);
    a.key(&Key::Enter);
    assert_eq!(a.current().unwrap().id, "18");
    assert_eq!(a.ids().len(), 11);
}
