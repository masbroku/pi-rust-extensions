//! `<agentDir>/ext/turn-stats.json`, then `<cwd>/.pi/ext/turn-stats.json`; project keys win.
//! `remote` holds the keys that differ in RPC and ACP clients.

use std::path::{Path, PathBuf};
use std::time::Duration;

use pi_ext_sdk::serde_json::{self, Map, Value};

pub const NAME: &str = "turn-stats";
pub const REMOTE: &str = "remote";
pub const DEFAULT_POPUP_SECONDS: u64 = 8;
pub const DEFAULT_STALL_MS: u64 = 500;
pub const MIN_STALL_MS: u64 = 100;

/// When a banner shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    Turns,
    Idle,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Line,
    Color,
    Compact,
    Words,
    Ascii,
}

/// Signs in place of the labels of a style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icons {
    None,
    Unicode,
    UnicodeShapes,
    UnicodeLight,
    Nerd,
    NerdOutline,
    NerdCode,
    Emoji,
    EmojiBold,
    EmojiFun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// `ui.notify`: a line in the chat, or a notice of the client.
    Chat,
    /// A line above the editor that goes away (TUI only).
    Popup,
    /// The status line of the footer.
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    H24,
    H12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Tps,
    Ttft,
    Time,
    In,
    Out,
    Cache,
    Stall,
    Rate,
    Cost,
    Model,
}

/// Which responses are timed chunk by chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    Models,
    All,
    Off,
}

/// The values of a choice: the variant, its name in the file, and its explanation.
pub type Choices<T, const N: usize> = [(T, &'static str, &'static str); N];

pub const SHOW: Choices<Show, 3> = [
    (Show::Turns, "turns", "After every turn, or every N turns"),
    (Show::Idle, "idle", "Once, when the agent is done"),
    (Show::Off, "off", "Never; the stats are still recorded"),
];
pub const STYLES: Choices<Style, 5> = [
    (Style::Line, "line", "TPS 42.5 tok/s · TTFT 1.2s"),
    (
        Style::Color,
        "color",
        "line in the colors of the theme (TUI)",
    ),
    (Style::Compact, "compact", "42.5 t/s  ⇥1.2s"),
    (
        Style::Words,
        "words",
        "42.5 tokens/s, first token after 1.2s",
    ),
    (Style::Ascii, "ascii", "TPS 42.5 tok/s | TTFT 1.2s"),
];
pub const ICONS: Choices<Icons, 10> = [
    (Icons::None, "none", "The labels of the style"),
    (Icons::Unicode, "unicode", "↯ 42.5 tok/s · ⇥ 1.2s"),
    (
        Icons::UnicodeShapes,
        "unicode-shapes",
        "◆ 42.5 tok/s · ◌ 1.2s",
    ),
    (
        Icons::UnicodeLight,
        "unicode-light",
        "» 42.5 tok/s · ⇢ 1.2s",
    ),
    (Icons::Nerd, "nerd", "Solid icons; needs a Nerd Font"),
    (
        Icons::NerdOutline,
        "nerd-outline",
        "Outlined icons; needs a Nerd Font",
    ),
    (
        Icons::NerdCode,
        "nerd-code",
        "The icons of VS Code; needs a Nerd Font",
    ),
    (Icons::Emoji, "emoji", "⚡ 42.5 tok/s · 🎬 1.2s"),
    (Icons::EmojiBold, "emoji-bold", "🔥 42.5 tok/s · 🚦 1.2s"),
    (Icons::EmojiFun, "emoji-fun", "🐇 42.5 tok/s · 🐣 1.2s"),
];
pub const PLACEMENTS: Choices<Placement, 3> = [
    (Placement::Chat, "chat", "A notification in the chat"),
    (
        Placement::Popup,
        "popup",
        "A line above the editor that goes away (TUI)",
    ),
    (Placement::Status, "status", "The status line"),
];
pub const MEASURE: Choices<Measure, 3> = [
    (Measure::Models, "models", "Responses of models"),
    (
        Measure::All,
        "all",
        "Also ACP agents; pi then sends the whole reply with each chunk",
    ),
    (
        Measure::Off,
        "off",
        "Nothing: no speed, first token, or stalls, and no work per chunk",
    ),
];
pub const CLOCKS: Choices<Clock, 2> =
    [(Clock::H24, "24h", "15:42"), (Clock::H12, "12h", "3:42 PM")];
pub const FIELDS: Choices<Field, 10> = [
    (Field::Tps, "tps", "Tokens per second"),
    (Field::Ttft, "ttft", "Time to first token"),
    (Field::Time, "time", "Total time, with tools"),
    (Field::In, "in", "Input tokens"),
    (Field::Out, "out", "Output tokens"),
    (Field::Cache, "cache", "Cache read and write tokens"),
    (Field::Stall, "stall", "Stall time and count"),
    (Field::Rate, "rate", "USD per million tokens"),
    (Field::Cost, "cost", "USD"),
    (Field::Model, "model", "Model id"),
];
pub const DEFAULT_FIELDS: [Field; 8] = [
    Field::Tps,
    Field::Ttft,
    Field::Time,
    Field::In,
    Field::Out,
    Field::Cache,
    Field::Stall,
    Field::Rate,
];

