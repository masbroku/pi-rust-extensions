//! Short picker samples use the same badges and joins as the live footer.

use crate::builtin::BuiltinStatusLine;
use crate::chips::{Chip, Fg, Piece, join};
use crate::colors::{RESET, ThemeColor, foreground};
use crate::config::StatusLineSettings;
use crate::model::{ContextUsage, StatusModel, StatusSnapshot};
use crate::segments::{Item, Segment};
use crate::themes::{Palette, Role, parse_badge_hex};

pub(super) fn choice_sample(id: &str, value: &str, width: usize) -> Option<String> {
    match id {
        "preset" => badge_sample(value, None),
        "chip" if value != "preset" => badge_sample("pills", Some(value)),
        "contextBarStyle" => Some(crate::segments::meter(45.0, value)),
        "theme" => Some(palette_sample(&Palette::named(value)?, width)),
        "foreground" | "background" => {
            let rgb = parse_badge_hex(value)
                .or_else(|| ThemeColor::from_name(value).map(ThemeColor::rgb))?;
            Some(format!("{}■■{RESET}", foreground(rgb)))
        }
        _ => None,
    }
}

fn palette_sample(palette: &Palette, width: usize) -> String {
    let labels = [
        (Role::Path, "app"),
        (Role::Git, "main"),
        (Role::Model, "Pro"),
        (Role::Thinking, "high"),
        (Role::ContextOk, "45%"),
        (Role::Cost, "$0.01"),
    ];
    // Reserve room for the longest name, selection mark and cursor.
    if width < 40 {
        let mut swatches = String::new();
        for (role, _) in labels {
            swatches.push_str(&foreground(palette.rgb(role)));
            swatches.push('■');
        }
        swatches.push_str(RESET);
        return swatches;
    }
    let pieces: Vec<_> = labels
        .into_iter()
        .filter(|(role, _)| {
            width >= 56 || matches!(role, Role::Path | Role::Model | Role::ContextOk)
        })
        .map(|(role, label)| {
            let rgb = palette.rgb(role);
            Piece {
                text: label.into(),
                bg: rgb,
                fg: Fg::Rgb(rgb),
                ink: None,
                bar: None,
            }
        })
        .collect();
    join(Chip::Block, &pieces, "", false)
}

fn badge_sample(preset: &str, chip: Option<&str>) -> Option<String> {
    let settings = StatusLineSettings {
        preset: Some(preset.to_owned()),
        chip: chip.map(str::to_owned),
        ..Default::default()
    };
    let mut layout = BuiltinStatusLine::from_settings(&settings, 0);
    if chip.is_some() {
        layout.lines = vec![vec![
            Item::segment(Segment::Dir),
            Item::segment(Segment::Model),
        ]];
    } else {
        layout.lines.truncate(1);
        layout.lines.first_mut()?.truncate(2);
    }
    let sample = StatusSnapshot {
        cwd: "app".into(),
        branch: Some("main".into()),
        model: Some(StatusModel {
            id: "pro".into(),
            name: "Pro".into(),
            provider: String::new(),
            reasoning: true,
        }),
        thinking: "high".into(),
        context: Some(ContextUsage {
            percent: Some(45.0),
            ..Default::default()
        }),
        ..Default::default()
    };
    layout.render(&sample, 32).into_iter().next()
}
