//! `/turn-export`: writes session entries as JSONL that opens without the rest of the session.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use pi_ext_clock::{Zone, format_rfc3339, now_ms};
use pi_ext_sdk::CompletionItem;
use pi_ext_sdk::prelude::*;

use crate::config::NAME;
use crate::stats::ENTRY;

pub const COMMAND: &str = "turn-export";
pub const HELP: &str = "Export the turn stats of this session as JSONL";
pub const FULL: &str = "--full";
pub const FULL_HELP: &str = "All branches, not only the current one";

pub fn completions(prefix: &str) -> Option<Vec<CompletionItem>> {
    let word = prefix.rsplit(' ').next().unwrap_or(prefix);
    let before = &prefix[..prefix.len() - word.len()];
    let items: Vec<CompletionItem> = [(FULL, FULL_HELP), (ENTRY, "Only the turn stats")]
        .into_iter()
        .filter(|(value, _)| value.starts_with(word) && !before.contains(value))
        .map(|(value, help)| {
            CompletionItem::new(format!("{before}{value}"))
                .label(value)
                .description(help)
        })
        .collect();
    (!items.is_empty()).then_some(items)
}

pub async fn run(args: &str, ctx: &CommandCtx) -> Result<()> {
    let host = ctx.host();
    let (flags, types): (Vec<&str>, Vec<&str>) = args
        .split_whitespace()
        .partition(|arg| arg.starts_with('-'));
    if let Some(flag) = flags.iter().find(|flag| **flag != FULL) {
        return host
            .notify_warning(format!(
                "Unknown option {flag}. {FULL} exports all branches."
            ))
            .await;
    }
    if types.len() > 1 {
        return host.notify_warning("Name one entry type.").await;
    }
    let (full, kind) = (!flags.is_empty(), types.first().copied());
    let entries = if full {
        host.entries().await?
    } else {
        host.branch(None).await?
    };
    let picked = select(&entries, kind);
    if !picked.iter().any(|entry| !is_structure(entry)) {
        let what = kind.map_or("stats".into(), |kind| format!("{kind} entries"));
        let place = if full { "session" } else { "branch" };
        return host
            .notify_warning(format!("This {place} has no {what} to export."))
            .await;
    }
    let session = ctx.snapshot().session_id.clone().unwrap_or_default();
    let path = directory().join(file_name(full, kind, &session));
    match write(&path, &picked) {
        Ok(()) => {
            let count = picked.len();
            host.notify_info(format!("Exported {count} entries to {}", path.display()))
                .await
        }
        Err(err) => {
            host.notify_error(format!("Could not write {}: {err}", path.display()))
                .await
        }
    }
}

/// Entries that show how the session branched; every export has them.
fn is_structure(entry: &Value) -> bool {
    matches!(
        entry["type"].as_str(),
        Some("model_change" | "branch_summary")
    )
}

/// The entries of `kind` (a `customType` or an entry type), or all custom entries, and the
/// structure. Each parent is the closest ancestor in the export.
fn select(entries: &[Value], kind: Option<&str>) -> Vec<Value> {
    let id = |entry: &Value| entry["id"].as_str().map(str::to_owned);
    // A late bill writes the stats of a turn again; the last entry counts.
    let turn = |entry: &Value| {
        let stats = entry["customType"] == ENTRY;
        stats.then(|| entry["data"]["timestamp"].as_i64()).flatten()
    };
    let latest: HashMap<i64, usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| Some((turn(entry)?, index)))
        .collect();
    let wanted = |index: usize, entry: &Value| {
        let named = match kind {
            Some(kind) => entry["customType"] == kind || entry["type"] == kind,
            None => entry["type"] == "custom",
        };
        let current = turn(entry).is_none_or(|turn| latest[&turn] == index);
        (named && current) || is_structure(entry)
    };
    let picked: Vec<&Value> = entries
        .iter()
        .enumerate()
        .filter(|(index, entry)| wanted(*index, entry))
        .map(|(_, entry)| entry)
        .collect();
    let kept: HashSet<String> = picked.iter().filter_map(|entry| id(entry)).collect();
    let parents: HashMap<&str, &str> = entries
        .iter()
        .filter_map(|entry| Some((entry["id"].as_str()?, entry["parentId"].as_str()?)))
        .collect();
    picked
        .into_iter()
        .map(|entry| {
            let mut parent = entry["parentId"].as_str();
            // The bound ends a walk through a damaged file that loops.
            for _ in 0..entries.len() {
                match parent {
                    Some(id) if !kept.contains(id) => parent = parents.get(id).copied(),
                    _ => break,
                }
            }
            let parent = parent.filter(|id| kept.contains(*id));
            let mut entry = entry.clone();
            entry["parentId"] = json!(parent);
            entry
        })
        .collect()
}

