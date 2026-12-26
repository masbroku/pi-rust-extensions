use pi_ext_sdk::prelude::*;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::LazyLock;

pub const FILE: &str = "zentui.json";
// The package's mergeConfig({}), icon sets and preset patches, not user preferences.
pub static DEFAULTS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("defaults.json")).expect("invalid bundled Zentui defaults")
});

pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

pub fn overlay(base: &mut Value, patch: &Value) {
    if let Some(map) = patch.as_object() {
        if !base.is_object() {
            *base = json!({});
        }
        for (key, value) in map {
            overlay(&mut base[key], value);
        }
    } else {
        *base = patch.clone();
    }
}

// Keep invalid leaves from replacing known defaults. Optional maps (colors and
// aliases, for instance) are checked at the point of use.
fn merge(base: &mut Value, patch: &Value) {
    match (&mut *base, patch) {
        (Value::Object(target), Value::Object(source)) => {
            for (key, value) in source {
                if let Some(field) = target.get_mut(key) {
                    merge(field, value);
                } else {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        (v, p) if std::mem::discriminant(v) == std::mem::discriminant(p) => *v = p.clone(),
        _ => {}
    }
}

fn nerd() -> bool {
    let var = |key| env::var(key).unwrap_or_default();
    match var("ZENTUI_NERD_FONTS").as_str() {
        "1" => true,
        "0" => false,
        _ => {
            matches!(
                var("TERM_PROGRAM").to_lowercase().as_str(),
                "iterm.app" | "wezterm" | "ghostty"
            ) || !var("KITTY_WINDOW_ID").trim().is_empty()
                || !var("ALACRITTY_SOCKET").trim().is_empty()
        }
    }
}

fn icons(raw: &Value) -> Value {
    let ascii = match text(&raw["mode"]) {
        "nerd" => false,
        "ascii" => true,
        _ => !nerd(),
    };
    let mut icons = DEFAULTS[if ascii { "ascii" } else { "nerd" }].clone();
    icons["mode"] = json!("auto");
    icons["os"] = json!(match (ascii, env::consts::OS) {
        (true, "macos") => "mac",
        (false, "macos") => "",
        (true, "windows") => "win",
        (false, "windows") => "",
        (true, os) => os,
        _ => "",
    });
    merge(&mut icons, raw);
    icons["ascii"] = json!(ascii);
    icons
}

fn legacy(config: &mut Value, raw: &Value) {
    let features = &raw["features"];
    let editor = &mut config["editor"];
    merge(&mut editor["enabled"], &features["editor"]);
    merge(
        &mut editor["viewportIndicators"],
        &features["viewportIndicators"],
    );
    merge(
        &mut editor["borderColorMode"],
        &raw["editorBorderColorMode"],
    );
    let polished = &raw["components"]["editor"]["styles"]["polished"];
    if polished["copyFriendly"]
        .as_bool()
        .unwrap_or(features["copyFriendly"] == true)
    {
        editor["style"] = json!("opencode-copy-friendly");
    }
    for style in ["opencode", "opencode-copy-friendly"] {
        let format = &mut editor["styles"][style]["metadataFormat"];
        merge(format, &raw["editorMetadataFormat"]);
        merge(format, &polished["metadataFormat"]);
    }
    if features["copyFriendly"] == true {
        config["userMessages"]["style"] = json!("framed-copy-friendly");
    }
    merge(&mut config["userMessages"]["enabled"], &features["editor"]);
    for owner in ["editor", "footer"] {
        merge(&mut config[owner]["modelLabel"], &raw["editorModelLabel"]);
    }
    for owner in ["editor", "userMessages", "footer"] {
        let key = if owner == "footer" { "starship" } else { owner };
        merge(&mut config[owner]["colorSource"], &raw["colorSources"][key]);
    }
    if !raw["components"]["footer"]["enabled"]
        .as_bool()
        .unwrap_or(features["statusLine"] != false)
    {
        config["footer"]["style"] = json!("native");
    }
    let star = &mut config["footer"]["styles"]["starship"];
    for (field, key) in [
        ("format", "footerFormat"),
        ("segments", "footerSegments"),
        ("responsive", "responsiveFooter"),
        ("compactFormat", "compactFooterFormat"),
        ("compactMaxLines", "compactFooterMaxLines"),
    ] {
        merge(&mut star[field], &raw[key]);
    }
    for key in [
        "pathDisplay",
        "separator",
        "contextStyle",
        "contextThresholds",
        "gitBranch",
        "gitCommit",
        "gitMetrics",
        "extensionStatuses",
    ] {
        merge(&mut star[key], &raw[key]);
    }
}

#[derive(Clone)]
pub struct Config {
    pub components: Value,
    pub icons: Value,
    pub colors: Value,
    pub refresh_ms: u64,
}

impl Config {
    pub fn new(raw: &Value) -> Self {
        let mut components = DEFAULTS["components"].clone();
        let local = &raw["components"];
        legacy(&mut components, raw);
        let tool_style = text(&local["toolDisplay"]["style"]);
        merge(
            &mut components["toolDisplay"],
            &DEFAULTS["toolPresets"][tool_style],
        );
        merge(&mut components, local);
        for owner in ["editor", "userMessages", "footer", "toolDisplay"] {
            let component = &mut components[owner];
            let style = text(&component["style"]);
            let valid = match owner {
                "footer" => matches!(style, "native" | "starship" | "hidden"),
                "toolDisplay" => matches!(style, "native" | "opencode" | "balanced" | "verbose"),
                _ => {
                    component["styles"][style].is_object()
                        && DEFAULTS["components"][owner]["styles"][style].is_object()
                }
            };
            if !valid {
                component["style"] = DEFAULTS["components"][owner]["style"].clone();
            }
        }
        let editor = &mut components["editor"];
        let style = text(&local["editor"]["style"]);
        if style == "polished-copy-friendly"
            || (matches!(style, "polished" | "")
                && editor["styles"]["polished"]["copyFriendly"] == true)
        {
            editor["style"] = json!("opencode-copy-friendly");
        }
        if components["userMessages"]["style"] == "framed"
            && components["userMessages"]["styles"]["framed"]["copyFriendly"] == true
        {
            components["userMessages"]["style"] = json!("framed-copy-friendly");
        }
        let star = &mut components["footer"]["styles"]["starship"];
        let source = &local["footer"]["styles"]["starship"];
        if source["compactMaxLines"] == "unlimited"
            || (source["compactMaxLines"].is_null() && raw["compactFooterMaxLines"] == "unlimited")
        {
            star["compactMaxLines"] = json!("unlimited");
        }
        if let Some(n) = source["gitBranch"]["maxLength"]
            .as_u64()
            .or_else(|| {
                raw["gitBranch"]["maxLength"]
                    .as_u64()
                    .filter(|_| source["gitBranch"]["maxLength"].is_null())
            })
            .filter(|n| *n > 0)
        {
            star["gitBranch"]["maxLength"] = json!(n);
        }
        let mut colors = DEFAULTS["colors"].clone();
        merge(&mut colors, &raw["colors"]);
        let refresh_ms = raw["projectRefreshIntervalMs"].as_u64().unwrap_or(30_000);
        Self {
            components,
            colors,
            icons: icons(&raw["icons"]),
            refresh_ms: if refresh_ms == 0 {
                0
            } else {
                refresh_ms.max(5000)
            },
        }
    }

    pub fn star(&self) -> &Value {
        &self.components["footer"]["styles"]["starship"]
    }
    pub fn footer_style(&self) -> &str {
        text(&self.components["footer"]["style"])
    }
    pub fn working(&self) -> &Value {
        &self.components["workingLine"]
    }
    pub fn tools(&self) -> &Value {
        &self.components["toolDisplay"]
    }
}

pub fn read(dir: &Path) -> Result<Value> {
    let data = match fs::read(dir.join(FILE)) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(e.into()),
    };
    let raw: Value = serde_json::from_slice(&data)?;
    if !raw.is_object() {
        return Err(Error::msg("zentui.json must contain a JSON object"));
    }
    Ok(raw)
}

pub fn load(dir: &Path) -> Config {
    match read(dir) {
        Ok(raw) => Config::new(&raw),
        Err(e) => {
            pi_ext_sdk::warn!("zentui: {}: {e}; using defaults", dir.join(FILE).display());
            Config::new(&Value::Null)
        }
    }
}

pub fn save(dir: &Path, raw: &Value) -> Result<()> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".zentui.{}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = (|| -> Result<()> {
        serde_json::to_writer_pretty(&mut file, raw)?;
        writeln!(file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, dir.join(FILE))?;
        Ok(())
    })();
    if result.is_err()
        && let Err(error) = fs::remove_file(temp)
    {
        pi_ext_sdk::warn!("zentui: could not remove temporary settings: {error}");
    }
    result
}
