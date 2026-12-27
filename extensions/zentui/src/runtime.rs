use crate::paint::plain;
use crate::project::Project;
use pi_ext_sdk::prelude::*;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

impl Project {
    pub(super) async fn runtime(&mut self, cwd: &Path, ascii: bool) {
        for (files, bin, label, icon, style) in [
            ("bun.lock bun.lockb", "bun", "bun", "", "bold red"),
            (
                "deno.json deno.lock deno.jsonc",
                "deno",
                "deno",
                "",
                "bold green",
            ),
            (
                "package.json .nvmrc .node-version",
                "node",
                "node",
                "",
                "bold green",
            ),
            (
                "requirements.txt .python-version pyproject.toml Pipfile setup.py setup.cfg",
                "python3",
                "py",
                "",
                "yellow bold",
            ),
            ("go.mod", "go", "go", "", "bold cyan"),
            ("Cargo.toml", "rustc", "rs", "󱘗", "bold red"),
            ("Gemfile .ruby-version", "ruby", "rb", "", "bold red"),
            ("composer.json", "php", "php", "", "bold purple"),
        ] {
            if files.split_whitespace().any(|f| cwd.join(f).is_file()) {
                self.runtime = if ascii { label } else { icon }.into();
                self.runtime_style = style.into();
                let stdout = probe(
                    cwd,
                    bin,
                    &[if bin == "go" { "version" } else { "--version" }],
                )
                .await;
                if let Some(v) = stdout
                    .split_whitespace()
                    .map(|s| s.trim_start_matches("go").trim_start_matches('v'))
                    .find(|s| s.as_bytes().first().is_some_and(u8::is_ascii_digit))
                {
                    self.runtime.push_str(&format!(" v{}", plain(v)));
                }
                break;
            }
        }
    }
}

pub(super) async fn probe(cwd: &Path, bin: &str, args: &[&str]) -> String {
    let result = async {
        let mut child = Command::new(bin)
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut bytes = Vec::new();
        const MAX_BYTES: u64 = 1024 * 1024;
        child
            .stdout
            .take()
            .expect("piped stdout")
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .await?;
        // Never report a partial Git status or diff as the project total.
        if bytes.len() as u64 > MAX_BYTES || !child.wait().await?.success() {
            return Ok::<_, std::io::Error>(String::new());
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    match tokio::time::timeout(Duration::from_secs(2), result).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => {
            pi_ext_sdk::warn!("zentui: {bin} probe timed out");
            String::new()
        }
        Ok(Err(error)) => {
            pi_ext_sdk::warn!("zentui: {bin}: {error}");
            String::new()
        }
    }
}

pub(super) async fn package(cwd: &Path) -> String {
    for filename in [
        "package.json",
        "Cargo.toml",
        "pyproject.toml",
        "composer.json",
    ] {
        let path = cwd.join(filename);
        if !path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() < 1024 * 1024)
        {
            continue;
        }
        let Ok(data) = tokio::fs::read_to_string(&path).await else {
            continue;
        };
        if filename.ends_with("json") {
            if let Ok(json) = serde_json::from_str::<Value>(&data)
                && let Some(v) = json["version"].as_str()
            {
                return plain(v);
            }
        } else {
            let mut valid = false;
            for line in data.lines().map(str::trim) {
                if line.starts_with('[') {
                    valid = matches!(
                        line,
                        "[package]" | "[workspace.package]" | "[project]" | "[tool.poetry]"
                    );
                }
                if valid
                    && let Some((k, v)) = line.split_once('=')
                    && k.trim() == "version"
                    && let Some(s) = v.split(['\'', '"']).nth(1)
                {
                    return plain(s);
                }
            }
        }
    }
    String::new()
}
