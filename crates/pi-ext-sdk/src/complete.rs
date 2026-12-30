//! Argument completions of slash commands.

use crate::CompletionItem;

/// The `items` that complete the argument text `prefix`, one word at a time: `remove ` for `re`,
/// then `remove anthropic-2` for `remove `. The value of an item is the whole argument text. End
/// it with a space when another word can follow, so pi lists the next words right away. Items
/// without a label show their last word. `None` when nothing matches.
pub fn complete_words(
    prefix: &str,
    items: impl IntoIterator<Item = CompletionItem>,
) -> Option<Vec<CompletionItem>> {
    let typed = prefix.trim_start();
    let word_start = typed
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())
        .map_or(0, |(index, c)| index + c.len_utf8());
    let matching: Vec<CompletionItem> = items
        .into_iter()
        .filter(|item| item.value.starts_with(typed))
        .filter_map(|item| {
            let word = item.value[word_start..].trim_end().to_owned();
            let is_one_word = !word.is_empty() && !word.contains(char::is_whitespace);
            is_one_word.then(|| CompletionItem {
                label: item.label.or(Some(word)),
                ..item
            })
        })
        .collect();
    (!matching.is_empty()).then_some(matching)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(prefix: &str) -> Vec<String> {
        let values = [
            "status",
            "use ",
            "use claude ",
            "use claude auto",
            "use claude 2",
            "use codex ",
        ];
        complete_words(prefix, values.map(CompletionItem::new))
            .unwrap_or_default()
            .into_iter()
            .map(|item| format!("{}={}", item.label.unwrap_or_default(), item.value))
            .collect()
    }

    #[test]
    fn offers_one_word_at_a_time() {
        assert_eq!(labels(""), ["status=status", "use=use "]);
        assert_eq!(labels("u"), ["use=use "]);
        assert_eq!(labels("use"), ["use=use "]);
        assert_eq!(labels("use "), ["claude=use claude ", "codex=use codex "]);
        assert_eq!(labels("use cl"), ["claude=use claude "]);
        assert_eq!(
            labels("use claude "),
            ["auto=use claude auto", "2=use claude 2"]
        );
        assert_eq!(labels(" sta"), ["status=status"]);
    }

    #[test]
    fn offers_nothing_after_the_last_word() {
        assert_eq!(labels("status "), Vec::<String>::new());
        assert_eq!(labels("use claude 2 "), Vec::<String>::new());
        assert_eq!(labels("zz"), Vec::<String>::new());
    }

    #[test]
    fn keeps_a_label() {
        let items = complete_words("", [CompletionItem::new("b1").label("b1 build")]);
        assert_eq!(items.unwrap()[0].label.as_deref(), Some("b1 build"));
    }
}
