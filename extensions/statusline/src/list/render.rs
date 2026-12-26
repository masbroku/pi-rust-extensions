use pi_ext_sdk::style::{self, truncate, visible_width};

use super::{SettingItem, SettingsList, VISIBLE, value_label};
use crate::colors::ThemeColor;

fn fitting_hint(width: usize, hints: &[&'static str]) -> &'static str {
    hints
        .iter()
        .copied()
        .find(|hint| visible_width(hint) <= width)
        .unwrap_or("")
}

fn rows(
    lines: &mut Vec<String>,
    cursor: usize,
    count: usize,
    width: usize,
    visible: usize,
    text: impl Fn(usize) -> String,
) {
    let start = cursor
        .saturating_sub(visible / 2)
        .min(count.saturating_sub(visible));
    let end = (start + visible).min(count);
    for index in start..end {
        let label = text(index);
        lines.push(if index == cursor {
            ThemeColor::Accent.paint(&format!("→ {label}"))
        } else {
            format!("  {label}")
        });
    }
    if count > visible {
        let mut position = format!("{}/{count}", cursor + 1);
        if start > 0 {
            position.push_str(&format!(" ↑{start}"));
        }
        if end < count {
            position.push_str(&format!(" ↓{}", count - end));
        }
        position.push_str(fitting_hint(
            width.saturating_sub(visible_width(&position)),
            &[" · Home/End · PgUp/PgDn", " · PgUp/PgDn", " Pg↑↓"],
        ));
        lines.push(style::dim(&position));
    }
}

fn setting(item: &SettingItem, label_width: usize, width: usize) -> String {
    if item.current.is_empty() && !item.values.iter().any(String::is_empty) {
        return item.label.clone();
    }
    let current = value_label(&item.current);
    // Reserve the arrow and a gap. Keep part of a long label even for oversized values.
    let room = width.saturating_sub(3);
    let columns = (label_width + 1).min(room.saturating_sub(visible_width(current)).max(room / 4));
    format!("{} {current}", style::fit(&item.label, columns))
}

impl SettingsList {
    pub fn render(&self, width: usize) -> Vec<String> {
        self.render_in(width, usize::MAX)
    }

    pub(crate) fn render_in(&self, width: usize, height: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let hints = if let Some(submenu) = &self.submenu {
            let item = &self.items[submenu.item];
            lines.push(style::bold(&item.label));
            let values = self.filtered(submenu);
            let help = values
                .get(submenu.cursor)
                .and_then(|value| super::choice_help(&item.id, value))
                .unwrap_or(&item.description);
            lines.push(style::dim(help));
            lines.push(format!("Search: {}", submenu.filter));
            let visible = height.saturating_sub(5).clamp(1, VISIBLE);
            rows(
                &mut lines,
                submenu.cursor,
                values.len(),
                width,
                visible,
                |index| {
                    let value = &values[index];
                    let label = value_label(value);
                    let mut text = if *value == item.current {
                        format!("{} ✓", truncate(label, width.saturating_sub(4)))
                    } else {
                        label.to_string()
                    };
                    if let Some(sample) =
                        self.choice_sample(&item.id, value, width, index == submenu.cursor)
                    {
                        let preferred = if item.id == "theme" { 20 } else { 17 };
                        let column =
                            preferred.min(width.saturating_sub(visible_width(&sample) + 2));
                        if visible_width(&text) < column {
                            text = format!("{}{sample}", style::fit(&text, column));
                        }
                    }
                    text
                },
            );
            if values.is_empty() {
                lines.push(style::dim(fitting_hint(
                    width,
                    &["  No match · Ctrl+U clear", "  No match", "No match"],
                )));
            }
            [
                "Type to search · Enter select · Esc back",
                "Type · Enter select · Esc back",
                "Type · Enter · Esc back",
                "Type Enter Esc",
                "↵ Esc",
            ]
        } else {
            let label_width = self
                .items
                .iter()
                .map(|item| visible_width(&item.label))
                .max()
                .unwrap_or(0);
            rows(
                &mut lines,
                self.selected,
                self.items.len(),
                width,
                height.saturating_sub(3).clamp(1, VISIBLE),
                |index| setting(&self.items[index], label_width, width),
            );
            if let Some(item) = self.items.get(self.selected) {
                lines.push(style::dim(&item.description));
            }
            [
                "↑↓ move · Enter change · Esc close",
                "↑↓ · Enter edit · Esc close",
                "↑↓ · Enter · Esc close",
                "↑↓ Enter Esc",
                "↵ Esc",
            ]
        };
        lines.push(style::dim(fitting_hint(width, &hints)));
        lines
            .into_iter()
            .map(|line| truncate(&line, width))
            .collect()
    }
}
