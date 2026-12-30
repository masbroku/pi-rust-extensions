//! Extensions from other repositories. `external/<name>` is a git submodule, so the commit in
//! this repository is the pin. The version comes from the pinned `Cargo.toml`.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{git, read, root};

#[cfg(test)]
mod tests;

const DIR: &str = "external/";

/// Release targets with their runner. Linux builds use cargo-zigbuild, as in `release.yml`.
const TARGETS: [(&str, &str, bool); 5] = [
    ("aarch64-apple-darwin", "macos-latest", false),
    ("x86_64-apple-darwin", "macos-latest", false),
    ("x86_64-unknown-linux-musl", "ubuntu-latest", true),
    ("aarch64-unknown-linux-musl", "ubuntu-latest", true),
    ("x86_64-pc-windows-msvc", "windows-latest", false),
];

/// A `marketplace.json` entry with `"external": true`.
#[derive(Clone, Debug, Deserialize)]
struct Entry {
    name: String,
    binary: String,
    #[serde(default)]
    args: Vec<String>,
    platforms: Option<Vec<String>>,
}

/// The settings of one submodule in `.gitmodules`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Module {
    url: String,
    update: String,
}

/// The crate that has the binary target of an extension.
#[derive(Clone, Debug, PartialEq)]
struct Crate {
    package: String,
    version: String,
}

/// An external extension at its pinned commit. The release workflow and `marketplace-index` read it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct External {
    name: String,
    binary: String,
    args: Vec<String>,
    package: String,
    version: String,
    repository: String,
    commit: String,
    platforms: Vec<String>,
}

/// Every external extension, after checks of the submodules and their crates.
pub fn externals() -> Result<Vec<External>, String> {
    let pins = parse_pins(&git(&["ls-files", "--stage", "--", DIR])?);
    let modules = if root().join(".gitmodules").exists() {
        let args = ["config", "--file", ".gitmodules", "--list"];
        parse_modules(&git(&args)?)
    } else {
        BTreeMap::new()
    };
    resolve(
        &entries(&read("marketplace.json")?)?,
        &pins,
        &modules,
        inspect,
    )
}

/// The build matrix of the release workflow: one job for each extension and target.
pub fn builds(externals: &[External]) -> Value {
    let jobs = externals.iter().flat_map(|external| {
        let targets = TARGETS.into_iter();
        targets
            .filter(|(target, ..)| external.platforms.iter().any(|platform| platform == target))
            .map(|(target, os, zig)| {
                json!({ "name": external.name, "target": target, "os": os, "zig": zig })
            })
    });
    Value::Array(jobs.collect())
}

fn entries(catalog: &str) -> Result<Vec<Entry>, String> {
    let catalog: Value =
        serde_json::from_str(catalog).map_err(|error| format!("marketplace.json: {error}"))?;
    let entries = catalog["extensions"].as_array().into_iter().flatten();
    entries
        .filter(|entry| entry["external"] == true)
        .map(|entry| {
            serde_json::from_value(entry.clone())
                .map_err(|error| format!("marketplace.json: {}: {error}", entry["name"]))
        })
        .collect()
}

/// `<mode> <commit> <stage>\t<path>` lines of `git ls-files --stage`; submodules have mode 160000.
fn parse_pins(listing: &str) -> BTreeMap<String, String> {
    let pins = listing.lines().filter_map(|line| {
        let (info, path) = line.split_once('\t')?;
        let mut info = info.split(' ');
        let (mode, commit) = (info.next()?, info.next()?);
        (mode == "160000").then(|| (path.to_string(), commit.to_string()))
    });
    pins.collect()
}

/// `submodule.<name>.<key>=<value>` lines of `git config --list`, by submodule path.
fn parse_modules(listing: &str) -> BTreeMap<String, Module> {
    let mut sections: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    for line in listing.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some((name, field)) = key
            .strip_prefix("submodule.")
            .and_then(|key| key.rsplit_once('.'))
        else {
            continue;
        };
        sections.entry(name).or_default().insert(field, value);
    }
    let modules = sections.into_values().filter_map(|fields| {
        let text = |key: &str| {
            fields
                .get(key)
                .map(|value| value.to_string())
                .unwrap_or_default()
        };
        let module = Module {
            url: text("url"),
            update: text("update"),
        };
        Some((fields.get("path")?.to_string(), module))
    });
    modules.collect()
}

