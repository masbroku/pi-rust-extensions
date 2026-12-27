mod support;
use pi_ext_statusline::editor::StatusLineEditor;
use support::*;

#[test]
fn modules_report_their_own_values_and_omit_unavailable_data() {
    let mut state = snapshot();
    let show = |state: &StatusSnapshot| {
        plain(
            &builtin(json!({"icons":"none","segments":[
                "modelName","routedModel","contextRatio","cacheRead","cacheWrite","activeTools"
            ]}))
            .render(state, 140),
        )
    };
    assert_eq!(show(&state), ["GPT 6.1 Sol • 14k / 500k • 4.5k read"]);
    state.routed = Some(("edge".into(), Some("low".into())));
    state.totals.cache_write = 840;
    state.active_tools = vec!["read".into(), "write".into()];
    assert_eq!(
        show(&state),
        ["GPT 6.1 Sol • → edge low • 14k / 500k • 4.5k read • 840 written • read +1"]
    );
    assert!(show(&StatusSnapshot::default()).is_empty());
}

#[test]
fn host_labels_cannot_add_terminal_controls_even_in_compact_mode() {
    let mut state = snapshot();
    state.model.as_mut().unwrap().name = "\x1b[2Jlong\nmodel".into();
    state.routed = Some(("edge\u{202e}name".into(), Some("high".into())));
    let config = builtin(json!({"icons":"none","segments":["modelName","routedModel"]}));
    for width in [2, 80] {
        let rows = config.render(&state, width);
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].contains("\x1b[2J"));
        assert!(!rows[0].contains(['\n', '\u{202e}']));
        assert!(visible_width(&rows[0]) <= width);
    }
}

#[test]
fn vivid_restores_role_colors_without_changing_explicit_badges() {
    let theme = Palette::named("catppuccin").unwrap();
    let draw = |style: &str| {
        first_line(
            json!({
                "chip":"block","theme":"catppuccin","colorStyle":style,
                "segments":["model","cost",{"segment":"branch","background":"#123","foreground":"#fed"}]
            }),
            80,
        )
    };
    let tonal = draw("tonal");
    let vivid = draw("vivid");
    let color = pi_ext_statusline::colors::background;
    assert!(vivid.contains(&color(theme.rgb(Role::Cost))));
    assert!(!tonal.contains(&color(theme.rgb(Role::Cost))));
    for row in [tonal, vivid] {
        assert!(row.contains(&color(theme.rgb(Role::Model))));
        assert!(row.contains("\x1b[48;2;17;34;51m\x1b[38;2;255;238;221m"));
    }
}

#[test]
fn powerline_keeps_the_directory_on_a_narrow_terminal() {
    let mut state = snapshot();
    state.cwd = "/demo/sample".into();
    state.model.as_mut().unwrap().id = "demo-pro".into();
    let row = &builtin(json!({"preset":"powerline"})).render(&state, 38)[0];
    let text = strip(row);
    for label in ["sample", "demo-pro", "high", "3%"] {
        assert!(text.contains(label), "{text}");
    }
    assert_eq!(visible_width(row), 38);
    let nerd = first_line(json!({"preset":"powerline","icons":"nerd"}), 120);
    assert!(nerd.contains('\u{f07b}'));
    assert!(!nerd.contains('\u{f155}'));
    assert!(nerd.contains("$0.013"));
}

#[test]
fn meter_styles_keep_half_cells_and_context_part_colors() {
    let mut state = snapshot();
    state.context.as_mut().unwrap().percent = Some(45.0);
    state.context_parts = vec![2, 1, 2];
    for (style, meter) in [
        ("line", "━━━━╾─────"),
        ("braille", "⣿⣿⣿⣿⡇⠀⠀⠀⠀⠀"),
        ("blocks", "████▌░░░░░"),
        ("dots", "••••◦·····"),
        ("ascii", "####+-----"),
    ] {
        let layout = builtin(json!({"segments":["contextBar"],"contextBarStyle":style}));
        let row = &layout.render(&state, 80)[0];
        assert_eq!(strip(row), format!("{meter} 45%"));
        assert_eq!(visible_width(row), 14);
        assert!(row.matches("\x1b[38;").count() >= 5, "{row:?}");
    }
}

