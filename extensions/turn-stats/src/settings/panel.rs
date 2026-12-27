//! The settings panel of the TUI. It stays open: a key changes the row in place and saves it.

use pi_ext_clock::now_ms;
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{Key, Theme};

use super::rows::{ROWS, Row};
use super::{Changes, apply, toggle};
use crate::app::App;
use crate::config::{self, Config, FIELDS, Field, name_of};

/// Rows that pi keeps outside a panel: the footer lines and the top row of fullscreen.
const HOST_ROWS: usize = 3;
const DEFAULT_WIDTH: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Settings,
    Fields,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Redraw,
    Close,
    Save(Changes),
}

pub struct Editor {
    pub config: Config,
    pub theme: Theme,
    pub tab: Tab,
    /// The selected row of each tab.
    selected: [usize; 2],
    /// Every field in the order of the fields tab. A hidden field keeps its place.
    pub order: Vec<Field>,
    /// Keys that the project file sets; the global file cannot change them.
    project: Vec<String>,
    pub warning: Option<String>,
    /// The time in the preview.
    pub now: i64,
}

/// `fields` with the hidden ones at their default places.
fn full_order(fields: &[Field]) -> Vec<Field> {
    FIELDS.iter().fold(fields.to_vec(), |order, (field, _, _)| {
        if order.contains(field) {
            order
        } else {
            toggle(&order, *field)
        }
    })
}

impl Editor {
    pub fn new(config: Config, theme: Theme, project: Vec<String>) -> Self {
        Self {
            order: full_order(&config.tui.fields),
            config,
            theme,
            tab: Tab::Settings,
            selected: [0; 2],
            project,
            warning: None,
            now: now_ms(),
        }
    }

    pub fn selected(&self) -> usize {
        self.selected[self.tab as usize]
    }

    pub fn len(&self) -> usize {
        match self.tab {
            Tab::Settings => ROWS.len(),
            Tab::Fields => self.order.len(),
        }
    }

    pub fn locked(&self, keys: &[&str]) -> bool {
        self.project.iter().any(|key| keys.contains(&key.as_str()))
    }

    pub fn shows(&self, field: Field) -> bool {
        self.config.tui.fields.contains(&field)
    }

    pub fn key(&mut self, key: &Key) -> Action {
        self.warning = None;
        let (at, len) = (self.selected(), self.len());
        let select = match key {
            _ if key.is_cancel() => return Action::Close,
            Key::Tab | Key::BackTab => {
                self.tab = match self.tab {
                    Tab::Settings => Tab::Fields,
                    Tab::Fields => Tab::Settings,
                };
                return Action::Redraw;
            }
            Key::Char('K') if self.tab == Tab::Fields => return self.reorder(false),
            Key::Char('J') if self.tab == Tab::Fields => return self.reorder(true),
            Key::Left => return self.change(false),
            Key::Right | Key::Enter | Key::Char(' ') => return self.change(true),
            Key::Up | Key::Char('k') => (at + len - 1) % len,
            Key::Down | Key::Char('j') => (at + 1) % len,
            Key::Home | Key::PageUp => 0,
            Key::End | Key::PageDown => len - 1,
            _ => at,
        };
        self.selected[self.tab as usize] = select;
        Action::Redraw
    }

    fn change(&mut self, forward: bool) -> Action {
        match self.tab {
            Tab::Settings => {
                let row: Row = ROWS[self.selected()];
                self.save(row.keys(), row.step(&self.config, forward))
            }
            Tab::Fields => {
                let field = self.order[self.selected()];
                if self.config.tui.fields == [field] {
                    self.warning = Some("A banner needs at least one field".into());
                    return Action::Redraw;
                }
                self.save(&["fields"], self.fields(Some(field)))
            }
        }
    }

    fn reorder(&mut self, down: bool) -> Action {
        let at = self.selected();
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to >= self.order.len() {
            return Action::Redraw;
        }
        if !self.locked(&["fields"]) {
            self.order.swap(at, to);
            self.selected[self.tab as usize] = to;
        }
        self.save(&["fields"], self.fields(None))
    }

    /// The shown fields in order, after `toggled` is shown or hidden.
    fn fields(&self, toggled: Option<Field>) -> Changes {
        let shown = |field: &&Field| self.shows(**field) != (toggled == Some(**field));
        let shown = self.order.iter().filter(shown);
        let names: Vec<&str> = shown.map(|field| name_of(&FIELDS, *field)).collect();
        vec![("fields", json!(names))]
    }

    fn save(&mut self, keys: &[&str], changes: Changes) -> Action {
        if self.locked(keys) {
            self.warning = Some(format!("Set by .pi/ext/{}.json", config::NAME));
            return Action::Redraw;
        }
        Action::Save(changes)
    }

    fn saved(&mut self, result: std::result::Result<Config, String>) {
        match result {
            Ok(config) => self.config = config,
            Err(err) => {
                self.order = full_order(&self.config.tui.fields);
                self.warning = Some(err);
            }
        }
    }
}

pub async fn run(app: &App, host: &Host) -> Result<()> {
    let available = |rows: usize| rows.saturating_sub(HOST_ROWS).max(1);
    let snapshot = host.snapshot();
    let size = |of: fn(&pi_ext_sdk::Snapshot) -> Option<u64>| {
        let size = snapshot.as_deref().and_then(of)?;
        usize::try_from(size).ok()
    };
    let mut width = size(|s| s.terminal_width).unwrap_or(DEFAULT_WIDTH);
    let mut height = size(|s| s.terminal_height).map(available);
    let theme = host.theme().await.unwrap_or_default();
    let project = config::project_keys(&host.cwd());
    let mut editor = Editor::new(app.reload(host), theme, project);
    let mut panel = host.panel(editor.render(width, height)).open().await?;
    loop {
        match panel.next_event().await {
            PanelEvent::Closed => return Ok(()),
            PanelEvent::Resize(columns) => {
                width = columns;
                height = panel.height().map(available).or(height);
            }
            PanelEvent::Key(key) => match editor.key(&key) {
                Action::Close => break,
                Action::Redraw => {}
                Action::Save(changes) => editor.saved(apply(app, host, false, changes)?),
            },
        }
        panel.set_lines(editor.render(width, height))?;
    }
    panel.close(Value::Null).await.map(drop)
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
