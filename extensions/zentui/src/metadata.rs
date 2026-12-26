use crate::config::{Config, text};
use crate::layout::join;
use crate::paint::{self, plain};
use crate::project::Project;
use crate::template::Values;
use chrono::Local;
use pi_ext_sdk::prelude::*;
use std::time::Instant;

pub struct Data {
    pub snapshot: Snapshot,
    pub start: Instant,
    pub theme: Theme,
    pub project: Project,
    pub custom: Values,
    pub quota: String,
    pub token_rate: String,
    pub active: String,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            snapshot: Snapshot::default(),
            start: Instant::now(),
            theme: Theme::default(),
            project: Project::default(),
            custom: Values::new(),
            quota: String::new(),
            token_rate: String::new(),
            active: String::new(),
        }
    }
}

pub fn count(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..10000 => format!("{:.1}k", n as f64 / 1000.),
        10000..1000000 => format!("{}k", (n + 500) / 1000),
        1000000..10000000 => format!("{:.1}M", n as f64 / 1e6),
        _ => format!("{}M", n.saturating_add(500000) / 1000000),
    }
}

pub fn duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {}s", secs / 60, secs % 60),
        _ => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
    }
}

fn provider(id: &str) -> String {
    match id {
        "openai" | "openai-codex" => "OpenAI".into(),
        "google" | "gemini" => "Google".into(),
        "" => "Unknown".into(),
        _ => id
            .split(['-', '_'])
            .map(|s| {
                let mut chars = s.chars();
                let Some(first) = chars.next() else {
                    return String::new();
                };
                format!("{}{}", first.to_uppercase(), chars.as_str())
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

pub fn context(percent: Option<f64>, window: u64, style: &str, ascii: bool) -> String {
    if window == 0 {
        return "--".into();
    }
    let percent_text = percent.map_or("?".into(), |p| format!("{:.1}%", p.clamp(0., 999.)));
    let label = format!("{percent_text}/{}", count(window));
    let (on, off) = if ascii { ("#", "-") } else { ("█", "░") };
    let n = (percent.unwrap_or(0.).clamp(0., 100.) / 10.).round() as usize;
    let gauge = format!("[{}{}]", on.repeat(n), off.repeat(10 - n));
    match style {
        "gauge" => gauge,
        "text+gauge" => format!("{gauge} {label}"),
        _ => label,
    }
}

impl Data {
    pub fn footer(&self) -> &Value {
        self.snapshot.footer.as_ref().unwrap_or(&Value::Null)
    }
    pub fn stats(&self) -> &Value {
        &self.footer()["sessionStats"]
    }
    pub fn context(&self) -> (Option<f64>, u64) {
        let stats = self.stats();
        let usage = self.snapshot.context_usage().unwrap_or_default();
        let window = self
            .snapshot
            .model
            .as_ref()
            .and_then(|m| m.context_window)
            .or(stats["contextWindow"].as_u64())
            .unwrap_or(usage.context_window);
        let percent = if stats.get("contextPercent").is_some() {
            stats["contextPercent"].as_f64()
        } else {
            usage.percent
        };
        (percent, window)
    }

    pub fn values(&self, c: &Config, owner: &str) -> Values {
        let mut values = Values::new();
        let mut set = |name: &str, value: String| {
            values.insert(name.to_string(), value);
        };
        let snapshot = &self.snapshot;
        let stats = self.stats();
        let number = |name: &str| stats[name].as_u64().unwrap_or(0);
        let style = |key: &str, s: &str| paint::footer(c, &self.theme, key, &plain(s));
        let icon = |key: &str| text(&c.icons[key]);
        let star = c.star();
        let component = &c.components[owner];
        let model = snapshot.model.as_ref();
        let model_name = model.map_or("no-model", |m| {
            if component["modelLabel"] == "name" {
                m.name.as_deref().filter(|s| !s.is_empty()).unwrap_or(&m.id)
            } else {
                &m.id
            }
        });
        let thinking = snapshot
            .thinking_level
            .as_deref()
            .filter(|s| !s.eq_ignore_ascii_case("off"))
            .unwrap_or_default();
        set("model", plain(model_name));
        set(
            "provider",
            plain(&provider(model.map_or("", |m| &m.provider))),
        );
        set("thinkingLevel", plain(thinking));
        if owner == "editor" {
            set("thinking", plain(thinking));
        }
        if stats["fastMode"] == true {
            set("fast_mode", "Fast".into());
        }
        if component["codexQuota"] == true {
            set("codex_quota", self.quota.clone());
        }
        set(
            "session_id",
            plain(snapshot.session_id.as_deref().unwrap_or_default()),
        );
        set(
            "session_name",
            style(
                "sessionName",
                snapshot.session_name.as_deref().unwrap_or_default(),
            ),
        );
        set(
            "session_duration",
            style("sessionDuration", &duration(self.start.elapsed().as_secs())),
        );
        set("token_rate", self.token_rate.clone());
        set("active_time", self.active.clone());
        let hostname = std::env::var("HOSTNAME").unwrap_or_default();
        if let Ok(user) = std::env::var("USER")
            && !hostname.is_empty()
        {
            set(
                "username",
                style(
                    "username",
                    &join([icon("username"), &format!("{user}@{hostname}")], " "),
                ),
            );
        }
        set("hostname", plain(&hostname));
        set(
            "time",
            style(
                "time",
                &join(
                    [icon("time"), &Local::now().format("%H:%M").to_string()],
                    " ",
                ),
            ),
        );
        set("os", style("os", icon("os")));
        let (percent, window) = self.context();
        let threshold = |key: &str| {
            star["contextThresholds"][key]
                .as_f64()
                .unwrap_or(100.)
                .clamp(0., 100.)
                .round()
        };
        let (warn, err) = (threshold("warning"), threshold("error"));
        let tier = match percent {
            Some(p) if p >= warn.max(err) => "contextError",
            Some(p) if p >= warn.min(err) => "contextWarning",
            _ => "contextNormal",
        };
        set(
            "context",
            style(
                tier,
                &context(
                    percent,
                    window,
                    text(&star["contextStyle"]),
                    c.icons["ascii"] == true,
                ),
            ),
        );
        let mut tokens = Vec::new();
        for (key, mark, name) in [
            ("input", "↑", "input_tokens"),
            ("output", "↓", "output_tokens"),
            ("cacheRead", "R", "cache_read"),
            ("cacheWrite", "W", "cache_write"),
        ] {
            let n = number(key);
            if key.starts_with("cache") {
                if n > 0 {
                    set(name, style("tokens", &format!("{mark}{}", count(n))));
                }
            } else {
                set(name, count(n));
                if n > 0 || number("input") == number("output") {
                    tokens.push(format!("{mark}{}", count(n)));
                }
            }
        }
        if (number("cacheRead") > 0 || number("cacheWrite") > 0)
            && let Some(rate) = stats["cacheHitRate"].as_f64()
        {
            let rate = format!("{rate:.1}%");
            tokens.push(join([icon("cacheHit"), &rate], " "));
            set("cache_hit", rate);
        }
        set("tokens", style("tokens", &tokens.join(" ")));
        set(
            "cost",
            style(
                "cost",
                &format!("${:.3}", stats["cost"].as_f64().unwrap_or(0.)),
            ),
        );
        if stats["subscription"] == true {
            set("subscription", style("cost", "(sub)"));
        }
        if stats["autoCompact"] == true {
            set("auto_compaction", style(tier, "(auto)"));
        }
        set("sep", style("separator", " | "));
        self.add_project_values(c, owner, &mut values);
        let settings = if owner == "footer" {
            star
        } else {
            &component["styles"][text(&component["style"])]
        };
        if let Some(vars) = settings["variables"].as_object() {
            for (name, key) in vars.iter().take(16) {
                if let Some(s) = self.custom.get(text(key))
                    && !values.contains_key(name)
                    && !matches!(
                        name.as_str(),
                        "codex_quota" | "fill" | "wrap" | "wrap_sep" | "join_sep"
                    )
                {
                    let color = &component["customValueColors"][text(key)];
                    let s = if let Some(spec) = color.as_str() {
                        paint::paint(
                            &self.theme,
                            component["colorSource"] == "theme",
                            spec,
                            &plain(s),
                        )
                    } else if settings["extensionColorMode"] == "zentui" {
                        style("extensionStatus", s)
                    } else {
                        paint::original(s)
                    };
                    values.insert(name.clone(), s);
                }
            }
        }
        values
    }
}
