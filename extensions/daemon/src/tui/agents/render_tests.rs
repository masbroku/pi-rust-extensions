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

fn text(agents: &Agents, width: usize, height: usize) -> String {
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
            for (width, height) in [(30, 10), (60, 24), (95, 30), (160, 50)] {
                let lines = render(&a, &AnsiPaint, width, height);
                assert_eq!(lines.len(), height, "{width}x{height} {:?}", a.mode);
                for line in &lines {
                    assert!(visible_width(line) <= width, "{width}: {:?}", strip(line));
                }
            }
        }
    }
}

#[test]
fn the_selected_agent_stays_in_sight() {
    let mut a = agents(30);
    a.key(&pi_ext_sdk::Key::End);
    let shown = text(&a, 100, 14);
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
    let shown = text(&a, 120, 20);
    assert!(
        shown.starts_with(" pi agents  1 needs input · 2 working"),
        "{shown}"
    );
    assert!(shown.contains("Which database?"), "{shown}");
    let footer = shown.lines().last().unwrap();
    assert!(footer.starts_with(" /work/app ⎇ main"), "{footer}");
    assert!(footer.trim_end().ends_with("esc leave"), "{footer}");
    a.back = Some("api".into());
    let shown = text(&a, 44, 12);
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
    a.transcript = Some((
        "id0".into(),
        vec![item("user", "do it"), item("assistant", "Done.")],
    ));
    let shown = text(&a, 100, 24);
    assert!(shown.contains("› do it\n  Done."), "{shown}");
    assert!(
        shown.contains("reply to a-rather-long-agent-name-0"),
        "{shown}"
    );
}

#[test]
fn an_empty_view_says_what_to_do_and_a_slash_lists_the_commands() {
    let mut a = agents(0);
    assert!(text(&a, 80, 14).contains("Describe a task below"));
    a.input = Field::with("/");
    let shown = text(&a, 80, 14);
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
        let shown = text(&a, width, 14);
        assert!(shown.contains("rpc · Release notes"), "{shown}");
        assert!(shown.contains("acp · Fix login"), "{shown}");
        assert!(!shown.contains("More details"));
        assert!(!shown.contains(CONNECTION_CLOSED));
    }
    a.find("RELEASE");
    assert_eq!(a.current().unwrap().id, "18");
    assert!(!text(&a, 80, 14).contains("root-19"));
    a.peek = true;
    assert!(text(&a, 80, 24).contains(CONNECTION_CLOSED));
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
        let shown = text(&a, width, 14);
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
    a.key(&Key::End);
    assert_eq!(a.key(&Key::Enter), super::Action::None);
    assert_eq!(a.current().unwrap().name, "root-21");
    assert_eq!(a.ids().len(), 21);
    let expanded = text(&a, 90, 14);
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
    let shown = text(&a, 90, 24);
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
    let shown = text(&a, 80, 24);
    assert!(shown.contains("1 closed connection"), "{shown}");
    a.key(&Key::End);
    a.key(&Key::Enter);
    assert_eq!(a.current().unwrap().id, "18");
    assert_eq!(a.ids().len(), 11);
}
