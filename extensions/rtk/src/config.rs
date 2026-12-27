use std::io::{self, ErrorKind};
use std::path::Path;

use pi_ext_tool_results::store::write_atomic;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const FILE: &str = "ext/rtk.json";
pub const LEGACY: &str = "extensions/pi-rtk-optimizer/config.json";

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Rewrite,
    Suggest,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub enabled: bool,
    pub mode: Mode,
    pub guard_when_rtk_missing: bool,
    pub show_rewrite_notifications: bool,
    pub output_compaction: Compaction,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: Mode::Rewrite,
            guard_when_rtk_missing: true,
            show_rewrite_notifications: true,
            output_compaction: Compaction::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Read {
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Truncate {
    pub enabled: bool,
    pub max_chars: usize,
}

impl Default for Truncate {
    fn default() -> Self {
        Self {
            enabled: true,
            max_chars: 20_000,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SmartTruncate {
    pub enabled: bool,
    pub max_lines: usize,
}

impl Default for SmartTruncate {
    fn default() -> Self {
        Self {
            enabled: false,
            max_lines: 220,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    None,
    Minimal,
    Aggressive,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Compaction {
    pub enabled: bool,
    pub strip_ansi: bool,
    pub aggregate_test_output: bool,
    pub filter_build_output: bool,
    pub compact_git_output: bool,
    pub aggregate_linter_output: bool,
    pub group_search_output: bool,
    pub track_savings: bool,
    pub truncate: Truncate,
    pub read_compaction: Read,
    pub smart_truncate: SmartTruncate,
    pub source_code_filtering_enabled: bool,
    pub source_code_filtering: Filter,
    pub preserve_exact_skill_reads: bool,
}

impl Default for Compaction {
    fn default() -> Self {
        Self {
            enabled: true,
            strip_ansi: true,
            aggregate_test_output: true,
            filter_build_output: true,
            compact_git_output: true,
            aggregate_linter_output: true,
            group_search_output: true,
            track_savings: true,
            truncate: Truncate::default(),
            read_compaction: Read::default(),
            smart_truncate: SmartTruncate::default(),
            source_code_filtering_enabled: false,
            source_code_filtering: Filter::None,
            preserve_exact_skill_reads: true,
        }
    }
}

fn document(dir: &Path) -> io::Result<(Value, &'static str)> {
    for file in [FILE, LEGACY] {
        let path = dir.join(file);
        match std::fs::read(&path) {
            Ok(bytes) => {
                let value = serde_json::from_slice(&bytes).map_err(|err| {
                    io::Error::new(ErrorKind::InvalidData, format!("{}: {err}", path.display()))
                })?;
                return Ok((value, file));
            }
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
    }
    Ok((json!({}), FILE))
}

fn parse(value: &Value) -> io::Result<Config> {
    if !value.is_object() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "expected a settings object",
        ));
    }
    let config = Config::deserialize(value).map_err(io::Error::other)?;
    let output = config.output_compaction;
    if !(1000..=200_000).contains(&output.truncate.max_chars)
        || !(40..=4000).contains(&output.smart_truncate.max_lines)
    {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "expected maxChars 1000–200000 and maxLines 40–4000",
        ));
    }
    Ok(config)
}

pub fn load(dir: &Path) -> io::Result<(Config, &'static str)> {
    let (value, source) = document(dir)?;
    Ok((parse(&value)?, source))
}

/// Re-read before changing one key so a settings panel edit or an unknown key survives.
pub fn save(dir: &Path, change: Option<(&str, Value)>) -> io::Result<Config> {
    let doc = if let Some((key, value)) = change {
        let (mut doc, _) = document(dir)?;
        parse(&doc)?;
        let mut target = &mut doc;
        for part in key.split('.') {
            if !target.is_null() && !target.is_object() {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!("invalid setting: {key}"),
                ));
            }
            target = &mut target[part];
        }
        *target = value;
        doc
    } else {
        json!({})
    };
    let config = parse(&doc)?;
    let mut bytes = serde_json::to_vec_pretty(&doc)?;
    bytes.push(b'\n');
    write_atomic(&dir.join(FILE), &bytes)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn imports_once_without_writing_the_npm_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(load(dir).unwrap(), (Config::default(), FILE));
        let legacy =
            r#"{"mode":"suggest","future":7,"outputCompaction":{"truncate":{"maxChars":1500}}}"#;
        write_atomic(&dir.join(LEGACY), legacy.as_bytes()).unwrap();
        let (config, path) = load(dir).unwrap();
        assert_eq!(path, LEGACY);
        assert_eq!(config.mode, Mode::Suggest);
        assert!(config.output_compaction.truncate.enabled);
        let updated = save(
            dir,
            Some(("outputCompaction.readCompaction.enabled", json!(true))),
        )
        .unwrap();
        assert!(updated.output_compaction.read_compaction.enabled);
        assert_eq!(updated.output_compaction.truncate.max_chars, 1500);
        assert_eq!(document(dir).unwrap().0["future"], 7);
        assert_eq!(fs::read_to_string(dir.join(LEGACY)).unwrap(), legacy);
        assert_eq!(save(dir, None).unwrap(), Config::default());
        assert_eq!(load(dir).unwrap(), (Config::default(), FILE));
    }

    #[test]
    fn invalid_settings_never_fall_back_to_rewrite() {
        let tmp = tempfile::tempdir().unwrap();
        for bad in [
            "{",
            r#"{"mode":"unknown"}"#,
            r#"{"outputCompaction":{"truncate":{"maxChars":8}}}"#,
        ] {
            write_atomic(&tmp.path().join(FILE), bad.as_bytes()).unwrap();
            assert!(load(tmp.path()).is_err());
            assert!(save(tmp.path(), Some(("enabled", json!(true)))).is_err());
        }
    }
}
