mod support;
use support::*;

#[test]
fn crowding_keeps_whole_badges_and_the_context_number() {
    let mut state = snapshot();
    state.branch = Some("feature/search-results-and-suggestions".into());
    for chip in [
        "block",
        "brackets",
        "dot",
        "powerline",
        "slanted",
        "rounded",
    ] {
        let layout = builtin(json!({"preset":"pills","chip":chip,"icons":"none"}));
        let row = &plain(&layout.render(&state, 52))[0];
        assert!(
            row.contains("gpt-6.1-sol") && row.contains("high") && row.contains("3%"),
            "{chip}: {row}"
        );
        for width in 1..=120 {
            for row in layout.render(&state, width) {
                assert!(visible_width(&row) <= width, "{chip}: {row}");
                let text = strip(&row);
                for (start, end) in [('[', ']'), ('\u{e0b6}', '\u{e0b4}')] {
                    assert_eq!(
                        text.matches(start).count(),
                        text.matches(end).count(),
                        "{width} {text}"
                    );
                }
            }
        }
    }
}

#[test]
fn compact_keeps_labels_that_fit_after_dropping_duplicate_headroom() {
    let mut state = snapshot();
    state.branch = Some("main".into());
    let line = &plain(&builtin(json!({"preset":"compact"})).render(&state, 52))[0];
    assert_eq!(line, "node-cli · ⎇ main · gpt-6.1-sol · high · 97% left");
}

#[test]
fn identical_powerline_fills_use_thin_dividers_on_both_sides() {
    let layout = builtin(json!({"chip":"powerline","segments":[
        {"text":"A"},{"text":"B"},"fill",{"text":"C"},{"text":"D"}
    ]}));
    let line = &layout.render(&snapshot(), 36)[0];
    assert_eq!(visible_width(line), 36);
    assert!(!line.contains("\x1b[0m \x1b[48;"));
    assert!(strip(line).starts_with(" A \u{e0b1} B \u{e0b0}"));
    assert!(strip(line).ends_with("\u{e0b2} C \u{e0b3} D "));
}

#[test]
fn filled_presets_are_contiguous_unless_separated_explicitly() {
    for name in preset_names() {
        let layout = builtin(json!({"preset":name}));
        if matches!(
            layout.chip,
            Chip::Block | Chip::Rounded | Chip::Powerline | Chip::Slanted
        ) {
            assert!(layout.separator.is_empty(), "{name}");
        }
    }
    let badges = json!([{"text":"A","background":"#087"},{"text":"B","background":"#348"}]);
    for (chip, joined) in [
        ("block", " A  B "),
        ("rounded", "\u{e0b6}A  B\u{e0b4}"),
        ("powerline", " A \u{e0b0} B \u{e0b0}"),
        ("slanted", " A \u{e0bc} B \u{e0bc}"),
    ] {
        let mut config = json!({"chip":chip,"segments":badges});
        let width = visible_width(joined);
        let line = first_line(config.clone(), width);
        assert_eq!(strip(&line), joined, "{chip}");
        assert!(!line.contains("\x1b[0m "), "{line:?}");
        config["separator"] = json!(" | ");
        let separated = first_line(config, width + 3);
        assert_eq!(visible_width(&separated), width + 3);
        assert!(strip(&separated).contains(" | "), "{separated:?}");
    }
}

#[test]
fn centered_and_right_rows_respect_both_margins_and_activity() {
    let mut state = snapshot();
    state.activity.insert("build".into(), "OK".into());
    for (mode, expected) in [
        ("center", ["       界 A", "        OK"]),
        ("right", ["            界 A", "              OK"]),
    ] {
        let layout = builtin(
            json!({"padding":2,"rightPadding":4,"layout":mode,"separator":" ",
            "segments":[{"text":"界"},"fill",{"text":"A"}]}),
        );
        assert_eq!(plain(&layout.render(&state, 20)), expected);
        for width in 7..60 {
            for row in layout.render(&state, width) {
                assert!(visible_width(&row) <= width - 4, "{mode} {width} {row:?}");
            }
        }
    }
    let layout =
        builtin(json!({"layout":"right","chip":"powerline","segments":["dir","fill","model"]}));
    let rows = plain(&layout.render(&state, 80));
    assert!(
        rows.iter()
            .all(|row| row.trim_start().starts_with('\u{e0b2}') && visible_width(row) == 80)
    );
}

#[test]
fn long_model_labels_keep_their_shape_and_reasoning() {
    let mut state = snapshot();
    state.model.as_mut().unwrap().id = "very-long-model-name-with-build-number".into();
    let layout = builtin(json!({"segments":["fill","modelWithReasoning"],"chip":"brackets"}));
    let row = &plain(&layout.render(&state, 20))[0];
    assert_eq!(row, "[very-long-mo… high]");
}

#[test]
fn appearance_changes_only_implicit_palette_text() {
    let draw = |light: bool| {
        pi_ext_statusline::colors::set_theme(&pi_ext_sdk::Theme {
            appearance: if light { "light" } else { "dark" }.into(),
            ..Default::default()
        });
        let line = |chip: &str, segment: serde_json::Value| {
            first_line(
                json!({"theme":"cursor","chip":chip,"segments":[segment]}),
                80,
            )
        };
        [
            line("plain", json!("model")),
            line("block", json!("model")),
            line("plain", json!({"segment":"model","color":"#ffffff"})),
        ]
    };
    let [dark, block, explicit] = draw(false);
    let [light, light_block, light_explicit] = draw(true);
    assert_ne!(dark, light);
    assert_eq!(block, light_block);
    assert_eq!(explicit, light_explicit);
}
