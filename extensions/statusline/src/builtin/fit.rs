//! Fit badge contents before adding ANSI, padding, and end caps.

use pi_ext_sdk::style::{truncate, visible_width};

use super::BuiltinStatusLine;
use crate::chips::{Chip, Piece, join};
use crate::model::StatusSnapshot;
use crate::segments::{Item, ItemKind, Segment};

const FLEXIBLE: [Segment; 5] = [
    Segment::Session,
    Segment::Branch,
    Segment::Cwd,
    Segment::Project,
    Segment::Dir,
];

struct Badge {
    segment: Option<Segment>,
    piece: Piece,
    right: bool,
}

pub(super) struct Row<'a> {
    layout: &'a BuiltinStatusLine,
    badges: Vec<Badge>,
}

impl<'a> Row<'a> {
    pub(super) fn new(
        layout: &'a BuiltinStatusLine,
        items: &[Item],
        split: usize,
        snapshot: &StatusSnapshot,
    ) -> Self {
        let badges = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let piece = layout.piece(item, snapshot)?;
                let segment = match item.kind {
                    ItemKind::Segment(segment) => Some(segment),
                    ItemKind::Text(_) => None,
                };
                Some(Badge {
                    segment,
                    piece,
                    right: layout.layout == "right" || index > split,
                })
            })
            .collect();
        Self { layout, badges }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.badges.is_empty()
    }

    fn width(&self, compact: bool) -> usize {
        let gap = visible_width(&self.layout.separator);
        let frame = match self.layout.chip {
            Chip::Powerline | Chip::Slanted => 3,
            Chip::Plain | Chip::Underline => 0,
            _ => 2,
        };
        let mut total = 0;
        for (i, badge) in self.badges.iter().enumerate() {
            let text = visible_width(&badge.piece.text);
            total += frame
                + if compact && badge.segment.is_some_and(|s| FLEXIBLE.contains(&s)) {
                    text.min(7)
                } else {
                    text
                };
            if i > 0 {
                total += if badge.right != self.badges[i - 1].right {
                    1
                } else {
                    gap
                };
            }
        }
        total
    }

    fn shorten(&mut self, segment: Segment, min: usize, width: usize) {
        let mut excess = self.width(false).saturating_sub(width);
        for badge in self
            .badges
            .iter_mut()
            .filter(|badge| badge.segment == Some(segment))
        {
            if excess == 0 {
                break;
            }
            let text = &mut badge.piece.text;
            let old = visible_width(text);
            *text = truncate(text, old.saturating_sub(excess).max(min));
            excess = excess.saturating_sub(old - visible_width(text));
        }
    }

    fn shrink(&mut self, width: usize) {
        use Segment::*;
        // Keep the bar when a small trim to the path alone will do.
        if self.width(false) <= width + 4 && self.width(true) <= width {
            return;
        }
        // Prefer a complete percentage to a clipped bar with no number.
        for badge in &mut self.badges {
            if badge.segment == Some(ContextBar)
                && let Some((_, percent)) = badge.piece.text.rsplit_once(' ')
                && percent.ends_with('%')
            {
                badge.piece.text = percent.to_owned();
                badge.piece.bar = None;
            }
        }
        // Plan removals against the shortest useful labels. Only then cut real text.
        for segment in [
            ContextHeadroom,
            Time,
            Version,
            Logo,
            Cache,
            CacheWrite,
            CacheRead,
            RoutedModel,
            Provider,
            Tokens,
            Cost,
            Session,
            Branch,
            Cwd,
            Project,
            Dir,
            RunState,
            ActiveTools,
            ContextRatio,
            Context,
            ContextRemaining,
            ContextUsed,
            ContextBar,
        ] {
            while self.width(true) > width && self.badges.len() > 1 {
                let Some(index) = self.badges.iter().rposition(|b| b.segment == Some(segment))
                else {
                    break;
                };
                self.badges.remove(index);
            }
            if self.width(true) <= width {
                return;
            }
        }
        if self.badges.len() == 1
            && let Some(segment) = self.badges[0].segment
            && !matches!(
                segment,
                Model | ModelName | ModelWithReasoning | Thinking | FastMode | ContextBar
            )
        {
            self.shorten(segment, 3, width);
        }
    }

    pub(super) fn right_only(&self) -> bool {
        self.badges.first().is_some_and(|badge| badge.right)
    }

    // Shorten only the name, keeping the icon, reasoning and route intact.
    fn shorten_model(&mut self, width: usize, snapshot: &StatusSnapshot) {
        let Some(model) = &snapshot.model else {
            return;
        };
        let excess = self.width(false).saturating_sub(width);
        for badge in &mut self.badges {
            let name = match badge.segment {
                Some(Segment::ModelName) => &model.name,
                Some(Segment::Model | Segment::ModelWithReasoning) => &model.id,
                _ => continue,
            };
            let room = visible_width(name).saturating_sub(excess);
            if room >= 3
                && let Some(index) = badge.piece.text.find(name)
            {
                badge
                    .piece
                    .text
                    .replace_range(index..index + name.len(), &truncate(name, room));
                return;
            }
        }
    }

    pub(super) fn fit(&mut self, width: usize, snapshot: &StatusSnapshot) -> bool {
        if self.width(false) > width {
            self.shrink(width);
            for segment in FLEXIBLE {
                if self.width(false) <= width {
                    break;
                }
                self.shorten(segment, 7, width);
            }
            if self.width(false) > width {
                self.shorten_model(width, snapshot);
                if self.width(false) > width {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn draw(self, width: usize) -> String {
        let split = self.badges.partition_point(|badge| !badge.right);
        let pieces: Vec<_> = self.badges.into_iter().map(|badge| badge.piece).collect();
        let draw =
            |group: &[Piece], right| join(self.layout.chip, group, &self.layout.separator, right);
        let left = draw(&pieces[..split], false);
        let right = draw(&pieces[split..], true);
        if left.is_empty() {
            return right;
        }
        if right.is_empty() {
            return left;
        }
        let gap = width.saturating_sub(visible_width(&left) + visible_width(&right));
        format!("{left}{}{right}", " ".repeat(gap))
    }

    pub(super) fn plain(self, width: usize) -> String {
        let pieces: Vec<_> = self.badges.into_iter().map(|badge| badge.piece).collect();
        truncate(&join(Chip::Plain, &pieces, " ", false), width)
    }
}
