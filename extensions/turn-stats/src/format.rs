//! The banner line: fields in the configured order, drawn in one of the styles.

use pi_ext_sdk::Theme;

use crate::clock;
use crate::config::{Field, Icons, Style, View};
use crate::stats::{Source, Stats};

/// `567`, `1.2K`, `2K`, `15.3K`, `1.5M`, `1.2B`.
pub fn count(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    let mut value = n as f64 / 1_000.0;
    let mut unit = 'K';
    for next in ['M', 'B'] {
        // 999,950 rounds to 1000.0K, which reads better as 1M.
        if value < 999.95 {
            break;
        }
        value /= 1_000.0;
        unit = next;
    }
    let text = format!("{value:.1}");
    format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
}

/// `1.2s` below a minute, then the two largest units: `1m 30s`, `2h 15m`, `3d 4h`.
pub fn duration(ms: f64) -> String {
    let tenths = (ms.max(0.0) / 100.0).round();
    if tenths < 600.0 {
        return format!("{:.1}s", tenths / 10.0);
    }
    let seconds = (ms / 1_000.0).round() as u64;
    let (minutes, hours, days) = (seconds / 60, seconds / 3_600, seconds / 86_400);
    match (days, hours) {
        (0, 0) => format!("{minutes}m {}s", seconds % 60),
        (0, _) => format!("{hours}h {}m", minutes % 60),
        _ => format!("{days}d {}h", hours % 24),
    }
}

/// `$12.30`, `$0.42`, `$0.0123`; small amounts keep two digits that say something.
fn usd(amount: f64) -> String {
    if amount >= 0.1 || amount == 0.0 {
        format!("${amount:.2}")
    } else {
        format!("${amount:.4}")
    }
}

/// The icons of a set for speed, first token, time, input, output, cache, stalls, USD, model, and
/// done. An empty string leaves the label; USD already has its sign.
fn set(icons: Icons) -> [&'static str; 10] {
    match icons {
        Icons::None => [""; 10],
        Icons::Unicode => ["↯", "⇥", "◷", "↑", "↓", "≡", "‖", "", "", "✓"],
        Icons::UnicodeShapes => ["◆", "◌", "◉", "▲", "▼", "▤", "▮", "", "", "■"],
        Icons::UnicodeLight => ["»", "⇢", "⊙", "⇡", "⇣", "≣", "⊘", "", "", "√"],
        Icons::Nerd => [
            "\u{f04c5}", // md-speedometer
            "\u{f051f}", // md-timer_sand
            "\u{f017}",  // fa-clock
            "\u{f062}",  // fa-arrow_up
            "\u{f063}",  // fa-arrow_down
            "\u{f1c0}",  // fa-database
            "\u{f04c}",  // fa-pause
            "",
            "\u{f06a9}", // md-robot
            "\u{f00c}",  // fa-check
        ],
        Icons::NerdOutline => [
            "\u{f06d5}", // md-flash_outline
            "\u{f051b}", // md-timer_outline
            "\u{f0150}", // md-clock_outline
            "\u{f0ce2}", // md-arrow_up_circle_outline
            "\u{f0cdc}", // md-arrow_down_circle_outline
            "\u{f1632}", // md-database_outline
            "\u{f03e6}", // md-pause_circle_outline
            "",
            "\u{f167a}", // md-robot_outline
            "\u{f05e1}", // md-check_circle_outline
        ],
        Icons::NerdCode => [
            "\u{eacd}", // cod-dashboard
            "\u{eb7c}", // cod-watch
            "\u{ea82}", // cod-history
            "\u{eaa1}", // cod-arrow_up
            "\u{ea9a}", // cod-arrow_down
            "\u{eace}", // cod-database
            "\u{ead1}", // cod-debug_pause
            "", "\u{eb08}", // cod-hubot
            "\u{eab2}", // cod-check
        ],
        Icons::Emoji => ["⚡", "🎬", "🕐", "📥", "📤", "💾", "💤", "💰", "🤖", "🏁"],
        Icons::EmojiBold => ["🔥", "🚦", "🕒", "🔼", "🔽", "📦", "🛑", "💵", "🧠", "🎯"],
        Icons::EmojiFun => ["🐇", "🐣", "🐢", "👂", "💬", "🐘", "🐌", "💸", "👽", "🎉"],
    }
}

