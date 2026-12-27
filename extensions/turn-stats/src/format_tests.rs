use super::*;
use crate::config::{Clock, FIELDS, ICONS, View};
use crate::meter::Speed;
use crate::stats::{Cost, Tokens};

fn stats() -> Stats {
    let tokens = Tokens {
        input: 567,
        output: 1_234,
        ..Tokens::default()
    };
    Stats {
        provider: "anthropic".into(),
        model: "claude-opus-4-6".into(),
        tokens,
        speed: Some(Speed {
            tokens: 42.5,
            ms: 1_000.0,
        }),
        ttft_ms: Some(1_234.0),
        total_ms: 29_700.0,
        stall_ms: 4_300.0,
        stalls: 1,
        turns: 1,
        cost: Some(Cost::total_only(
            3.6 * 1_801.0 / 1e6,
            Source::List,
            tokens.total(),
        )),
        ..Stats::default()
    }
}

fn view(style: Style) -> View {
    View {
        style,
        ..View::default()
    }
}

fn plain(stats: &Stats, view: &View) -> String {
    banner(stats, view, Extras::default(), None)
}

#[test]
fn numbers_scale() {
    for (n, text) in [
        (0, "0"),
        (567, "567"),
        (999, "999"),
        (1_000, "1K"),
        (1_234, "1.2K"),
        (15_349, "15.3K"),
        (999_949, "999.9K"),
        (999_950, "1M"),
        (1_500_000, "1.5M"),
        (1_234_567_890, "1.2B"),
        (2_000_000_000_000, "2000B"),
    ] {
        assert_eq!(count(n), text);
    }
}

#[test]
fn durations_scale() {
    for (ms, text) in [
        (0.0, "0.0s"),
        (1_234.0, "1.2s"),
        (59_940.0, "59.9s"),
        (59_960.0, "1m 0s"),
        (90_400.0, "1m 30s"),
        (3_600_000.0, "1h 0m"),
        (8_100_000.0, "2h 15m"),
        (273_600_000.0, "3d 4h"),
    ] {
        assert_eq!(duration(ms), text);
    }
}

#[test]
fn each_style_shows_the_same_numbers() {
    let stats = stats();
    for (style, text) in [
        (
            Style::Line,
            "TPS 42.5 tok/s · TTFT 1.2s · 29.7s · in 567 · out 1.2K · stall 4.3s×1 · $3.60/M",
        ),
        (
            Style::Compact,
            "42.5 t/s  ⇥1.2s  29.7s  ↑567  ↓1.2K  ‖4.3s×1  $3.60/M",
        ),
        (
            Style::Words,
            "42.5 tokens/s, first token after 1.2s, total 29.7s, 567 in, 1.2K out, stalled 4.3s (1×), $3.60 per million tokens",
        ),
        (
            Style::Ascii,
            "TPS 42.5 tok/s | TTFT 1.2s | 29.7s | in 567 | out 1.2K | stall 4.3s x1 | $3.60/M",
        ),
        (
            Style::Color,
            "TPS 42.5 tok/s · TTFT 1.2s · 29.7s · in 567 · out 1.2K · stall 4.3s×1 · $3.60/M",
        ),
    ] {
        assert_eq!(plain(&stats, &view(style)), text);
    }
}

#[test]
fn icons_replace_the_labels() {
    let mut stats = stats();
    stats.tokens.cache_read = 12_300;
    let text = |style: Style, icons: Icons| {
        let view = View {
            icons,
            ..view(style)
        };
        plain(&stats, &view)
    };
    let unicode =
        "↯ 42.5 tok/s · ⇥ 1.2s · ◷ 29.7s · ↑ 567 · ↓ 1.2K · ≡ r 12.3K · ‖ 4.3s×1 · $3.60/M";
    assert_eq!(text(Style::Line, Icons::Unicode), unicode);
    assert_eq!(text(Style::Color, Icons::Unicode), unicode);
    assert_eq!(
        text(Style::Line, Icons::Nerd),
        "\u{f04c5} 42.5 tok/s · \u{f051f} 1.2s · \u{f017} 29.7s · \u{f062} 567 · \u{f063} 1.2K · \u{f1c0} r 12.3K · \u{f04c} 4.3s×1 · $3.60/M"
    );
    assert_eq!(
        text(Style::Compact, Icons::Emoji),
        "⚡ 42.5 t/s  🎬 1.2s  🕐 29.7s  📥 567  📤 1.2K  💾 R12.3K  💤 4.3s×1  💰 $3.60/M"
    );
    assert_eq!(
        text(Style::Words, Icons::Unicode),
        "↯ 42.5 tokens/s, ⇥ first token after 1.2s, ◷ total 29.7s, ↑ 567 in, ↓ 1.2K out, ≡ cache 12.3K read, ‖ stalled 4.3s (1×), $3.60 per million tokens"
    );

    let view = View {
        icons: Icons::Unicode,
        ..view(Style::Line)
    };
    let time = clock::time(0, Clock::H24);
    assert_eq!(done_notice(&view, 0), format!("✓ done {time}"));
}

