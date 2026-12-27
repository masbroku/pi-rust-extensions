//! Lines of the settings panel: the tabs, a preview of the banner, the rows, and the keys.

use pi_ext_sdk::style::{bold, truncate, visible_width};

use super::panel::{Editor, Tab};
use super::rows::{Control, ROWS, Row};
use super::sample;
use crate::config::{FIELDS, Field, Show, Style, View};
use crate::format::{Extras, banner, draw};
use crate::stats::{Cost, Source, Stats, Tokens};

const MIN_WIDTH: usize = 24;
const LABEL: usize = 15;
/// Keeps the rows in place when the preview gets shorter.
const PREVIEW_LINES: usize = 2;
const RUN_TURNS: u32 = 4;

/// A turn with a value for every field.
fn preview_stats(turns: u32) -> Stats {
    let sample = sample();
    let tokens = Tokens {
        cache_read: 12_300,
        ..sample.tokens
    };
    Stats {
        model: "claude-opus-4-6".into(),
        tokens,
        stall_ms: 4_300.0,
        stalls: 1,
        cost: Some(Cost::total_only(0.0508, Source::List, tokens.total())),
        turns,
        ..sample
    }
}

/// Joins `parts` into lines of at most `width` columns and breaks only between parts.
fn flow(parts: &[String], separator: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for part in parts {
        match lines.last_mut() {
            Some(line)
                if visible_width(line) + visible_width(separator) + visible_width(part)
                    <= width =>
            {
                line.push_str(separator);
                line.push_str(part);
            }
            _ => lines.push(part.clone()),
        }
    }
    lines
}

impl Editor {
    fn accent(&self, text: &str) -> String {
        self.theme.fg("accent", text)
    }

    fn muted(&self, text: &str) -> String {
        self.theme.fg("muted", text)
    }

    fn switch(&self, on: bool) -> String {
        if on {
            self.theme.fg("success", "●")
        } else {
            self.muted("○")
        }
    }

    pub fn render(&self, width: usize, height: Option<usize>) -> Vec<String> {
        let width = width.max(MIN_WIDTH);
        let rule = self.theme.fg("border", &"─".repeat(width));
        let mut lines = vec![rule.clone(), self.title(), String::new()];
        lines.extend(self.preview(width - 2));
        lines.push(String::new());

        let note = match &self.warning {
            Some(warning) => self.theme.fg("warning", warning),
            None => self.muted(&self.help()),
        };
        let mut foot = vec![String::new(), format!(" {note}")];
        let hints = flow(&self.hints(), " · ", width - 2);
        foot.extend(hints.iter().map(|line| self.muted(&format!(" {line}"))));
        foot.push(rule);

        let room = height.map_or(usize::MAX, |rows| {
            rows.saturating_sub(lines.len() + foot.len())
        });
        lines.extend(self.rows(width, room.max(1)));
        lines.extend(foot);
        lines.truncate(height.unwrap_or(usize::MAX));
        lines.iter().map(|line| truncate(line, width)).collect()
    }

    fn title(&self) -> String {
        let fields = format!("Fields {}/{}", self.config.tui.fields.len(), FIELDS.len());
        let tab = |tab: Tab, label: &str| {
            if tab == self.tab {
                self.accent(&bold(&format!("[{label}]")))
            } else {
                self.muted(&format!(" {label} "))
            }
        };
        format!(
            " {}  {} {}",
            bold("Turn stats"),
            tab(Tab::Settings, "Settings"),
            tab(Tab::Fields, &fields)
        )
    }

    fn preview(&self, width: usize) -> Vec<String> {
        let view = &self.config.tui;
        let turns = match view.show {
            Show::Off => {
                let mut lines = vec![self.muted(" No banner. Stats are still recorded.")];
                lines.resize(PREVIEW_LINES, String::new());
                return lines;
            }
            Show::Turns => view.every,
            Show::Idle => RUN_TURNS,
        };
        let extras = Extras {
            done: view.done,
            at: self.now,
        };
        let drawn = draw(&preview_stats(turns), view, extras, Some(&self.theme));
        let mut lines: Vec<String> = flow(&drawn.parts, &drawn.separator, width)
            .iter()
            .map(|line| format!(" {line}"))
            .collect();
        lines.resize(lines.len().max(PREVIEW_LINES), String::new());
        lines
    }

