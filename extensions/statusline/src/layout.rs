//! The layout editor of `/statusline`: move, add, and remove modules across rows.

use serde_json::{Value, json};

use crate::builtin::BuiltinStatusLine;
use crate::editor_items::choice;
use crate::list::{ListOutput, SettingItem, SettingsList};
use crate::segments::{ItemKind, Segment};
use pi_ext_sdk::Key;

pub fn layout_values(builtin: &BuiltinStatusLine) -> Vec<Vec<Value>> {
    builtin
        .lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|item| {
                    let mut value = match &item.kind {
                        ItemKind::Segment(segment) => json!({"segment": segment.name()}),
                        ItemKind::Text(text) => json!({"text": text}),
                    };
                    if item.min_width > 0 {
                        value["minWidth"] = json!(item.min_width);
                    }
                    if let Some(color) = &item.color {
                        value["color"] = json!(color);
                    }
                    if let Some(icon) = &item.icon {
                        value["icon"] = json!(icon);
                    }
                    if let Some(foreground) = &item.foreground {
                        value["foreground"] = json!(foreground);
                    }
                    if let Some(background) = &item.background {
                        value["background"] = json!(background);
                    }
                    value
                })
                .collect()
        })
        .collect()
}

pub fn layout_items(lines: &[Vec<Value>]) -> Vec<SettingItem> {
    let mut items = Vec::new();
    let modules: Vec<&str> = Segment::ALL.iter().map(|segment| segment.name()).collect();
    for (row, line) in lines.iter().enumerate() {
        for (index, item) in line.iter().enumerate() {
            let name = item
                .as_str()
                .or_else(|| item["segment"].as_str())
                .or_else(|| item["text"].as_str())
                .unwrap_or("?");
            let threshold = item["minWidth"].as_u64().filter(|width| *width > 0);
            let current = threshold.map_or_else(|| "edit".to_owned(), |n| format!("width ≥ {n}"));
            items.push(choice(
                &format!("{row}:{index}"),
                &format!("{}.{} {name}", row + 1, index + 1),
                "←→ move · Enter options · Del remove · Ctrl+S save",
                &current,
                &[
                    "earlier",
                    "later",
                    "previous row",
                    "next row",
                    "remove",
                    "always show",
                    "width ≥ 40",
                    "width ≥ 60",
                    "width ≥ 80",
                    "width ≥ 100",
                    "width ≥ 120",
                    "width ≥ 160",
                ],
            ));
        }
        items.push(choice(
            &format!("add:{row}"),
            &format!("Add to row {}", row + 1),
            "Search activity for live modules.",
            "choose",
            &modules,
        ));
    }
    for (id, label, description) in [
        ("row", "Add row", "Adds an empty row."),
        (
            "apply",
            "Apply layout",
            "Saves the layout. Esc discards it.",
        ),
    ] {
        items.push(choice(id, label, description, "", &[]));
    }
    items
}

pub(crate) fn layout_key(list: &mut SettingsList, key: &Key) -> ListOutput {
    let Some(id) = list.selected_id() else {
        return list.handle_key(key);
    };
    if *key == Key::Ctrl('s') {
        return ListOutput::Change("apply".into(), String::new());
    }
    if id.starts_with(|c: char| c.is_ascii_digit()) {
        let action = match key {
            Key::Left => "earlier",
            Key::Right => "later",
            Key::Delete => "remove",
            _ => return list.handle_key(key),
        };
        return ListOutput::Change(id.into(), action.into());
    }
    list.handle_key(key)
}

/// Return the new selection when the module moves.
pub fn change_layout(lines: &mut Vec<Vec<Value>>, id: &str, selected: &str) -> Option<String> {
    if id == "row" {
        lines.push(Vec::new());
        return Some(format!("add:{}", lines.len() - 1));
    }
    let (row, index) = id.split_once(':')?;
    if row == "add" {
        if let Ok(row) = index.parse::<usize>()
            && let Some(line) = lines.get_mut(row)
            && Segment::from_name(selected).is_some()
        {
            line.push(json!(selected));
        }
        return None;
    }
    let (row, index) = (row.parse::<usize>().ok()?, index.parse::<usize>().ok()?);
    let line = lines.get_mut(row).filter(|line| index < line.len())?;
    if let Some(width) = selected.strip_prefix("width ≥ ") {
        let width = width.parse::<usize>().ok()?;
        let item = &mut line[index];
        if let Some(segment) = item.as_str() {
            *item = json!({"segment":segment});
        }
        item.as_object_mut()?
            .insert("minWidth".into(), json!(width));
        return None;
    }
    match selected {
        "always show" => {
            line[index].as_object_mut()?.remove("minWidth");
        }
        "remove" => {
            line.remove(index);
        }
        "earlier" if index > 0 => {
            line.swap(index, index - 1);
            return Some(format!("{row}:{}", index - 1));
        }
        "later" if index + 1 < line.len() => {
            line.swap(index, index + 1);
            return Some(format!("{row}:{}", index + 1));
        }
        "previous row" | "next row" => {
            let target = if selected == "previous row" {
                row.checked_sub(1)?
            } else {
                row + 1
            };
            let item = line.remove(index);
            if target == lines.len() {
                lines.push(Vec::new());
            }
            let index = lines[target].len();
            lines[target].push(item);
            return Some(format!("{target}:{index}"));
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_actions_preserve_objects_and_can_remove_all_modules() {
        let pill = json!({"segment": "model", "color": "#ffffff", "icon": "M", "foreground": "#000", "background": "accent"});
        let mut lines = vec![vec![json!("dir"), pill.clone()]];
        change_layout(&mut lines, "0:1", "earlier");
        assert_eq!(lines[0][0], pill);
        change_layout(&mut lines, "0:0", "next row");
        assert_eq!(lines[1], vec![pill.clone()]);
        change_layout(&mut lines, "add:1", "contextHeadroom");
        change_layout(&mut lines, "1:0", "later");
        assert_eq!(lines[1], vec![json!("contextHeadroom"), pill]);
        change_layout(&mut lines, "1:0", "previous row");
        assert_eq!(lines[0], vec![json!("dir"), json!("contextHeadroom")]);
        change_layout(&mut lines, "1:0", "remove");
        change_layout(&mut lines, "0:1", "remove");
        change_layout(&mut lines, "0:0", "remove");
        assert!(lines.iter().all(Vec::is_empty));
    }
}
