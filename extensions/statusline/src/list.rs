//! A keyboard settings list: each item opens a searchable list of values.

use pi_ext_sdk::Key;

mod render;
mod samples;

const VISIBLE: usize = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingItem {
    pub id: String,
    pub label: String,
    pub description: String,
    pub current: String,
    /// The values to pick from; empty for an action that Enter runs.
    pub values: Vec<String>,
    /// Enter reports [`ListOutput::Open`] instead of opening the values.
    pub custom: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListOutput {
    None,
    Change(String, String),
    Open(String),
    Cancel,
}

#[derive(Debug, Default)]
struct Submenu {
    item: usize,
    filter: String,
    cursor: usize,
}

#[derive(Debug, Default)]
pub struct SettingsList {
    items: Vec<SettingItem>,
    selected: usize,
    submenu: Option<Submenu>,
}

pub fn value_label(value: &str) -> &str {
    match value {
        "" => "none",
        "active" => "when on",
        "available" => "when supported",
        " " => "1 space",
        "  " => "2 spaces",
        " · " => "dot ( · )",
        " | " => "pipe ( | )",
        value => value,
    }
}

fn choice_help(id: &str, value: &str) -> Option<&'static str> {
    if id == "theme" {
        return crate::themes::description(value);
    }
    if id == "layout" {
        return match value {
            "spread" => Some("Move modules after fill to the right"),
            "compact" => Some("Group modules on the left"),
            "center" => Some("Center each row between margins"),
            "right" => Some("Group modules on the right"),
            "stacked" => Some("Start a new row at fill"),
            _ => None,
        };
    }
    if id == "preset" {
        return match value {
            "focus" => Some("One row with model and context"),
            "monitor" => Some("Live tools and a context meter"),
            "ledger" => Some("Routing, cache and cost totals"),
            _ => None,
        };
    }
    if id == "activityDisplay" {
        return match value {
            "auto" => Some("Add a row for unplaced activity"),
            "manual" => Some("Only show modules you place"),
            "hidden" => Some("Hide all activity modules"),
            _ => None,
        };
    }
    if value.starts_with("width ≥ ") {
        return Some("Hide below this terminal width");
    }
    if value == "always show" {
        return Some("Remove the minimum width");
    }
    if !id.starts_with("add:") {
        return None;
    }
    match value {
        "modelName" => Some("Model display name"),
        "routedModel" => Some("Routed model and thinking level"),
        "cacheRead" => Some("Tokens read from cache"),
        "cacheWrite" => Some("Tokens written to cache"),
        "contextRatio" => Some("Context tokens / window size"),
        "activeTools" => Some("Running tool and parallel count"),
        "subagents" => Some("Activity: running and queued agents"),
        "backgroundTasks" => Some("Activity: background task counts"),
        "daemon" => Some("Activity: daemon session status"),
        "extensions" => Some("Activity: other extensions"),
        "fill" => Some("Separate left and right groups"),
        _ => None,
    }
}

fn move_cursor(cursor: usize, count: usize, key: &Key) -> usize {
    let last = count.saturating_sub(1);
    match key {
        Key::Up => cursor.checked_sub(1).unwrap_or(last),
        Key::Down => (cursor + 1) % count.max(1),
        Key::Home => 0,
        Key::End => last,
        Key::PageUp => cursor.saturating_sub(VISIBLE),
        Key::PageDown => (cursor + VISIBLE).min(last),
        _ => cursor,
    }
}

impl SettingsList {
    pub fn new(items: Vec<SettingItem>) -> Self {
        Self {
            items,
            selected: 0,
            submenu: None,
        }
    }

    /// Replaces the items and selects `id`, or keeps the position when `id` is gone.
    pub fn replace(&mut self, items: Vec<SettingItem>, id: &str) {
        self.items = items;
        self.submenu = None;
        match self.items.iter().position(|item| item.id == id) {
            Some(index) => self.selected = index,
            None => self.selected = self.selected.min(self.items.len().saturating_sub(1)),
        }
    }

    pub fn select_item(&mut self, id: &str) {
        if let Some(index) = self.items.iter().position(|item| item.id == id) {
            self.selected = index;
        }
    }

    pub(crate) fn selected_id(&self) -> Option<&str> {
        if self.submenu.is_some() {
            return None;
        }
        self.items.get(self.selected).map(|item| item.id.as_str())
    }

    /// The item id and the value under the cursor of the open value list.
    pub fn highlighted(&self) -> Option<(String, String)> {
        let submenu = self.submenu.as_ref()?;
        let value = self.filtered(submenu).into_iter().nth(submenu.cursor)?;
        Some((self.items[submenu.item].id.clone(), value))
    }

    fn filtered(&self, submenu: &Submenu) -> Vec<String> {
        let filter = submenu.filter.to_lowercase();
        let item = &self.items[submenu.item];
        if filter.is_empty() {
            return item.values.clone();
        }
        // A match in a description must not displace a typed choice like "right".
        let mut matches = Vec::new();
        for value in &item.values {
            let name = value.to_lowercase();
            let label = value_label(value).to_lowercase();
            let rank = if name == filter || label == filter {
                0
            } else if name.starts_with(&filter) || label.starts_with(&filter) {
                1
            } else if name.contains(&filter) || label.contains(&filter) {
                2
            } else if choice_help(&item.id, value)
                .is_some_and(|text| text.to_lowercase().contains(&filter))
            {
                3
            } else {
                continue;
            };
            matches.push((rank, value));
        }
        matches.sort_by_key(|(rank, _)| *rank);
        matches
            .into_iter()
            .map(|(_, value)| value.clone())
            .collect()
    }

    pub fn handle_key(&mut self, key: &Key) -> ListOutput {
        if let Some(mut submenu) = self.submenu.take() {
            let values = self.filtered(&submenu);
            match key {
                Key::Escape | Key::Ctrl('c') => return ListOutput::None,
                Key::Enter => {
                    if let Some(value) = values.get(submenu.cursor) {
                        return ListOutput::Change(
                            self.items[submenu.item].id.clone(),
                            value.clone(),
                        );
                    }
                }
                Key::Ctrl('u') => {
                    submenu.filter.clear();
                    submenu.cursor = 0;
                }
                Key::Backspace => {
                    submenu.filter.pop();
                    submenu.cursor = 0;
                }
                Key::Char(c) => {
                    submenu.filter.push(*c);
                    submenu.cursor = 0;
                }
                Key::Text(text) => {
                    submenu.filter.push_str(text);
                    submenu.cursor = 0;
                }
                _ => submenu.cursor = move_cursor(submenu.cursor, values.len(), key),
            }
            self.submenu = Some(submenu);
            return ListOutput::None;
        }
        let count = self.items.len();
        match key {
            _ if key.is_cancel() => ListOutput::Cancel,
            Key::Enter if count > 0 => {
                let item = &self.items[self.selected];
                if item.custom {
                    return ListOutput::Open(item.id.clone());
                }
                if item.values.is_empty() {
                    return ListOutput::Change(item.id.clone(), "yes".into());
                }
                let cursor = item
                    .values
                    .iter()
                    .position(|value| *value == item.current)
                    .unwrap_or(0);
                self.submenu = Some(Submenu {
                    item: self.selected,
                    filter: String::new(),
                    cursor,
                });
                ListOutput::None
            }
            _ => {
                self.selected = move_cursor(self.selected, count, key);
                ListOutput::None
            }
        }
    }
}

#[cfg(test)]
mod tests;