fn directory() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| pi_ext_sdk::paths::home_dir().join(".cache"));
    cache.join(format!("pi-{NAME}"))
}

fn file_name(full: bool, kind: Option<&str>, session: &str) -> String {
    let mut name = format!("{NAME}-{}", if full { "full" } else { "branch" });
    let safe = |text: &str| -> String {
        let keep = |c: char| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        };
        text.chars().map(keep).collect()
    };
    let time = format_rfc3339(now_ms(), &Zone::utc());
    // UUIDv7 ids of one day start alike, so the end tells sessions apart.
    let session = session.rsplit('-').next().unwrap_or(session);
    for part in [kind.unwrap_or_default(), session, &time] {
        if !part.is_empty() {
            name.push('-');
            name.push_str(&safe(part));
        }
    }
    name + ".jsonl"
}

/// Only the user can read the file: an export can hold messages.
fn write(path: &Path, entries: &[Value]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = std::io::BufWriter::new(options.open(path)?);
    for entry in entries {
        writeln!(file, "{entry}")?;
    }
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, parent: Option<&str>, kind: &str, custom: Option<&str>) -> Value {
        let mut entry = json!({ "type": kind, "id": id, "parentId": parent });
        if let Some(custom) = custom {
            entry["customType"] = json!(custom);
            entry["data"] = json!({ "tps": 1.0 });
        }
        entry
    }

    fn session() -> Vec<Value> {
        vec![
            entry("m", None, "model_change", None),
            entry("u1", Some("m"), "message", None),
            entry("a1", Some("u1"), "message", None),
            entry("t1", Some("a1"), "custom", Some("tps")),
            entry("u2", Some("t1"), "message", None),
            entry("a2", Some("u2"), "message", None),
            entry("r2", Some("a2"), "custom", Some("recap")),
            entry("t2", Some("r2"), "custom", Some("tps")),
            // Another branch from the first answer.
            entry("u3", Some("a1"), "message", None),
            entry("t3", Some("u3"), "custom", Some("tps")),
        ]
    }

    fn tree(entries: &[Value]) -> Vec<(&str, Option<&str>)> {
        entries
            .iter()
            .map(|entry| (entry["id"].as_str().unwrap(), entry["parentId"].as_str()))
            .collect()
    }

    #[test]
    fn exports_are_trees_of_their_own() {
        assert_eq!(
            tree(&select(&session(), None)),
            [
                ("m", None),
                ("t1", Some("m")),
                ("r2", Some("t1")),
                ("t2", Some("r2")),
                ("t3", Some("m"))
            ]
        );
        assert_eq!(
            tree(&select(&session(), Some("tps"))),
            [
                ("m", None),
                ("t1", Some("m")),
                ("t2", Some("t1")),
                ("t3", Some("m"))
            ]
        );
        let messages = select(&session(), Some("message"));
        assert_eq!(messages.len(), 6);
        assert_eq!(tree(&messages)[3], ("u2", Some("a1")));
    }

    #[test]
    fn a_revised_turn_is_exported_once() {
        let mut entries = session();
        for (index, turn) in [(3, 5), (7, 5), (9, 6)] {
            entries[index]["data"]["timestamp"] = json!(turn);
        }
        assert_eq!(
            tree(&select(&entries, Some("tps"))),
            [("m", None), ("t2", Some("m")), ("t3", Some("m"))]
        );
    }

    #[test]
    fn a_loop_in_a_damaged_file_ends() {
        let mut entries = session();
        entries[1]["parentId"] = json!("a1");
        entries.remove(0);
        assert_eq!(tree(&select(&entries, Some("tps")))[0], ("t1", None));
    }

    #[test]
    fn file_names_are_safe() {
        let name = file_name(true, Some("../x y"), "01a2b8ce-e93d-7042-b8e9-461e26f492e1");
        assert!(
            name.starts_with("turn-stats-full----x-y-461e26f492e1-20"),
            "{name}"
        );
        assert!(name.ends_with("Z.jsonl"));
        assert!(!name.contains(['/', ':']));
        assert!(file_name(false, None, "").starts_with("turn-stats-branch-20"));
    }

    #[test]
    fn completes_each_word_once() {
        let values = |prefix: &str| -> Vec<String> {
            let items = completions(prefix).unwrap_or_default();
            items.into_iter().map(|item| item.value).collect()
        };
        assert_eq!(values(""), ["--full", "tps"]);
        assert_eq!(values("tps --"), ["tps --full"]);
        assert_eq!(values("--full "), ["--full tps"]);
        assert!(values("other").is_empty());
    }
}
