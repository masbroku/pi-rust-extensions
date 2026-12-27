use crate::config::{Config, text};
use crate::paint::plain;
use crate::runtime::{package, probe};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Project {
    pub root: Option<PathBuf>,
    pub branch: String,
    pub detached: bool,
    pub oid: String,
    pub tag: String,
    pub state: String,
    pub metrics: Option<(u64, u64)>,
    pub package: String,
    pub runtime: String,
    pub runtime_style: String,
    counts: BTreeMap<&'static str, u64>,
}

impl Project {
    fn porcelain(&mut self, output: &str) {
        for line in output.lines() {
            if let Some(s) = line.strip_prefix("# branch.oid ") {
                if s != "(initial)" {
                    self.oid = plain(s);
                }
            } else if let Some(s) = line.strip_prefix("# branch.head ") {
                self.detached = s == "(detached)";
                if !self.detached {
                    self.branch = plain(s);
                }
            } else if let Some(s) = line.strip_prefix("# branch.ab ") {
                for (key, n) in ["ahead", "behind"].into_iter().zip(s.split_whitespace()) {
                    self.counts
                        .insert(key, n.trim_start_matches(['+', '-']).parse().unwrap_or(0));
                }
            } else if let Some(s) = line.strip_prefix("# stash ") {
                self.counts.insert("stashed", s.parse().unwrap_or(0));
            } else {
                let mut mark = |k| {
                    *self.counts.entry(k).or_default() += 1;
                };
                match line.as_bytes() {
                    [b'?', ..] => mark("untracked"),
                    [b'u', ..] => mark("conflicted"),
                    [b'1' | b'2', b' ', x, y, ..] => {
                        match x {
                            b'R' => mark("renamed"),
                            b'D' => mark("deleted"),
                            b'T' => mark("typechanged"),
                            b'.' => {}
                            _ => mark("staged"),
                        }
                        match y {
                            b'M' => mark("modified"),
                            b'D' => mark("deleted"),
                            b'T' => mark("typechanged"),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn status(&self, config: &Config) -> String {
        let mut s = String::new();
        let count = |key| self.counts.get(key).copied().unwrap_or(0);
        let counts = config.star()["segments"]["gitCounts"] == true;
        for key in [
            "conflicted",
            "stashed",
            "deleted",
            "renamed",
            "modified",
            "typechanged",
            "staged",
            "untracked",
        ] {
            if count(key) > 0 {
                s.push_str(text(&config.icons[key]));
                if counts && key == "stashed" {
                    s.push_str(&count(key).to_string());
                }
            }
        }
        if count("ahead") > 0 && count("behind") > 0 && !counts {
            s.push_str(text(&config.icons["diverged"]));
        } else {
            for key in ["ahead", "behind"] {
                if count(key) > 0 {
                    s.push_str(text(&config.icons[key]));
                    if counts {
                        s.push_str(&count(key).to_string());
                    }
                }
            }
        }
        if s.is_empty() {
            s
        } else {
            format!("[{}]", plain(&s))
        }
    }

    pub async fn discover(cwd: &Path, c: &Config) -> Self {
        let mut project = Self::default();
        let star = c.star();
        let wants = |segment: &str, token: &str| {
            let wide = text(&star["format"]);
            (wide.is_empty() && star["segments"][segment] == true)
                || wide.contains(token)
                || (star["responsive"] == true && text(&star["compactFormat"]).contains(token))
        };
        if c.footer_style() != "starship" {
            return project;
        }
        if wants("runtime", "runtime") {
            project.runtime(cwd, c.icons["ascii"] == true).await;
        }
        if wants("packageVersion", "package") {
            project.package = package(cwd).await;
        }
        project.root = cwd
            .ancestors()
            .find(|p| p.join(".git").exists())
            .map(PathBuf::from);
        let Some(root) = &project.root else {
            return project;
        };
        let git = root.join(".git");
        for (file, label) in [
            ("rebase-merge", "REBASING"),
            ("rebase-apply", "REBASING"),
            ("MERGE_HEAD", "MERGING"),
            ("CHERRY_PICK_HEAD", "CHERRY-PICKING"),
            ("REVERT_HEAD", "REVERTING"),
            ("BISECT_LOG", "BISECTING"),
        ] {
            if git.join(file).exists() {
                project.state = format!("({label})");
                break;
            }
        }
        if ![
            ("gitBranch", "branch"),
            ("gitStatus", "status"),
            ("gitCommit", "commit"),
            ("gitCommit", "tag"),
            ("gitMetrics", "git_"),
        ]
        .iter()
        .any(|(s, t)| wants(s, t))
        {
            return project;
        }
        let output = probe(
            cwd,
            "git",
            &[
                "--no-optional-locks",
                "-c",
                "core.fsmonitor=false",
                "status",
                "--porcelain=v2",
                "--branch",
                "--show-stash",
            ],
        )
        .await;
        project.porcelain(&output);
        if star["gitCommit"]["showTag"] == true
            && (wants("gitCommit", "tag") || wants("gitCommit", "commit"))
        {
            project.tag = plain(
                probe(cwd, "git", &["describe", "--tags", "--exact-match", "HEAD"])
                    .await
                    .trim(),
            );
        }
        if ["git_metrics", "git_added", "git_deleted"]
            .iter()
            .any(|t| wants("gitMetrics", t))
            && !project.oid.is_empty()
        {
            let mut args = vec![
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--numstat",
                "HEAD",
            ];
            if star["gitMetrics"]["ignoreSubmodules"] == true {
                args.push("--ignore-submodules=all");
            }
            let output = probe(cwd, "git", &args).await;
            let mut totals = (0, 0);
            for row in output.lines() {
                let mut parts = row.split('\t');
                totals.0 += parts
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                totals.1 += parts
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
            }
            project.metrics = Some(totals);
        }
        project
    }
}