#[test]
fn line_meter_dims_only_unused_cells() {
    let layout = builtin(
        json!({"preset":"pills","segments":[{"segment":"contextBar","background":"#000","foreground":"#fff"}]}),
    );
    let mut state = snapshot();
    for (percent, track) in [(0.0, 10), (45.0, 5), (100.0, 0)] {
        state.context.as_mut().unwrap().percent = Some(percent);
        for parts in [vec![], vec![1, 2, 3]] {
            state.context_parts = parts;
            let row = &layout.render(&state, 80)[0];
            if track == 0 {
                assert!(!row.contains("\x1b[38;2;102;102;102m"), "{row:?}");
            } else {
                assert!(
                    row.contains(&format!(
                        "\x1b[38;2;102;102;102m{}\x1b[38;2;255;255;255m {percent:.0}%",
                        "─".repeat(track)
                    )),
                    "{row:?}"
                );
            }
        }
    }
}

#[test]
fn shapes_and_padding_apply_to_the_footer_and_activity_row() {
    let mut state = snapshot();
    state
        .activity
        .insert("build".into(), "build: running".into());
    for chip in ["rail", "underline"] {
        let layout = builtin(
            json!({"chip":chip,"padding":2,"rightPadding":3,"segments":["dir","fill","modelName"]}),
        );
        let rows = layout.render(&state, 55);
        assert_eq!(visible_width(&rows[0]), 52);
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert!(row.starts_with("  "));
            if chip == "rail" {
                assert!(strip(&row).starts_with("  ▎ "));
            } else {
                assert!(row.contains("\x1b[4m") && row.contains("\x1b[24m"));
            }
        }
        for width in 0usize..=80 {
            for row in layout.render(&state, width) {
                assert!(
                    visible_width(&row) <= width.saturating_sub(3),
                    "{chip}: {width}: {row}"
                );
            }
        }
    }
}

#[test]
fn preset_and_shape_samples_fit_without_altering_the_choices() {
    let mut editor = StatusLineEditor::new(None, HOME.into(), Box::new(|_| Ok(())));
    for (id, filter, text) in [
        ("chip", "powerline", " app \u{e0b0} pro \u{e0b0}"),
        ("preset", "ledger", " Pro  high "),
    ] {
        editor.select_item(id);
        editor.handle_input("\r");
        editor.handle_input(filter);
        let wide = strip(&editor.render(60, &[]).join("\n"));
        assert!(wide.contains(text), "{wide}");
        let small = editor.render_in(16, 10, &[]);
        assert!(small.iter().all(|line| visible_width(line) <= 16));
        assert!(!strip(&small.join("\n")).contains('\u{e0b0}'));
        assert_eq!(editor.preview_value()[id], filter);
        editor.handle_input("\x1b");
        assert!(editor.value.get(id).is_none());
    }
}

#[test]
fn project_resets_do_not_restore_inherited_overrides() {
    let defaults = json!({"theme":"ember","chip":"dot","style":"rail","icons":"emoji","separator":" | ","padding":1});
    let mut editor = StatusLineEditor::new(
        Some(json!({"preset":"ledger"})),
        HOME.into(),
        Box::new(|_| Ok(())),
    )
    .with_badge_defaults(defaults);
    for key in ["chip", "theme", "icons", "separator"] {
        editor.select_item(key);
        for input in ["\r", "preset"] {
            editor.handle_input(input);
        }
        assert!(editor.preview_value()[key].is_null());
        editor.handle_input("\r");
        assert_eq!(editor.value.get(key), Some(&serde_json::Value::Null));
    }
    assert!(editor.value["style"].is_null());
    assert!(editor.value.get("padding").is_none());
    let actual = builtin(editor.preview_value());
    assert_eq!(actual, builtin(json!({"preset":"ledger","padding":1})));
}

#[test]
fn new_appearance_choices_preview_cancel_and_save() {
    let mut editor = StatusLineEditor::new(
        Some(json!({"preset":"monitor"})),
        PathBuf::from(HOME),
        Box::new(|_| Ok(())),
    );
    for (key, choice, value) in [
        ("layout", "right", json!("right")),
        ("theme", "citrus", json!("citrus")),
        ("colorStyle", "vivid", json!("vivid")),
        ("chip", "underline", json!("underline")),
        ("contextBarStyle", "blocks", json!("blocks")),
        ("rightPadding", "2", json!(2)),
    ] {
        editor.select_item(key);
        editor.handle_input("\r");
        editor.handle_input(choice);
        assert_eq!(editor.preview_value()[key], value);
        editor.handle_input("\x1b");
        assert!(editor.preview_value().get(key).is_none());
        for input in ["\r", choice, "\r"] {
            editor.handle_input(input);
        }
        assert_eq!(editor.value[key], value);
    }
    editor.apply_change("preset", "ledger");
    assert_eq!(
        editor.value,
        json!({"type":"builtin","preset":"ledger","rightPadding":2})
    );
}