fn icon(icons: Icons, field: Field) -> &'static str {
    let [tps, ttft, time, input, output, cache, stall, usd, model, _] = set(icons);
    match field {
        Field::Tps => tps,
        Field::Ttft => ttft,
        Field::Time => time,
        Field::In => input,
        Field::Out => output,
        Field::Cache => cache,
        Field::Stall => stall,
        Field::Rate | Field::Cost => usd,
        Field::Model => model,
    }
}

/// The icons of a view; `ascii` has none.
fn icons(view: &View) -> Icons {
    if view.style == Style::Ascii {
        Icons::None
    } else {
        view.icons
    }
}

/// An icon, a label, and a value, joined by the style.
struct Part {
    icon: &'static str,
    before: &'static str,
    value: String,
    after: &'static str,
}

fn part(before: &'static str, value: String, after: &'static str) -> Part {
    Part {
        icon: "",
        before,
        value,
        after,
    }
}

fn field(field: Field, stats: &Stats, style: Style) -> Option<Part> {
    let words = style == Style::Words;
    let compact = style == Style::Compact;
    let tokens = &stats.tokens;
    let known = tokens.total() > 0;
    let dash = if style == Style::Ascii { "-" } else { "—" };
    let about = |source: Source| if source == Source::Estimate { "~" } else { "" };
    Some(match field {
        // Without a first token nothing was timed; a dash is for a stream that hides its speed.
        Field::Tps if stats.speed.is_none() && stats.ttft_ms.is_none() => return None,
        Field::Tps => match stats.tps() {
            None if words => part("speed ", "unknown".into(), ""),
            None if compact => part("", dash.into(), " t/s"),
            None => part("TPS ", dash.into(), ""),
            Some(tps) if words => part("", format!("{tps:.1}"), " tokens/s"),
            Some(tps) if compact => part("", format!("{tps:.1}"), " t/s"),
            Some(tps) => part("TPS ", format!("{tps:.1}"), " tok/s"),
        },
        Field::Ttft => {
            let value = duration(stats.ttft_ms?);
            match style {
                Style::Words => part("first token after ", value, ""),
                Style::Compact => part("⇥", value, ""),
                _ => part("TTFT ", value, ""),
            }
        }
        Field::Time => part(
            if words { "total " } else { "" },
            duration(stats.total_ms),
            "",
        ),
        Field::In if known => match style {
            Style::Words => part("", count(tokens.input), " in"),
            Style::Compact => part("↑", count(tokens.input), ""),
            _ => part("in ", count(tokens.input), ""),
        },
        Field::Out if known => match style {
            Style::Words => part("", count(tokens.output), " out"),
            Style::Compact => part("↓", count(tokens.output), ""),
            _ => part("out ", count(tokens.output), ""),
        },
        Field::Cache if tokens.cache_read + tokens.cache_write > 0 => {
            let (labels, before) = match style {
                Style::Words => (["", ""], "cache "),
                Style::Compact => (["R", "W"], ""),
                _ => (["r ", "w "], "cache "),
            };
            let ends = if words {
                [" read", " written"]
            } else {
                ["", ""]
            };
            let sides = [tokens.cache_read, tokens.cache_write];
            let shown: Vec<String> = (0..2)
                .filter(|side| sides[*side] > 0)
                .map(|side| format!("{}{}{}", labels[side], count(sides[side]), ends[side]))
                .collect();
            part(before, shown.join(if words { " and " } else { " " }), "")
        }
        Field::Stall if stats.stalls > 0 => {
            let (time, times) = (duration(stats.stall_ms), stats.stalls);
            match style {
                Style::Words => part("stalled ", format!("{time} ({times}×)"), ""),
                Style::Compact => part("‖", format!("{time}×{times}"), ""),
                Style::Ascii => part("stall ", format!("{time} x{times}"), ""),
                _ => part("stall ", format!("{time}×{times}"), ""),
            }
        }
        Field::Rate => {
            let cost = stats.cost?;
            let value = format!("{}${:.2}", about(cost.source), cost.per_million()?);
            part("", value, if words { " per million tokens" } else { "/M" })
        }
        Field::Cost => {
            let cost = stats.cost?;
            let value = format!("{}{}", about(cost.source), usd(cost.total));
            part(if words { "cost " } else { "" }, value, "")
        }
        Field::Model => part("", stats.model.clone(), ""),
        Field::In | Field::Out | Field::Cache | Field::Stall => return None,
    })
}

