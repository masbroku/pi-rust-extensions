use super::StatusLineEditor;
use crate::colors::ThemeColor;
use pi_ext_sdk::style::{self, truncate};

impl StatusLineEditor {
    pub fn render(&self, width: usize, preview: &[String]) -> Vec<String> {
        self.render_in(width, usize::MAX, preview)
    }

    pub fn render_in(&self, width: usize, height: usize, preview: &[String]) -> Vec<String> {
        let mut title = format!("Status line · {}", self.scope);
        let path = crate::model::format_cwd(&self.config_path, Some(&self.home));
        if style::visible_width(&title) + 3 + style::visible_width(&path) <= width {
            title.push_str(&format!(" · {path}"));
        }
        let mut lines = vec![ThemeColor::Accent.paint(&title)];
        if let Some(error) = &self.error {
            lines.push(ThemeColor::Error.paint(error));
        }
        lines.extend(preview.iter().cloned());
        if height >= 12 {
            lines.push(style::dim(&"─".repeat(width.min(60))));
        }
        let room = height.saturating_sub(lines.len());
        match (&self.badges, &self.layout) {
            (Some(badges), _) => lines.extend(badges.render_in(width, room)),
            (None, Some((rows, list))) => {
                let n = rows.len();
                let label = if n == 1 { "row" } else { "rows" };
                let mut heading = format!("Modules / order · {n} {label}");
                let hint = " · Ctrl+S save · Esc discard";
                if list.selected_id().is_some()
                    && style::visible_width(&heading) + style::visible_width(hint) <= width
                {
                    heading.push_str(hint);
                }
                lines.push(style::bold(&heading));
                lines.extend(list.render_in(width, room.saturating_sub(1)));
            }
            (None, None) => lines.extend(self.list.render_in(width, room)),
        }
        lines
            .into_iter()
            .map(|line| truncate(&line, width))
            .collect()
    }
}
