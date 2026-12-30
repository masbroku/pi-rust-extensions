//! Argument completions of `/todo-tree`.

use pi_ext_sdk::{CompletionItem, complete_words};

use crate::config::Config;
use crate::store::Store;

pub(crate) fn completions(store: &Store, prefix: &str) -> Option<Vec<CompletionItem>> {
    let mut items: Vec<CompletionItem> = [
        ("list", "Show the todos as text"),
        ("settings ", "Open the settings, or set one"),
        ("comment ", "Add a note to a todo"),
    ]
    .into_iter()
    .map(|(value, help)| CompletionItem::new(value).description(help))
    .collect();
    match prefix.split_whitespace().next() {
        Some("settings") => items.extend(setting_items(&store.config())),
        Some("comment") => {
            let tasks = store.state().tasks;
            items.extend(tasks.iter().filter(|task| task.is_visible()).map(|task| {
                CompletionItem::new(format!("comment {} ", task.id)).description(&task.subject)
            }));
        }
        _ => {}
    }
    complete_words(prefix, items)
}

fn setting_items(config: &Config) -> Vec<CompletionItem> {
    let mut items = Vec::new();
    for (key, value) in config.values() {
        items.push(CompletionItem::new(format!("settings {key} ")).description(value));
        let choices = config.choices(&key);
        items.extend(
            choices
                .iter()
                .map(|choice| CompletionItem::new(format!("settings {key} {choice}"))),
        );
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(prefix: &str) -> Vec<String> {
        let items = complete_words(prefix, setting_items(&Config::default())).unwrap_or_default();
        items.into_iter().map(|item| item.value).collect()
    }

    #[test]
    fn completes_settings_and_the_values_they_accept() {
        assert_eq!(values("settings no"), ["settings notify "]);
        assert_eq!(values("settings maxLines "), Vec::<String>::new());
        assert_eq!(
            values("settings widget "),
            ["settings widget on", "settings widget off"]
        );
        let config = Config::default();
        for (key, _) in config.values() {
            for choice in config.choices(&key) {
                assert!(config.set(&key, choice).is_ok(), "{key} {choice}");
            }
        }
        assert_eq!(config.choices("notify").len(), 3);
    }
}
