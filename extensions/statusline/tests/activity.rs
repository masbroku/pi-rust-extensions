mod support;
use support::*;

fn busy() -> StatusSnapshot {
    let mut state = snapshot();
    for (id, text) in [
        ("daemon", "⧉ 1 needs input"),
        ("background-tasks", "bg: 2 running, 1 failed"),
        ("subagents", "agents: 3 running"),
        ("build", "build: 测试"),
    ] {
        state.activity.insert(id.into(), text.into());
    }
    state
}

#[test]
fn auto_row_only_adds_unplaced_activity_and_disappears_when_idle() {
    let config = builtin(json!({"segments":["model", "daemon"],"icons":"none"}));
    assert_eq!(plain(&config.render(&snapshot(), 100)), ["gpt-6.1-sol"]);
    let state = busy();
    let rows = plain(&config.render(&state, 100));
    assert_eq!(
        rows,
        [
            "gpt-6.1-sol • ⧉ 1 needs input",
            "agents: 3 running • bg: 2 running, 1 failed • build: 测试"
        ]
    );
    assert_eq!(status_payload(&state)["activity"], json!(state.activity));
}

#[test]
fn manual_and_hidden_respect_placement_and_badges() {
    let state = busy();
    let layout = json!([["model"],[{"segment":"backgroundTasks","icon":"B","foreground":"#123456"},"extensions"]]);
    for (display, expected) in [("manual", 2), ("hidden", 1)] {
        let config = builtin(json!({"segments":layout,"activityDisplay":display}));
        let rows = config.render(&state, 100);
        assert_eq!(rows.len(), expected);
        if display == "manual" {
            assert_eq!(strip(&rows[1]), "B bg: 2 running, 1 failed • build: 测试");
        }
    }
}

#[test]
fn narrow_rows_keep_failure_counts_and_daemon_input_requests() {
    let mut state = busy();
    state.activity.remove("build");
    state
        .activity
        .insert("daemon".into(), "⧉ 1 needs input · ← agents".into());
    let layout = builtin(json!({"chip":"block","segments":["dir"]}));
    let rows = plain(&layout.render(&state, 38));
    assert_eq!(rows[1], "agents: 3● bg: 2● 1✗ ⧉ 1 needs input");
}

#[test]
fn narrow_activity_row_shares_space_between_sources() {
    let state = busy();
    for chip in [
        "plain",
        "rounded",
        "brackets",
        "powerline",
        "block",
        "dot",
        "slanted",
        "rail",
        "underline",
    ] {
        let config = builtin(json!({"chip":chip,"padding":2,"segments":["dir"]}));
        for width in 0..=105 {
            let rows = config.render(&state, width);
            assert!(
                rows.iter().all(|row| visible_width(row) <= width),
                "{width}: {rows:?}"
            );
            if width == 44 {
                let row = strip(rows.last().unwrap());
                for label in ["agents: 3", "bg: 2", "⧉ 1", "build:"] {
                    assert!(row.contains(label), "{label} missing: {row}");
                }
            }
        }
    }
}
