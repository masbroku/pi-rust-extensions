use pi_ext_sdk::style::{strip, visible_width};
use pi_ext_statusline::editor::StatusLineEditor;
use serde_json::json;
use std::path::PathBuf;

fn editor() -> StatusLineEditor {
    StatusLineEditor::new(
        Some(json!({"segments":["model","dir"]})),
        PathBuf::from("/demo"),
        Box::new(|_| Ok(())),
    )
}

fn keys(editor: &mut StatusLineEditor, pattern: &[&str]) {
    for key in pattern {
        editor.handle_input(key);
    }
}

#[test]
fn activity_choices_preview_save_and_search() {
    let mut editor = editor();
    editor.select_item("activityDisplay");
    keys(&mut editor, &["\r", "manual"]);
    assert!(editor.value.get("activityDisplay").is_none());
    assert_eq!(editor.preview_value()["activityDisplay"], "manual");
    keys(&mut editor, &["\r"]);
    assert_eq!(editor.value["activityDisplay"], "manual");
    editor.select_item("segments");
    keys(
        &mut editor,
        &["\r", "\x1b[B", "\x1b[B", "\r", "nothing", "\r"],
    );
    assert!(strip(&editor.render(40, &[]).join("\n")).contains("No match"));
    keys(&mut editor, &["\x15", "activity"]);
    let shown = strip(&editor.render(40, &[]).join("\n"));
    for item in ["subagents", "backgroundTasks", "daemon", "extensions"] {
        assert!(shown.contains(item), "{shown}");
    }
    keys(&mut editor, &["\x1b[B", "\r", "\x13"]);
    assert_eq!(editor.value["segments"][0][2], "backgroundTasks");
}

#[test]
fn menu_moves_follow_the_badge_and_save_failures_keep_the_draft() {
    let mut first = true;
    let original = json!({"segments":["model","dir"]});
    let mut editor = StatusLineEditor::new(
        Some(original.clone()),
        PathBuf::from("/demo"),
        Box::new(move |_| {
            if std::mem::take(&mut first) {
                Err("read only".into())
            } else {
                Ok(())
            }
        }),
    );
    editor.select_item("segments");
    keys(&mut editor, &["\r", "\r", "next row", "\r"]);
    assert!(strip(&editor.render(50, &[]).join("\n")).contains("→ 2.1 model"));
    let draft = editor.preview_value();
    keys(&mut editor, &["\x13"]);
    assert_eq!(editor.error.as_deref(), Some("read only"));
    assert_eq!(editor.preview_value(), draft);
    assert_eq!(editor.value, original);
    keys(&mut editor, &["\x13"]);
    assert!(editor.error.is_none());
    assert_eq!(editor.value, draft);
}

#[test]
fn short_panels_keep_selection_and_hints_in_view() {
    let mut editor = editor();
    for item in ["activityDisplay", "preset", "segments", "badges"] {
        editor.select_item(item);
        keys(&mut editor, &["\r", "\x1b[F"]);
        for width in [24, 40, 100] {
            for height in [10, 12, 14, 20] {
                let lines = editor.render_in(width, height, &[]);
                assert!(lines.len() <= height, "{item} {height}: {lines:?}");
                assert!(lines.iter().all(|line| visible_width(line) <= width));
                assert!(strip(&lines.join("\n")).contains('→'));
            }
        }
        editor.handle_input("\x1b");
    }
}
