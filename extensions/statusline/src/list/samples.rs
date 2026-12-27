//! Short picker samples use the same badges and joins as the live footer.

use crate::builtin::BuiltinStatusLine;
use crate::chips::{Chip, Fg, Piece, join};
use crate::colors::{RESET, ThemeColor, foreground};
use crate::config::StatusLineSettings;
use crate::model::{ContextUsage, StatusModel, StatusSnapshot};
use crate::segments::{Item, Segment};
use crate::themes::{Palette, Role, parse_badge_hex};

impl super::SettingsList {
    fn current(&self, id: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.current.as_str())
    }

    pub(super) fn choice_sample(
        &self,
        id: &str,
        value: &str,
        width: usize,
        selected: bool,
    ) -> Option<String> {
        match id {
            "preset" => badge_sample(value, None, width),
            "chip" if value != "preset" => badge_sample("pills", Some(value), width),
            "contextBarStyle" => Some(crate::segments::meter(45.0, value)),
            "theme" => {
                let palette = Palette::named(value)?;
                let vivid = self.current("colorStyle") == Some("vivid");
                let mut sample = palette_sample(&palette, if selected { width } else { 0 }, vivid);
                if !selected
                    && let Some(label) = crate::themes::description(value)
                    && width >= 30 + pi_ext_sdk::style::visible_width(label)
                {
                    sample.push_str("  ");
                    sample.push_str(&pi_ext_sdk::style::dim(label));
                }
                Some(sample)
            }
            "colorStyle" => {
                let palette = match self.current("theme") {
                    Some("preset") | None => {
                        let preset = self.current("preset")?;
                        let theme = crate::presets::PRESETS
                            .iter()
                            .find(|p| p.name == preset)?
                            .theme;
                        Palette::named(theme)
                    }
                    Some(name) => Palette::named(name),
                }
                .or_else(|| Palette::named("pi-rust"))?;
                Some(palette_sample(&palette, width, value == "vivid"))
            }
            "foreground" | "background" => {
                let rgb = parse_badge_hex(value)
                    .or_else(|| ThemeColor::from_name(value).map(ThemeColor::rgb))?;
                Some(format!("{}■■{RESET}", foreground(rgb)))
            }
            _ => None,
        }
    }
}

fn palette_sample(palette: &Palette, width: usize, vivid: bool) -> String {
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
            swatches.push_str(&foreground(palette.fill(role, vivid)));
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
            let rgb = palette.fill(role, vivid);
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

fn badge_sample(preset: &str, chip: Option<&str>, width: usize) -> Option<String> {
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
        let row = layout.lines.first_mut()?;
        row.retain(|item| !item.is_fill());
        row.truncate(if width >= 56 { 4 } else { 2 });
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
    layout
        .render(&sample, width.saturating_sub(19).max(24))
        .into_iter()
        .next()
}
