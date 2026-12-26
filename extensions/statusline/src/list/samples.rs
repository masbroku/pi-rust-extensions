//! Short picker samples use the same badges and joins as the live footer.

use crate::builtin::BuiltinStatusLine;
use crate::colors::{RESET, ThemeColor, foreground};
use crate::config::StatusLineSettings;
use crate::model::{ContextUsage, StatusModel, StatusSnapshot};
use crate::segments::{Item, Segment};
use crate::themes::{Palette, Role, parse_badge_hex};

pub(super) fn choice_sample(id: &str, value: &str) -> Option<String> {
    match id {
        "preset" => badge_sample(value, None),
        "chip" if value != "preset" => badge_sample("pills", Some(value)),
        "contextBarStyle" => Some(crate::segments::meter(45.0, value)),
        "theme" => {
            let palette = Palette::named(value)?;
            let mut sample = String::new();
            for role in [
                Role::Model,
                Role::Thinking,
                Role::Path,
                Role::ContextOk,
                Role::ContextWarn,
            ] {
                sample.push_str(&foreground(palette.rgb(role)));
                sample.push('■');
            }
            sample.push_str(RESET);
            Some(sample)
        }
        "foreground" | "background" => {
            let rgb = parse_badge_hex(value)
                .or_else(|| ThemeColor::from_name(value).map(ThemeColor::rgb))?;
            Some(format!("{}■■{RESET}", foreground(rgb)))
        }
        _ => None,
    }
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