    /// The rows around the selected one that fit in `room` lines.
    fn rows(&self, width: usize, room: usize) -> Vec<String> {
        let (at, len) = (self.selected(), self.len());
        let cut = len > room;
        let visible = if cut {
            room.saturating_sub(1).max(1)
        } else {
            len
        };
        let start = at.saturating_sub(visible / 2).min(len - visible);
        let mut lines: Vec<String> = (start..start + visible)
            .map(|row| {
                let pointer = if row == at {
                    self.accent("→ ")
                } else {
                    "  ".into()
                };
                let text = match self.tab {
                    Tab::Settings => self.setting(ROWS[row], row == at, width),
                    Tab::Fields => self.field(self.order[row], row == at),
                };
                format!("{pointer}{text}")
            })
            .collect();
        if cut && room > 1 {
            lines.push(self.muted(&format!("  ({}/{len})", at + 1)));
        }
        lines
    }

    fn label(&self, text: &str, width: usize, selected: bool) -> String {
        let text = format!("{text:<width$}");
        if selected {
            self.accent(&bold(&text))
        } else {
            text
        }
    }

    fn setting(&self, row: Row, selected: bool, width: usize) -> String {
        let label = self.label(row.label(), LABEL, selected);
        let locked = self.locked(row.keys());
        let value = match row.control(&self.config) {
            Control::Toggle(on) => {
                format!("{} {}", self.switch(on), if on { "on" } else { "off" })
            }
            Control::Choice { names, at } if selected && !locked => {
                self.choices(&names, at, width.saturating_sub(LABEL + 3))
            }
            Control::Choice { names, at } => names[at].clone(),
        };
        let tag = if locked {
            self.muted("  project")
        } else {
            String::new()
        };
        format!("{label} {value}{tag}")
    }

    /// All names when they fit in `width`, else the current one and its place.
    fn choices(&self, names: &[String], at: usize, width: usize) -> String {
        let all: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                if i == at {
                    self.accent(&bold(&format!("[{name}]")))
                } else {
                    self.muted(name)
                }
            })
            .collect();
        let all = all.join("  ");
        if visible_width(&all) <= width {
            return all;
        }
        let place = self.muted(&format!("{}/{}", at + 1, names.len()));
        format!(
            "{} {} {}  {place}",
            self.accent("‹"),
            names[at],
            self.accent("›")
        )
    }

    fn field(&self, field: Field, selected: bool) -> String {
        let on = self.shows(field);
        let help = FIELDS.iter().find(|(other, _, _)| *other == field);
        let name = help.map_or("", |(_, _, help)| help);
        let widest = FIELDS.iter().map(|(_, _, help)| visible_width(help)).max();
        let label = self.label(name, widest.unwrap_or(0), selected);
        let view = View {
            fields: vec![field],
            timestamps: false,
            style: match self.config.tui.style {
                Style::Color => Style::Line,
                style => style,
            },
            ..self.config.tui.clone()
        };
        let example = banner(&preview_stats(1), &view, Extras::default(), None);
        format!("{} {label}  {}", self.switch(on), self.muted(&example))
    }

    fn help(&self) -> String {
        match self.tab {
            Tab::Settings => ROWS[self.selected()].help(&self.config),
            Tab::Fields => String::new(),
        }
    }

    fn hints(&self) -> Vec<String> {
        let hints: &[&str] = match self.tab {
            Tab::Settings => &["↑↓ move", "←→ change", "tab fields", "esc close"],
            Tab::Fields => &[
                "↑↓ move",
                "space on/off",
                "J/K reorder",
                "tab settings",
                "esc close",
            ],
        };
        hints.iter().map(|hint| (*hint).to_owned()).collect()
    }
}
