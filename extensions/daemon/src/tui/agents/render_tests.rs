use pi_ext_sdk::Key;
use pi_ext_sdk::style::{strip, visible_width};

use super::render::render;
use super::tests::session;
use super::{Agents, Mode};
use crate::proto::{Attention, State, TranscriptItem};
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
