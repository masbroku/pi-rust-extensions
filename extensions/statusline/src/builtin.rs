//! The `builtin` status line, drawn natively without a process. A preset gives the defaults;
//! `chip`, `theme`, `icons`, `segments`, `separator`, and `colors` override them.

use std::collections::BTreeMap;

mod activity;
mod fit;
mod render;

use pi_ext_sdk::style::bold;
use serde_json::Value;

use crate::chips::{BarColors, Chip, Fg, Piece};
use crate::colors::ThemeColor;
use crate::config::StatusLineSettings;
use crate::icons::Icons;
use crate::model::StatusSnapshot;
use crate::presets::{PRESETS, Preset};
use crate::segments::{Item, ItemKind, Segment, bar_cell_parts, segment_text};
use crate::themes::{Palette, Role, parse_badge_hex, parse_hex};

#[derive(Clone, Debug, PartialEq)]
pub struct BuiltinStatusLine {
    pub chip: Chip,
    /// `None` uses pi's theme tokens for text and the `pi-rust` colors for blocks.
    pub palette: Option<Palette>,
    pub vivid: bool,
    pub icons: Icons,
    pub lines: Vec<Vec<Item>>,
    pub separator: String,
    pub colors: BTreeMap<String, String>,
    pub padding: usize,
    pub right_padding: usize,
    pub context_bar_style: String,
    pub layout: String,
    pub fast_mode_display: String,
    pub activity_display: String,
}

impl BuiltinStatusLine {
    pub fn from_settings(settings: &StatusLineSettings, padding: usize) -> Self {
        let name = settings.preset.as_deref().unwrap_or("minimal");
        let preset = PRESETS
            .iter()
            .find(|preset| preset.name == name)
            .unwrap_or_else(|| {
                PRESETS
                    .iter()
                    .find(|preset| preset.name == "minimal")
                    .expect("minimal preset")
            });
        let chip = settings
            .chip
            .as_deref()
            .or(settings.style.as_deref())
            .and_then(Chip::from_name);
        let theme = settings.theme.as_deref().unwrap_or(preset.theme);
        Self {
            chip: chip.unwrap_or(preset.chip),
            palette: Palette::named(theme),
            vivid: settings.color_style.as_deref() == Some("vivid"),
            icons: settings
                .icons
                .as_deref()
                .and_then(Icons::from_name)
                .unwrap_or(preset.icons),
            lines: settings
                .segments
                .as_ref()
                .and_then(parse_lines)
                .unwrap_or_else(|| preset_lines(preset)),
            separator: settings.separator.clone().unwrap_or_else(|| match chip {
                Some(chip) if chip != preset.chip => chip.default_separator().to_string(),
                _ => preset.separator.to_string(),
            }),
            colors: settings.colors.clone().unwrap_or_default(),
            padding,
            right_padding: usize::from(settings.right_padding.unwrap_or(0).min(40)),
            context_bar_style: settings.context_bar_style.clone().unwrap_or_else(|| {
                if preset
                    .lines
                    .iter()
                    .any(|row| row.contains(&Segment::ContextBar))
                {
                    "line".into()
                } else {
                    "braille".into()
                }
            }),
            layout: settings.layout.clone().unwrap_or_else(|| "spread".into()),
            activity_display: settings
                .activity_display
                .clone()
                .unwrap_or_else(|| "auto".into()),
            fast_mode_display: settings
                .fast_mode_display
                .clone()
                .unwrap_or_else(|| "active".into()),
        }
    }

    /// A Codex `[tui] status_line` list, drawn as Codex draws it: plain text joined by ` · `.
    pub fn from_codex(items: &[String], padding: usize) -> Self {
        let codex = PRESETS
            .iter()
            .find(|preset| preset.name == "codex")
            .expect("codex preset");
        let line: Vec<Item> = items
            .iter()
            .filter_map(|name| Segment::from_name(name))
            .map(Item::segment)
            .collect();
        Self {
            chip: codex.chip,
            palette: Palette::named(codex.theme),
            vivid: true,
            icons: codex.icons,
            lines: if line.is_empty() {
                preset_lines(codex)
            } else {
                vec![line]
            },
            separator: codex.separator.to_string(),
            colors: BTreeMap::new(),
            padding,
            right_padding: 0,
            context_bar_style: "braille".into(),
            layout: "compact".into(),
            fast_mode_display: "active".into(),
            activity_display: "manual".into(),
        }
    }

    /// Whether a line shows `segment`.
    pub fn shows(&self, segment: Segment) -> bool {
        let is = |item: &Item| matches!(item.kind, ItemKind::Segment(shown) if shown == segment);
        self.lines.iter().flatten().any(is)
    }

