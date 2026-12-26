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
fn identical_powerline_fills_have_a_visible_break_on_both_sides() {
    let layout = builtin(json!({"chip":"powerline","segments":[
        {"text":"A"},{"text":"B"},"fill",{"text":"C"},{"text":"D"}
    ]}));
    let line = &layout.render(&snapshot(), 36)[0];
    assert_eq!(visible_width(line), 36);
    assert_eq!(line.matches("\x1b[0m \x1b[48;").count(), 2);
    assert!(strip(line).starts_with(" A   B \u{e0b0}"));
    assert!(strip(line).ends_with("\u{e0b2} C   D "));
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
