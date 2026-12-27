mod support;

use pi_ext_statusline::editor::StatusLineEditor;
use support::*;

#[test]
fn minimum_width_uses_terminal_columns_before_alignment_or_padding() {
    let layout = builtin(
        json!({"padding":1,"rightPadding":2,"chip":"block","segments":[
            [{"text":"a"},{"text":"b","minWidth":60},{"text":"c"}],
            [{"segment":"branch","minWidth":60}],
            [{"segment":"dir","minWidth":60},"fill","model"]
        ]}),
    );
    let mut state = snapshot();
    state.branch = Some("main".into());
    let narrow = plain(&layout.render(&state, 59));
    assert_eq!(narrow.len(), 2);
    assert_eq!(narrow[0], "  a  c ");
    assert_eq!(narrow[1], format!("{:>57}", " gpt-6.1-sol "));
    let wide = plain(&layout.render(&state, 60));
    assert_eq!(wide.len(), 3);
    assert_eq!(wide[0], "  a  b  c ");
    assert_eq!(wide[1], "  ⎇ main ");
    assert!(wide[2].starts_with("  node-cli "));
}

#[test]
fn width_limits_do_not_leak_into_automatic_rows_or_leave_orphan_controls() {
    let mut state = snapshot();
    state
        .activity
        .insert("subagents".into(), "agents: 2".into());
    state.fast_mode = Some(FastMode {
        active: true,
        available: true,
    });
    let layout = builtin(json!({"segments":[[{"segment":"model","minWidth":80}],
        [{"segment":"subagents","minWidth":80}],["modelName"]]}));
    let narrow = plain(&layout.render(&state, 60));
    assert_eq!(narrow, ["GPT 6.1 Sol • ⚡ FAST"]);
    assert_eq!(
        plain(&layout.render(&state, 80)),
        ["gpt-6.1-sol • ⚡ FAST", "agents: 2", "GPT 6.1 Sol"]
    );
    let explicit = builtin(json!({"segments":["model",{"segment":"fastMode","minWidth":80}]}));
    assert_eq!(
        plain(&explicit.render(&state, 60)),
        ["gpt-6.1-sol", "agents: 2"]
    );
    assert_eq!(
        plain(&explicit.render(&state, 80)),
        ["gpt-6.1-sol • ⚡ FAST", "agents: 2"]
    );
}

#[test]
fn editor_previews_cancels_and_clears_width_without_losing_badge_attributes() {
    let badge = json!({"segment":"dir","icon":"D","foreground":"#adf","extra":true});
    let mut editor = StatusLineEditor::new(
        Some(json!({"segments":[badge]})),
        HOME.into(),
        Box::new(|_| Ok(())),
    );
    editor.select_item("segments");
    for key in ["\r", "\r", "80"] {
        editor.handle_input(key);
    }
    assert!(
        builtin(editor.preview_value())
            .render(&snapshot(), 70)
            .is_empty()
    );
    editor.handle_input("\x1b");
    assert!(
        !builtin(editor.preview_value())
            .render(&snapshot(), 70)
            .is_empty()
    );
    for key in ["\r", "80", "\r", "\x13"] {
        editor.handle_input(key);
    }
    assert_eq!(editor.value["segments"][0][0]["minWidth"], 80);
    for key in ["\r", "\r", "always", "\r", "\x13"] {
        editor.handle_input(key);
    }
    assert_eq!(editor.value["segments"], json!([[badge]]));
}
