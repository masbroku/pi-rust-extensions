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
        let mut pieces: Vec<_> = MODULES
            .into_iter()
            .filter(|&segment| !self.shows(segment))
            .filter_map(|segment| self.piece(&Item::segment(segment), snapshot))
            .collect();
        if pieces.is_empty() {
            return None;
        }
        let full = join(self.chip, &pieces, &self.separator, false);
        if visible_width(&full) <= width {
            return Some(full);
        }
        // On narrow terminals drop decoration before content. Give short summaries
        // their full width and share the rest rather than losing the rightmost one.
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