pub fn name_of<T: Copy + PartialEq, const N: usize>(
    choices: &Choices<T, N>,
    value: T,
) -> &'static str {
    let found = choices.iter().find(|(choice, _, _)| *choice == value);
    found.map_or("", |(_, name, _)| name)
}

fn parse<T: Copy, const N: usize>(choices: &Choices<T, N>, value: &Value) -> Option<T> {
    let name = value.as_str()?;
    let found = choices.iter().find(|(_, choice, _)| *choice == name);
    found.map(|(choice, _, _)| *choice)
}

/// How banners look and when they show, in one kind of client.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub show: Show,
    /// With [`Show::Turns`]: a banner after this many turns.
    pub every: u32,
    pub style: Style,
    pub icons: Icons,
    pub fields: Vec<Field>,
    pub placement: Placement,
    pub done: bool,
    pub timestamps: bool,
    pub clock: Clock,
    /// Show the last stats again after a resume or `/tree`.
    pub restore: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            show: Show::Turns,
            every: 1,
            style: Style::Line,
            icons: Icons::None,
            fields: DEFAULT_FIELDS.to_vec(),
            placement: Placement::Chat,
            done: true,
            timestamps: false,
            clock: Clock::H24,
            restore: true,
        }
    }
}

impl View {
    /// Replaces what `map` sets; a value that does not parse changes nothing.
    fn read(&mut self, map: &Map<String, Value>) {
        fn set<T>(slot: &mut T, value: Option<T>) {
            if let Some(value) = value {
                *slot = value;
            }
        }
        let get = |key: &str| map.get(key);
        let flag = |key: &str| get(key).and_then(Value::as_bool);
        set(&mut self.show, get("show").and_then(|v| parse(&SHOW, v)));
        let every = get("every").and_then(Value::as_u64).filter(|n| *n > 0);
        set(&mut self.every, every.map(|n| n.min(1_000) as u32));
        set(
            &mut self.style,
            get("style").and_then(|v| parse(&STYLES, v)),
        );
        set(&mut self.icons, get("icons").and_then(|v| parse(&ICONS, v)));
        let fields = get("fields").and_then(Value::as_array).map(|names| {
            let mut fields: Vec<Field> = Vec::new();
            for field in names.iter().filter_map(|name| parse(&FIELDS, name)) {
                if !fields.contains(&field) {
                    fields.push(field);
                }
            }
            fields
        });
        set(&mut self.fields, fields.filter(|fields| !fields.is_empty()));
        let placement = get("placement").and_then(|v| parse(&PLACEMENTS, v));
        set(&mut self.placement, placement);
        set(
            &mut self.clock,
            get("clock").and_then(|v| parse(&CLOCKS, v)),
        );
        set(&mut self.done, flag("done"));
        set(&mut self.timestamps, flag("timestamps"));
        set(&mut self.restore, flag("restore"));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub tui: View,
    pub remote: View,
    pub popup: Duration,
    /// A pause of at least this long is a stall.
    pub stall_after: Duration,
    pub measure: Measure,
}

impl Default for Config {
    fn default() -> Self {
        from_map(&Map::new())
    }
}

impl Config {
    pub fn view(&self, tui: bool) -> &View {
        if tui { &self.tui } else { &self.remote }
    }
}

pub fn from_map(map: &Map<String, Value>) -> Config {
    let mut tui = View::default();
    tui.read(map);
    // A client keeps each notice in its transcript, so one per run is enough by default. It also
    // has its own fonts, so the icons of the terminal may not show there.
    let mut remote = View {
        show: Show::Idle,
        icons: Icons::None,
        restore: false,
        ..tui.clone()
    };
    if let Some(keys) = map.get(REMOTE).and_then(Value::as_object) {
        remote.read(keys);
    }
    if remote.placement == Placement::Popup {
        remote.placement = Placement::Chat;
    }
    let number = |key: &str| map.get(key).and_then(Value::as_u64);
    let popup = number("popupSeconds").unwrap_or(DEFAULT_POPUP_SECONDS);
    let stall = number("stallMs").unwrap_or(DEFAULT_STALL_MS);
    Config {
        tui,
        remote,
        popup: Duration::from_secs(popup.clamp(1, 3_600)),
        stall_after: Duration::from_millis(stall.max(MIN_STALL_MS)),
        measure: map
            .get("measure")
            .and_then(|v| parse(&MEASURE, v))
            .unwrap_or(Measure::Models),
    }
}

pub fn global_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("ext").join(format!("{NAME}.json"))
}