/// What stands next to the numbers.
#[derive(Debug, Default, Clone, Copy)]
pub struct Extras {
    /// The run is complete: adds `done` and the time.
    pub done: bool,
    /// The time to show, in Unix milliseconds.
    pub at: i64,
}

/// The fields of a banner as the style draws them, and what stands between them.
pub struct Drawn {
    pub parts: Vec<String>,
    pub separator: String,
}

impl Drawn {
    fn line(&self) -> String {
        self.parts.join(&self.separator)
    }
}

/// `theme` colors [`Style::Color`]; without it that style looks like [`Style::Line`].
pub fn banner(stats: &Stats, view: &View, extras: Extras, theme: Option<&Theme>) -> String {
    draw(stats, view, extras, theme).line()
}

/// [`banner`] before its fields are joined.
pub fn draw(stats: &Stats, view: &View, extras: Extras, theme: Option<&Theme>) -> Drawn {
    let mut parts: Vec<Part> = view
        .fields
        .iter()
        .filter_map(|f| {
            let mut part = field(*f, stats, view.style)?;
            part.icon = icon(icons(view), *f);
            // An icon says what the label says; only `words` stays a sentence.
            if !part.icon.is_empty() && view.style != Style::Words {
                part.before = "";
            }
            Some(part)
        })
        .collect();
    if stats.turns > 1 {
        parts.push(part("", stats.turns.to_string(), " turns"));
    }
    frame(parts, view, extras, theme)
}

/// `done` without numbers, for clients that got the numbers of the only turn just before.
pub fn done_notice(view: &View, at: i64) -> String {
    frame(Vec::new(), view, Extras { done: true, at }, None).line()
}

fn frame(mut parts: Vec<Part>, view: &View, extras: Extras, theme: Option<&Theme>) -> Drawn {
    if view.timestamps {
        let stamp = clock::date_time(extras.at, view.clock);
        parts.insert(0, part("", stamp, ""));
    }
    if extras.done {
        // The timestamp already has the time.
        let time = (!view.timestamps).then(|| clock::time(extras.at, view.clock));
        let mut done = match time {
            Some(time) => part("done ", time, ""),
            None => part("", "done".into(), ""),
        };
        [.., done.icon] = set(icons(view));
        parts.push(done);
    }
    let separator = match view.style {
        Style::Line | Style::Color => " · ",
        Style::Compact => "  ",
        Style::Words => ", ",
        Style::Ascii => " | ",
    };
    let theme = theme.filter(|_| view.style == Style::Color);
    let paint = |token: &str, text: &str| match theme {
        Some(theme) if !text.is_empty() => theme.fg(token, text),
        _ => text.to_owned(),
    };
    let texts = parts
        .iter()
        .map(|part| {
            let before = match part.icon {
                "" => paint("dim", part.before),
                icon => paint("dim", &format!("{icon} {}", part.before)),
            };
            let after = paint("dim", part.after);
            format!("{before}{}{after}", paint("accent", &part.value))
        })
        .collect();
    Drawn {
        parts: texts,
        separator: paint("dim", separator),
    }
}

#[cfg(test)]
#[path = "format_tests.rs"]
mod tests;
