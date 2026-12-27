use pi_ext_sdk::style::{bold, truncate, visible_width};

use super::BuiltinStatusLine;
use crate::chips::{Chip, join};
use crate::model::StatusSnapshot;
use crate::segments::{Item, ItemKind, Segment, segment_text};

use super::fit::Row;

fn model(item: &Item) -> bool {
    matches!(
        item.kind,
        ItemKind::Segment(Segment::Model | Segment::ModelName | Segment::ModelWithReasoning)
    )
}

fn thinking(item: &Item) -> bool {
    matches!(
        item.kind,
        ItemKind::Segment(Segment::ModelWithReasoning | Segment::Thinking)
    )
}

impl BuiltinStatusLine {
    /// Insert the default indicator only at render time, leaving saved layouts intact.
    pub fn render(&self, snapshot: &StatusSnapshot, width: usize) -> Vec<String> {
        if width <= self.padding + self.right_padding {
            return Vec::new();
        }
        let inner = width - self.padding - self.right_padding;
        let pad = " ".repeat(self.padding);
        let mut automatic = !self.shows(Segment::FastMode) && self.show_fast(snapshot);
        let mut lines = Vec::new();
        for line in &self.lines {
            let mut row = std::borrow::Cow::Borrowed(line.as_slice());
            if line.iter().any(|item| item.min_width > width) {
                row.to_mut().retain(|item| item.min_width <= width);
            }
            if automatic && let Some(index) = row.iter().position(model) {
                let thinking = row
                    .get(index + 1)
                    .is_some_and(|item| item.kind == ItemKind::Segment(Segment::Thinking));
                row.to_mut().insert(
                    index + 1 + usize::from(thinking),
                    Item::segment(Segment::FastMode),
                );
                automatic = false;
            }
            for items in row.split(|item| self.layout == "stacked" && item.is_fill()) {
                if let Some(text) = self.render_line(items, snapshot, inner) {
                    lines.push(format!("{pad}{text}"));
                }
            }
        }
        if let Some(activity) = self.activity_row(snapshot, inner) {
            let text = self.align(activity, inner, false);
            lines.push(format!("{pad}{text}"));
        }
        lines
    }

    fn align(&self, text: String, width: usize, right_only: bool) -> String {
        let spaces = match self.layout.as_str() {
            "center" => width.saturating_sub(visible_width(&text)) / 2,
            "right" => width.saturating_sub(visible_width(&text)),
            _ if right_only => width.saturating_sub(visible_width(&text)),
            _ => return text,
        };
        format!("{}{text}", " ".repeat(spaces))
    }

    pub(super) fn show_fast(&self, snapshot: &StatusSnapshot) -> bool {
        snapshot.fast_mode.is_some_and(|mode| {
            mode.available
                && match self.fast_mode_display.as_str() {
                    "hidden" => false,
                    "available" => true,
                    _ => mode.active,
                }
        })
    }

    fn render_line(
        &self,
        line: &[Item],
        snapshot: &StatusSnapshot,
        width: usize,
    ) -> Option<String> {
        let split = line
            .iter()
            .position(|item| {
                !matches!(self.layout.as_str(), "compact" | "center" | "right") && item.is_fill()
            })
            .unwrap_or(line.len());
        let mut row = Row::new(self, line, split, snapshot);
        if row.is_empty() {
            return None;
        }
        let fitted = row.fit(width, snapshot);
        let right_only = row.right_only();
        let text = if fitted {
            row.draw(width)
        } else if line.iter().any(|item| {
            thinking(item) || model(item) || item.kind == ItemKind::Segment(Segment::FastMode)
        }) {
            // Below minimum chip widths keep the controls without decoration.
            self.compact_model(line, snapshot, width)
        } else {
            row.plain(width)
        };
        (!text.is_empty()).then(|| self.align(text, width, right_only))
    }

    fn compact_model(&self, items: &[Item], snapshot: &StatusSnapshot, width: usize) -> String {
        let badge = items
            .iter()
            .find(|item| item.kind == ItemKind::Segment(Segment::FastMode))
            .and_then(|item| self.piece(item, snapshot));
        let mut suffix = String::new();
        if let Some(mut badge) = badge {
            let active = snapshot.fast_mode.is_some_and(|mode| mode.active);
            if visible_width(&badge.text) > width {
                badge.text = match (active, width) {
                    (true, 4..) => bold("FAST"),
                    (true, 2..) => bold("⚡"),
                    (false, 3..) => "off".into(),
                    _ => return String::new(),
                };
            }
            suffix = join(Chip::Plain, &[badge], "", false);
        }
        if items.iter().any(thinking)
            && let Some(level) = segment_text(Segment::Thinking, snapshot)
        {
            if suffix.is_empty() {
                suffix = truncate(&level, width);
            } else if visible_width(&level) + 1 + visible_width(&suffix) <= width {
                suffix = format!("{level} {suffix}");
            }
        }
        let model_label = snapshot.model.as_ref().map(|m| {
            if items
                .iter()
                .any(|i| i.kind == ItemKind::Segment(Segment::ModelName))
            {
                crate::labels::plain(m.name.clone())
            } else {
                crate::labels::plain(m.id.clone())
            }
        });
        if suffix.is_empty() {
            return model_label
                .map(|name| truncate(&name, width))
                .unwrap_or_default();
        }
        let space = width.saturating_sub(visible_width(&suffix) + 1);
        if space > 1
            && items.iter().any(model)
            && let Some(name) = model_label
        {
            return format!("{} {suffix}", truncate(&name, space));
        }
        suffix
    }
}