pub fn load(agent_dir: &Path, cwd: &Path) -> Config {
    let mut merged = read(&global_path(agent_dir));
    for (key, value) in read(&pi_ext_sdk::paths::project_ext_config(cwd, NAME)) {
        match (merged.get_mut(&key), value) {
            (Some(Value::Object(global)), Value::Object(project)) if key == REMOTE => {
                global.extend(project);
            }
            (_, value) => {
                merged.insert(key, value);
            }
        }
    }
    from_map(&merged)
}

fn read(path: &Path) -> Map<String, Value> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Map::new();
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => {
            pi_ext_sdk::warn!("ignoring {}: not a JSON object", path.display());
            Map::new()
        }
    }
}

/// Sets `key` in the global file, under `remote` when `remote` is set, and keeps the other keys.
pub fn save(agent_dir: &Path, remote: bool, key: &str, value: Value) -> Result<(), String> {
    let path = global_path(agent_dir);
    let fail = |err: &dyn std::fmt::Display| format!("{}: {err}", path.display());
    let mut map = match std::fs::read_to_string(&path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(err) => return Err(fail(&err)),
        // A file with a typo keeps its text; the user can still repair it.
        Ok(text) => serde_json::from_str(&text).map_err(|err| fail(&err))?,
    };
    if remote {
        let keys = map.entry(REMOTE).or_insert_with(|| Map::new().into());
        if !keys.is_object() {
            *keys = Map::new().into();
        }
        keys[key] = value;
    } else {
        map.insert(key.to_owned(), value);
    }
    let text = serde_json::to_string_pretty(&map).map_err(|err| fail(&err))?;
    let dir = path.parent().unwrap_or(agent_dir);
    std::fs::create_dir_all(dir).map_err(|err| fail(&err))?;
    std::fs::write(&path, text + "\n").map_err(|err| fail(&err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pi_ext_sdk::serde_json::json;

    fn config(value: Value) -> Config {
        from_map(value.as_object().unwrap())
    }

    #[test]
    fn remote_clients_inherit_the_look_but_not_the_frequency() {
        let config = config(json!({
            "show": "turns", "every": 5, "style": "compact", "fields": ["rate", "tps", "rate", "x"],
            "placement": "popup", "timestamps": true, "clock": "12h", "icons": "nerd"
        }));
        assert_eq!((config.tui.show, config.tui.every), (Show::Turns, 5));
        assert_eq!(config.tui.fields, [Field::Rate, Field::Tps]);
        assert_eq!(config.tui.placement, Placement::Popup);
        let remote = &config.remote;
        assert_eq!((remote.show, remote.restore), (Show::Idle, false));
        assert_eq!((config.tui.icons, remote.icons), (Icons::Nerd, Icons::None));
        assert_eq!((remote.style, remote.clock), (Style::Compact, Clock::H12));
        assert_eq!(remote.placement, Placement::Chat, "popups need the TUI");
        assert!(remote.timestamps);
    }

    #[test]
    fn remote_keys_win_in_remote_clients() {
        let config = config(json!({
            "style": "color", "remote": { "show": "turns", "every": 3, "style": "ascii", "icons": "emoji", "done": false }
        }));
        assert_eq!(config.tui.style, Style::Color);
        assert_eq!(
            (config.tui.show, config.tui.every, config.tui.done),
            (Show::Turns, 1, true)
        );
        let remote = &config.remote;
        assert_eq!(
            (remote.show, remote.every, remote.done),
            (Show::Turns, 3, false)
        );
        assert_eq!((remote.style, remote.icons), (Style::Ascii, Icons::Emoji));
        assert_eq!(config.tui.icons, Icons::None);
    }

    #[test]
    fn the_project_file_changes_single_keys() {
        let dir = std::env::temp_dir().join(format!("pi-turn-stats-config-{}", std::process::id()));
        let (agent, work) = (dir.join("agent"), dir.join("work"));
        save(&agent, false, "style", json!("words")).unwrap();
        save(&agent, true, "show", json!("off")).unwrap();
        save(&agent, true, "every", json!(2)).unwrap();
        std::fs::create_dir_all(work.join(".pi/ext")).unwrap();
        let project = json!({ "every": 4, "remote": { "show": "turns" } });
        std::fs::write(work.join(".pi/ext/turn-stats.json"), project.to_string()).unwrap();
        let config = load(&agent, &work);
        assert_eq!((config.tui.style, config.tui.every), (Style::Words, 4));
        assert_eq!((config.remote.show, config.remote.every), (Show::Turns, 2));

        std::fs::write(global_path(&agent), "{ broken").unwrap();
        assert!(save(&agent, false, "style", json!("line")).is_err());
        assert_eq!(
            std::fs::read_to_string(global_path(&agent)).unwrap(),
            "{ broken"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
