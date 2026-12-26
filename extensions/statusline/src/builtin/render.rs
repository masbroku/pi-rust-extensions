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
            let mut expanded;
            let mut row = line.as_slice();
            if automatic && let Some(index) = line.iter().position(model) {
                let thinking = line
                    .get(index + 1)
                    .is_some_and(|item| item.kind == ItemKind::Segment(Segment::Thinking));
                expanded = line.clone();
                expanded.insert(
                    index + 1 + usize::from(thinking),
                    Item::segment(Segment::FastMode),
                );
                row = &expanded;
                automatic = false;
            }
            for items in row.split(|item| self.layout == "stacked" && item.is_fill()) {
                if let Some(text) = self.render_line(items, snapshot, inner) {
                    lines.push(format!("{pad}{text}"));
                }
            }
        }
        if let Some(activity) = self.activity_row(snapshot, inner) {
            lines.push(format!("{pad}{activity}"));
        }
        lines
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
            .position(|item| self.layout != "compact" && item.is_fill())
            .unwrap_or(line.len());
        let mut row = Row::new(self, line, split, snapshot);
        if row.is_empty() {
            return None;
        }
        if let Some(text) = row.fit(width) {
            return Some(text);
        }
        // Below the minimum chip widths keep the controls, even without decoration.
        if line.iter().any(|item| {
            thinking(item) || model(item) || item.kind == ItemKind::Segment(Segment::FastMode)
        }) {
            return Some(self.compact_model(line, snapshot, width));
        }
        Some(row.plain(width))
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
                &m.name
            } else {
                &m.id
            }
        });
        if suffix.is_empty() {
            return model_label
                .map(|name| truncate(name, width))
                .unwrap_or_default();
        }
        let space = width.saturating_sub(visible_width(&suffix) + 1);
        if space > 1
            && items.iter().any(model)
            && let Some(name) = model_label
        {
            return format!("{} {suffix}", truncate(name, space));
        }
        suffix
    }
}