/// Terminals disagree about emoji that are text by default, and the SDK does not know every wide
/// one, so other extensions would misplace the text after it.
#[test]
fn icons_have_a_known_width_and_differ_within_a_set() {
    for (icons, name, _) in ICONS {
        let width = if name.starts_with("emoji") { 2 } else { 1 };
        let shown: Vec<&str> = set(icons).into_iter().filter(|i| !i.is_empty()).collect();
        for (at, icon) in shown.iter().enumerate() {
            assert_eq!(icon.chars().count(), 1, "{name} {icon}");
            assert_eq!(
                pi_ext_sdk::style::visible_width(icon),
                width,
                "{name} {icon}"
            );
            assert!(!shown[..at].contains(icon), "{name} {icon}");
        }
        assert_eq!(shown.is_empty(), icons == Icons::None, "{name}");
    }
}

#[test]
fn ascii_stays_ascii() {
    let mut stats = stats();
    stats.speed = None;
    stats.tokens.cache_read = 12_300;
    stats.turns = 3;
    let mut view = view(Style::Ascii);
    view.fields = FIELDS.map(|(field, _, _)| field).to_vec();
    view.timestamps = true;
    view.icons = Icons::Emoji;
    let done = Extras { done: true, at: 0 };
    let text = banner(&stats, &view, done, None);
    assert!(text.is_ascii(), "{text}");
    assert!(text.contains("TPS - |"), "{text}");
}

#[test]
fn unknown_values_are_left_out_but_the_speed_shows_a_dash() {
    let mut stats = Stats {
        total_ms: 1_300.0,
        turns: 1,
        ..Stats::default()
    };
    assert_eq!(plain(&stats, &view(Style::Line)), "1.3s", "not timed");
    stats.ttft_ms = Some(800.0);
    assert_eq!(
        plain(&stats, &view(Style::Line)),
        "TPS — · TTFT 0.8s · 1.3s"
    );
    assert_eq!(plain(&stats, &view(Style::Compact)), "— t/s  ⇥0.8s  1.3s");
    assert_eq!(
        plain(&stats, &view(Style::Words)),
        "speed unknown, first token after 0.8s, total 1.3s"
    );
}

#[test]
fn fields_follow_the_configured_order() {
    let mut stats = stats();
    stats.tokens.cache_read = 12_300;
    stats.tokens.cache_write = 1_000;
    stats.cost = Some(Cost::total_only(0.0123, Source::Estimate, 1_000));
    let mut view = view(Style::Line);
    view.fields = vec![Field::Cost, Field::Rate, Field::Cache, Field::Model];
    assert_eq!(
        plain(&stats, &view),
        "~$0.0123 · ~$12.30/M · cache r 12.3K w 1K · claude-opus-4-6"
    );
}

#[test]
fn cache_shows_the_sides_that_were_used() {
    let mut stats = stats();
    let mut text = |style: Style, read: u64, write: u64| {
        (stats.tokens.cache_read, stats.tokens.cache_write) = (read, write);
        let fields = vec![Field::Cache];
        plain(
            &stats,
            &View {
                fields,
                ..view(style)
            },
        )
    };
    assert_eq!(text(Style::Line, 12_300, 0), "cache r 12.3K");
    assert_eq!(text(Style::Ascii, 0, 900), "cache w 900");
    assert_eq!(text(Style::Compact, 12_300, 900), "R12.3K W900");
    assert_eq!(
        text(Style::Words, 12_300, 900),
        "cache 12.3K read and 900 written"
    );
}

#[test]
fn done_and_timestamps() {
    let mut stats = stats();
    stats.turns = 4;
    let mut view = view(Style::Line);
    view.fields = vec![Field::Time];
    let at = 1_766_700_000_000;
    let done = Extras { done: true, at };
    let time = clock::time(at, Clock::H24);
    assert_eq!(
        banner(&stats, &view, done, None),
        format!("29.7s · 4 turns · done {time}")
    );
    assert_eq!(done_notice(&view, at), format!("done {time}"));
    view.timestamps = true;
    let stamp = clock::date_time(at, Clock::H24);
    assert_eq!(
        banner(&stats, &view, done, None),
        format!("{stamp} · 29.7s · 4 turns · done")
    );
    let running = Extras { done: false, at };
    assert_eq!(
        banner(&stats, &view, running, None),
        format!("{stamp} · 29.7s · 4 turns")
    );
}

#[test]
fn colors_come_from_the_theme() {
    let theme: Theme = pi_ext_sdk::serde_json::from_value(pi_ext_sdk::serde_json::json!({
        "name": "t", "appearance": "dark", "mode": "truecolor",
        "fg": { "dim": "\u{1b}[90m", "accent": "\u{1b}[36m" }, "bg": {}, "dim": []
    }))
    .unwrap();
    let text = banner(
        &stats(),
        &view(Style::Color),
        Extras::default(),
        Some(&theme),
    );
    assert!(text.contains("\u{1b}[36m42.5"), "{text:?}");
    assert_eq!(
        pi_ext_sdk::style::strip(&text),
        plain(&stats(), &view(Style::Line))
    );
}
