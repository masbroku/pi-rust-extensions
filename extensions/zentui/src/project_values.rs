use crate::config::{Config, text};
use crate::layout::join;
use crate::metadata::Data;
use crate::paint::{self, plain};
use crate::template::Values;
use pi_ext_sdk::prelude::*;
use std::path::Path;

fn path_label(cwd: &str, root: Option<&Path>, display: &Value) -> String {
    let cwd = cwd.replace('\\', "/");
    let path = Path::new(&cwd);
    let depth = display["depth"].as_u64().unwrap_or(0).min(5) as usize;
    let home = pi_ext_sdk::paths::home_dir();
    let full = || match path.strip_prefix(&home) {
        Ok(p) if !home.as_os_str().is_empty() => {
            if p.as_os_str().is_empty() {
                "~".into()
            } else {
                format!("~/{}", p.display())
            }
        }
        _ => cwd.clone(),
    };
    let s = match text(&display["mode"]) {
        "full" => full(),
        "repository" => match root.and_then(|root| path.strip_prefix(root).ok()) {
            Some(p) if p.as_os_str().is_empty() => ".".into(),
            Some(p) => p.display().to_string(),
            None => return full(),
        },
        _ => {
            return path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&cwd)
                .to_owned();
        }
    };
    let parts: Vec<_> = s
        .split('/')
        .filter(|s| !s.is_empty() && *s != "~" && !s.ends_with(':'))
        .collect();
    if depth > 0 && parts.len() > depth {
        format!("…/{}", parts[parts.len() - depth..].join("/"))
    } else {
        s
    }
}

impl Data {
    pub(super) fn add_project_values(&self, c: &Config, owner: &str, values: &mut Values) {
        let mut set = |key: &str, s: String| {
            values.insert(key.to_string(), s);
        };
        let icon = |key: &str| text(&c.icons[key]);
        let style = |key: &str, s: &str| paint::footer(c, &self.theme, key, &plain(s));
        let snapshot = &self.snapshot;
        let star = c.star();
        let component = &c.components[owner];
        let cwd = path_label(
            &snapshot.cwd,
            self.project.root.as_deref(),
            &star["pathDisplay"],
        );
        set("cwd", style("cwd", &join([icon("cwd"), &cwd], " ")));
        let branch = self.footer()["gitBranch"]
            .as_str()
            .unwrap_or(&self.project.branch);
        if !branch.is_empty() {
            let max = star["gitBranch"]["maxLength"].as_u64().unwrap_or(u64::MAX) as usize;
            set(
                "git_branch",
                join(
                    [
                        style("gitBranch", icon("git")).as_str(),
                        &style("gitBranch", &style::truncate(&plain(branch), max)),
                    ],
                    " ",
                ),
            );
        }
        set("git_status", style("gitStatus", &self.project.status(c)));
        set("git_state", style("gitStatus", &self.project.state));
        let commit = &star["gitCommit"];
        let tag = if commit["showTag"] == true {
            self.project.tag.as_str()
        } else {
            ""
        };
        set("git_tag", style("gitCommit", tag));
        if !self.project.oid.is_empty()
            && (self.project.detached || commit["onlyDetached"] == false)
        {
            let hash: String = self
                .project
                .oid
                .chars()
                .take(commit["hashLength"].as_u64().unwrap_or(7) as usize)
                .collect();
            set(
                "git_commit",
                style("gitCommit", &join([hash.as_str(), tag], " ")),
            );
        }
        if let Some((a, d)) = self.project.metrics {
            let all = star["gitMetrics"]["onlyNonzero"] == false;
            let added = style("gitMetricsAdded", &format!("+{a}"));
            let deleted = style("gitMetricsDeleted", &format!("−{d}"));
            set(
                "git_metrics",
                join(
                    [
                        if a > 0 || all { added.as_str() } else { "" },
                        if d > 0 || all { &deleted } else { "" },
                    ],
                    " ",
                ),
            );
            set("git_added", added);
            set("git_deleted", deleted);
        }
        if !self.project.package.is_empty() {
            set(
                "package",
                format!(
                    "is {}",
                    style(
                        "packageVersion",
                        &join([icon("package"), &self.project.package], " ")
                    )
                ),
            );
            set(
                "package_version",
                style("packageVersion", &self.project.package),
            );
        }
        set(
            "runtime",
            paint::paint(
                &self.theme,
                component["colorSource"] == "theme",
                &self.project.runtime_style,
                &self.project.runtime,
            ),
        );
    }
}
