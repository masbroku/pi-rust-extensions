use pi_ext_sdk::style::strip;

fn control(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(crate) fn plain(text: String) -> String {
    if text.chars().any(control) {
        clean(&text)
    } else {
        text
    }
}

/// Extension text is not trusted terminal markup.
pub(crate) fn clean(text: &str) -> String {
    strip(text)
        .chars()
        .take(160)
        .map(|c| if control(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
