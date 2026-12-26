//! The pages of the daemon extension: the agents view and the daemon settings, each in a terminal
//! (`pi agents`, `pi daemon`) and as a panel in pi.

pub mod agents;
mod field;
mod link;
mod paint;
pub mod panel;
pub mod settings;
pub mod terminal;

use pi_ext_sdk::Key;

use paint::Paint;

/// What the terminal and the panel need from a page.
pub(crate) trait View {
    type End;
    type Update;

    fn lines(&mut self, paint: &dyn Paint, width: usize, height: usize) -> Vec<String>;
    /// Handles a key; `Some` ends the page.
    async fn key(&mut self, key: Key) -> Option<Self::End>;
    /// Waits for the next update without consuming it on cancellation.
    async fn next_event(&mut self) -> Self::Update;
    async fn on_event(&mut self, event: Self::Update);
    /// Called while the page animates, and once a second otherwise.
    async fn tick(&mut self);
    fn animating(&self) -> bool;
}

/// Names of [`Key::Unknown`] for the keys that the SDK reports as Enter.
pub(crate) const NEWLINE: &str = "newline";
pub(crate) const OPEN: &str = "ctrl+enter";

/// The key of raw terminal input. Shift+Enter, Alt+Enter, and Ctrl+J are [`NEWLINE`], Ctrl+Enter
/// is [`OPEN`], and a bracketed paste is text.
pub(crate) fn key_of(raw: &str) -> Key {
    if let Some(paste) = raw.strip_prefix("\x1b[200~") {
        return Key::Text(paste.strip_suffix("\x1b[201~").unwrap_or(paste).to_owned());
    }
    match raw {
        "\n" | "\x1b\r" | "\x1b\n" | "\x1b[13;2u" | "\x1b[13;3u" | "\x1b[106;5u"
        | "\x1b[27;2;13~" => Key::Unknown(NEWLINE.into()),
        "\x1b[13;5u" | "\x1b[27;5;13~" => Key::Unknown(OPEN.into()),
        "\x1b[27;5;99~" => Key::Ctrl('c'),
        "\x1b[27;5;100~" => Key::Ctrl('d'),
        _ => Key::parse(raw),
    }
}