    fn piece(&self, item: &Item, snapshot: &StatusSnapshot) -> Option<Piece> {
        if self.activity_display == "hidden"
            && matches!(item.kind, ItemKind::Segment(segment) if activity::MODULES.contains(&segment))
        {
            return None;
        }
        let fast = item.kind == ItemKind::Segment(Segment::FastMode);
        if fast && !self.show_fast(snapshot) {
            return None;
        }
        let active = fast && snapshot.fast_mode.is_some_and(|mode| mode.active);
        let (text, role, name, icon) = match &item.kind {
            ItemKind::Segment(segment) => (
                if *segment == Segment::ContextBar {
                    crate::segments::context_bar(snapshot, &self.context_bar_style)?
                } else {
                    segment_text(*segment, snapshot)?
                },
                segment.role(snapshot),
                Some(segment.name()),
                self.icons.icon(*segment),
            ),
            ItemKind::Text(text) => (text.clone(), Role::Meta, None, None),
        };
        if text.trim().is_empty() {
            return None;
        }
        let icon = item
            .icon
            .as_deref()
            .or(icon.filter(|_| !fast || active))
            .filter(|icon| !icon.is_empty());
        let start = icon.map_or(0, |icon| icon.chars().count() + 1);
        let text = match icon {
            Some(icon) => format!("{icon} {text}"),
            None => text,
        };
        let text = if active { bold(&text) } else { text };
        let bar = match &item.kind {
            ItemKind::Segment(Segment::ContextBar)
                if !snapshot.context_parts.is_empty() || self.context_bar_style == "line" =>
            {
                snapshot.context_percent().map(|percent| BarColors {
                    start,
                    cells: bar_cell_parts(percent, &snapshot.context_parts),
                    parts: snapshot.context_parts.len(),
                })
            }
            _ => None,
        };
        let custom = item.color.as_deref().or_else(|| {
            name.and_then(|name| self.colors.get(name))
                .map(String::as_str)
        });
        let segment = match item.kind {
            ItemKind::Segment(segment) => Some(segment),
            ItemKind::Text(_) => None,
        };
        static FALLBACK: std::sync::LazyLock<Palette> =
            std::sync::LazyLock::new(|| Palette::named("pi-rust").expect("pi-rust theme"));
        let palette = self.palette.as_ref().unwrap_or_else(|| &FALLBACK);
        let display_role = match segment {
            Some(Segment::Logo | Segment::Provider | Segment::RoutedModel) if !self.vivid => {
                Role::Meta
            }
            _ => role,
        };
        let bg = custom
            .and_then(spec_rgb)
            .unwrap_or_else(|| palette.fill(display_role, self.vivid));
        let fg = match (custom, &self.palette) {
            (Some(spec), _) => spec_fg(spec).unwrap_or(Fg::Rgb(bg)),
            (None, Some(_)) => Fg::Rgb(palette.text(
                display_role,
                self.vivid,
                crate::colors::light_background(),
                crate::colors::mode(),
            )),
            (None, None) => Fg::Token(token_for(role, segment)),
        };
        // Badge colors that do not parse are ignored, so the legacy colors above apply.
        let bg = item.background.as_deref().and_then(badge_rgb).unwrap_or(bg);
        let ink = item.foreground.as_deref().and_then(badge_fg);
        Some(Piece {
            text,
            fg,
            bg,
            ink,
            bar,
        })
    }
}

fn preset_lines(preset: &Preset) -> Vec<Vec<Item>> {
    preset
        .lines
        .iter()
        .map(|line| line.iter().copied().map(Item::segment).collect())
        .collect()
}

/// `["a", "b"]` is one line; `[["a"], ["b"]]` is two. Unknown entries are skipped.
fn parse_lines(value: &Value) -> Option<Vec<Vec<Item>>> {
    let items = |values: &[Value]| values.iter().filter_map(Item::parse).collect::<Vec<_>>();
    let values = value.as_array()?;
    let lines: Vec<Vec<Item>> = if values.iter().any(Value::is_array) {
        values
            .iter()
            .filter_map(Value::as_array)
            .map(|line| items(line))
            .collect()
    } else {
        vec![items(values)]
    };
    let lines: Vec<Vec<Item>> = lines.into_iter().filter(|line| !line.is_empty()).collect();
    Some(lines)
}

/// `#rrggbb` or a pi theme token such as `accent`, as sRGB.
fn spec_rgb(spec: &str) -> Option<[u8; 3]> {
    if spec.starts_with('#') {
        return parse_hex(spec);
    }
    ThemeColor::from_name(spec).map(ThemeColor::rgb)
}

fn spec_fg(spec: &str) -> Option<Fg> {
    match ThemeColor::from_name(spec) {
        Some(token) => Some(Fg::Token(token)),
        None => parse_hex(spec).map(Fg::Rgb),
    }
}

/// A badge `background`: a pi theme token, `#rrggbb`, or `#rgb`, as sRGB.
fn badge_rgb(spec: &str) -> Option<[u8; 3]> {
    badge_fg(spec).map(Fg::rgb)
}

/// A badge `foreground`: a pi theme token, `#rrggbb`, or `#rgb`.
fn badge_fg(spec: &str) -> Option<Fg> {
    match ThemeColor::from_name(spec) {
        Some(token) => Some(Fg::Token(token)),
        None => parse_badge_hex(spec).map(Fg::Rgb),
    }
}

/// The pi theme token for text without a theme, as the default footer colors it.
fn token_for(role: Role, segment: Option<Segment>) -> ThemeColor {
    match role {
        Role::ContextHigh => ThemeColor::Error,
        Role::ContextWarn => ThemeColor::Warning,
        Role::ContextOk if segment == Some(Segment::ContextBar) => ThemeColor::Success,
        Role::Model | Role::State => ThemeColor::Accent,
        _ => ThemeColor::Dim,
    }
}
