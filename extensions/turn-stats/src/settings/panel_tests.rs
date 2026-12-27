use pi_ext_sdk::style::{strip, visible_width};

use super::*;
use crate::config::{Placement, from_map};

fn editor(config: Value) -> Editor {
    let config = from_map(config.as_object().unwrap());
    Editor::new(config, Theme::default(), Vec::new())
}

/// Presses `key` and applies what it saves, as the file would.
fn press(editor: &mut Editor, file: &mut Value, key: Key) {
    if let Action::Save(changes) = editor.key(&key) {
        for (key, value) in changes {
            file[key] = value;
        }
        editor.saved(Ok(from_map(file.as_object().unwrap())));
    }
}

fn text(editor: &Editor, width: usize, height: Option<usize>) -> String {
    strip(&editor.render(width, height).join("\n"))
}

#[test]
fn values_change_in_place_and_wrap_around() {
    let mut file = json!({ "every": 7 });
    let mut editor = editor(file.clone());
    let shown = text(&editor, 80, None);
    assert!(
        shown.contains("→ Show            ‹ after every 7 turns ›  5/9"),
        "{shown}"
    );
    press(&mut editor, &mut file, Key::Right);
    assert_eq!(file, json!({ "every": 10, "show": "turns" }));
    for _ in 0..2 {
        press(&mut editor, &mut file, Key::Enter);
    }
    assert_eq!(
        (&file["show"], &file["every"]),
        (&json!("idle"), &json!(25))
    );
    press(&mut editor, &mut file, Key::Right);
    assert!(text(&editor, 80, None).contains("No banner. Stats are still recorded."));
    press(&mut editor, &mut file, Key::Right);
    assert_eq!(
        (&file["show"], &file["every"]),
        (&json!("turns"), &json!(1))
    );

    press(&mut editor, &mut file, Key::Down);
    press(&mut editor, &mut file, Key::Left);
    assert_eq!(editor.config.tui.placement, Placement::Status);
    assert_eq!(editor.selected(), 1, "the row stays selected");
    assert!(text(&editor, 80, None).contains("→ Placement       chat  popup  [status]"));
}

#[test]
fn hidden_fields_keep_their_place() {
    let mut file = json!({ "fields": ["rate", "tps", "out"] });
    let mut editor = editor(file.clone());
    press(&mut editor, &mut file, Key::Tab);
    let order = editor.order.clone();
    let tps = order.iter().position(|f| *f == Field::Tps).unwrap();
    for _ in 0..tps {
        press(&mut editor, &mut file, Key::Down);
    }
    press(&mut editor, &mut file, Key::Char(' '));
    assert_eq!(file["fields"], json!(["rate", "out"]));
    assert_eq!((&editor.order, editor.selected()), (&order, tps));
    press(&mut editor, &mut file, Key::Char(' '));
    assert_eq!(file["fields"], json!(["rate", "tps", "out"]));

    // The selection follows a moved field.
    while editor.selected() > 0 {
        press(&mut editor, &mut file, Key::Char('K'));
    }
    assert_eq!(file["fields"], json!(["tps", "rate", "out"]));
    assert_eq!(editor.key(&Key::Char('K')), Action::Redraw);
}

#[test]
fn the_last_field_stays() {
    let mut editor = editor(json!({ "fields": ["tps"] }));
    editor.key(&Key::Tab);
    assert_eq!(editor.key(&Key::Enter), Action::Redraw);
    assert!(text(&editor, 80, None).contains("A banner needs at least one field"));
}

#[test]
fn project_keys_are_locked() {
    let mut editor = editor(json!({}));
    editor.project = vec!["every".into(), "fields".into()];
    assert_eq!(editor.key(&Key::Right), Action::Redraw);
    let shown = text(&editor, 80, None);
    assert!(shown.contains("every turn  project"), "{shown}");
    assert!(shown.contains("Set by .pi/ext/turn-stats.json"), "{shown}");
    editor.key(&Key::Tab);
    let order = editor.order.clone();
    assert_eq!(editor.key(&Key::Char('J')), Action::Redraw);
    assert_eq!(editor.order, order);
}

#[test]
fn a_failed_save_keeps_the_values() {
    let mut editor = editor(json!({}));
    editor.key(&Key::Tab);
    let order = editor.order.clone();
    assert!(matches!(editor.key(&Key::Char('J')), Action::Save(_)));
    editor.saved(Err("Could not save the settings: read-only".into()));
    assert_eq!(editor.order, order);
    assert!(text(&editor, 80, None).contains("Could not save the settings: read-only"));
}

#[test]
fn the_panel_fits_its_terminal() {
    let mut editor = editor(json!({ "timestamps": true, "icons": "nerd" }));
    for _ in 0..2 {
        for (width, height) in [(40, 21), (80, 21), (120, 40), (30, 12), (24, 1)] {
            let lines = editor.render(width, Some(height));
            assert!(lines.len() <= height, "{width}x{height}: {}", lines.len());
            assert!(lines.iter().all(|line| visible_width(line) <= width));
        }
        // Every row and the keys fit in 80 by 24.
        let shown = text(&editor, 80, Some(21));
        assert!(
            shown.contains("esc close") && !shown.contains("(1/"),
            "{shown}"
        );
        editor.key(&Key::Tab);
    }
}
