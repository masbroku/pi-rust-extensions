use pi_ext_sdk::style::{truncate, visible_width};

use super::BuiltinStatusLine;
use crate::chips::{Chip, join};
use crate::model::StatusSnapshot;
use crate::segments::{Item, Segment};

pub(super) const MODULES: [Segment; 4] = [
    Segment::Subagents,
    Segment::BackgroundTasks,
    Segment::Daemon,
    Segment::Extensions,
];

impl BuiltinStatusLine {
    pub(super) fn activity_row(&self, snapshot: &StatusSnapshot, width: usize) -> Option<String> {
        if snapshot.activity.is_empty()
            || matches!(self.activity_display.as_str(), "manual" | "hidden")
        {
            return None;
        }
        let (segments, mut pieces): (Vec<_>, Vec<_>) = MODULES
            .into_iter()
            .filter(|&segment| !self.shows(segment))
            .filter_map(|segment| Some((segment, self.piece(&Item::segment(segment), snapshot)?)))
            .unzip();
        if pieces.is_empty() {
            return None;
        }
        let full = join(self.chip, &pieces, &self.separator, self.layout == "right");
        if visible_width(&full) <= width {
            return Some(full);
        }
        // Drop decoration first. Keep the counts visible even when state names won't fit.
        let plain = join(Chip::Plain, &pieces, " ", false);
        if visible_width(&plain) <= width {
            return Some(plain);
        }
        for (segment, piece) in segments.into_iter().zip(&mut pieces) {
            piece.text = match segment {
                Segment::Subagents | Segment::BackgroundTasks => piece
                    .text
                    .replace(" running", "●")
                    .replace(" queued", "◌")
                    .replace(" completed", "✓")
                    .replace(" failed", "✗")
                    .replace(" killed", "■")
                    .replace(" timed out", "◷")
                    .replace(", ", " "),
                Segment::Daemon => piece.text.trim_end_matches(" · ← agents").to_owned(),
                _ => continue,
            };
        }
        // Give short summaries their full width and share the rest.
        let mut room = width.saturating_sub(pieces.len() - 1);
        let mut order: Vec<_> = (0..pieces.len()).collect();
        order.sort_by_key(|&index| visible_width(&pieces[index].text));
        for (i, index) in order.into_iter().enumerate() {
            let budget = room / (pieces.len() - i);
            let piece = &mut pieces[index];
            piece.text = truncate(&piece.text, budget);
            room -= visible_width(&piece.text);
        }
        Some(truncate(&join(Chip::Plain, &pieces, " ", false), width))
    }
}