fn resolve(
    entries: &[Entry],
    pins: &BTreeMap<String, String>,
    modules: &BTreeMap<String, Module>,
    inspect: impl Fn(&str, &str, &str) -> Result<Crate, String>,
) -> Result<Vec<External>, String> {
    let listed = |path: &str| {
        entries
            .iter()
            .any(|entry| path == format!("{DIR}{}", entry.name))
    };
    if let Some(path) = pins.keys().find(|path| !listed(path)) {
        return Err(format!(
            "{path}: marketplace.json has no external entry with this name"
        ));
    }
    let resolved = entries.iter().map(|entry| {
        let path = format!("{DIR}{}", entry.name);
        let commit = pins.get(&path).ok_or(format!("{path} is not a submodule"))?;
        let module = modules.get(&path).ok_or(format!("{path} is not in .gitmodules"))?;
        if !module.url.starts_with("https://") {
            return Err(format!("{path}: the submodule URL must start with https://"));
        }
        if module.update != "none" {
            return Err(format!(
                "{path}: set `update = none` in .gitmodules, or cargo clones it for every crate that uses pi-ext-sdk"
            ));
        }
        let platforms = entry.platforms.clone();
        let found = inspect(&path, commit, &entry.binary)?;
        Ok(External {
            name: entry.name.clone(),
            binary: entry.binary.clone(),
            args: entry.args.clone(),
            package: found.package,
            version: found.version,
            repository: module.url.trim_end_matches('/').trim_end_matches(".git").to_string(),
            commit: commit.clone(),
            platforms: platforms.unwrap_or_else(|| TARGETS.map(|(target, ..)| target.to_string()).to_vec()),
        })
    });
    resolved.collect()
}

fn inspect(path: &str, commit: &str, binary: &str) -> Result<Crate, String> {
    let dir = root().join(path);
    let checked_out = dir
        .join(".git")
        .exists()
        .then(|| git(&["-C", path, "rev-parse", "HEAD"]));
    if checked_out.transpose()?.as_deref().map(str::trim) != Some(commit) {
        return Err(format!(
            "{path} is not checked out at its pin {commit}. To move the pin, run `git add {path}`. To check out the pin, run `git submodule update --init --checkout -- {path}`"
        ));
    }
    if !dir.join("Cargo.lock").exists() {
        return Err(format!("{path} has no Cargo.lock"));
    }
    if !has_license(&dir)? {
        return Err(format!("{path} has no LICENSE or COPYING file"));
    }
    // Runs in the repository root, so the submodule's toolchain file and Cargo config do not apply.
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(dir.join("Cargo.toml"))
        .current_dir(root())
        .output()
        .map_err(|error| format!("cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{path}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let metadata: Value =
        serde_json::from_slice(&output.stdout).map_err(|error| format!("{path}: {error}"))?;
    find_binary(&metadata, binary).ok_or(format!("{path} has no binary target named {binary}"))
}

fn has_license(dir: &Path) -> Result<bool, String> {
    let files = std::fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut names = files
        .flatten()
        .map(|file| file.file_name().to_string_lossy().to_uppercase());
    Ok(names.any(|name| name.starts_with("LICENSE") || name.starts_with("COPYING")))
}

fn find_binary(metadata: &Value, binary: &str) -> Option<Crate> {
    let is_binary = |target: &Value| {
        let kinds = target["kind"].as_array();
        target["name"] == binary
            && kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
    };
    let package = metadata["packages"].as_array()?.iter().find(|package| {
        package["targets"]
            .as_array()
            .is_some_and(|targets| targets.iter().any(is_binary))
    })?;
    Some(Crate {
        package: package["name"].as_str()?.to_string(),
        version: package["version"].as_str()?.to_string(),
    })
}
