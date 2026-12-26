use crate::config::{Config, text};
use crate::layout::{self, Zones, join};
use crate::metadata::Data;
use crate::paint::{self, plain};
use crate::template::{self, Token, Values, get};
use pi_ext_sdk::style;

pub fn statuses(data: &Data) -> Values {
    let statuses = &data.footer()["extensionStatuses"];
    if let Some(map) = statuses.as_object() {
        map.iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect()
    } else {
        statuses
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|pair| Some((pair[0].as_str()?.to_owned(), pair[1].as_str()?.to_owned())))
            .collect()
    }
}

fn status_zones(c: &Config, data: &Data, hidden: bool) -> [Vec<String>; 3] {
    let visibility = &c.components["extensionStatuses"];
    let mode = if hidden {
        &visibility["hidden"]
    } else {
        &c.star()["extensionStatuses"]
    };
    let mut zones: [Vec<String>; 3] = Default::default();
    for (key, s) in statuses(data) {
        if visibility["visibility"][&key]
            .as_str()
            .unwrap_or(text(&visibility["defaultVisibility"]))
            == "hide"
            || plain(&s).trim().is_empty()
        {
            continue;
        }
        let pos = mode["placements"][&key]
            .as_str()
            .unwrap_or(text(&mode["defaultPlacement"]));
        let index = match pos {
            "off" => continue,
            "right" => 2,
            "middle" => 1,
            _ => 0,
        };
        let original =
            mode["colorModes"][&key]
                .as_str()
                .unwrap_or(if hidden { "original" } else { "zentui" })
                == "original";
        let value = if original {
            paint::original(s.trim())
        } else {
            let clean = plain(&s).split_whitespace().collect::<Vec<_>>().join(" ");
            if hidden {
                data.theme.fg("muted", &clean)
            } else {
                paint::footer(c, &data.theme, "extensionStatus", &clean)
            }
        };
        zones[index].push(value);
    }
    zones
}

fn built_in(c: &Config, data: &Data, values: &Values, sep: &str) -> Zones {
    let enabled = |name: &str| c.star()["segments"][name] == true;
    let v = |key: &str| get(values, key);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for (flag, name, prefix) in [
        ("os", "os", ""),
        ("username", "username", ""),
        ("cwd", "cwd", ""),
        ("sessionName", "session_name", "in "),
        ("gitBranch", "git_branch", "on "),
        ("gitStatus", "git_status", ""),
        ("gitCommit", "git_commit", ""),
        ("gitMetrics", "git_metrics", ""),
        ("packageVersion", "package", ""),
        ("runtime", "runtime", "via "),
        ("sessionDuration", "session_duration", "up for "),
    ] {
        if enabled(flag) && !v(name).is_empty() {
            if name == "git_commit" && enabled("gitBranch") && data.project.detached {
                left.push(format!("({})", v(name)));
            } else {
                left.push(format!("{prefix}{}", v(name)));
            }
        } else if flag == "gitBranch" && enabled(flag) && data.project.detached {
            left.push(format!("on {} HEAD", plain(text(&c.icons["git"]))));
        }
        if flag == "gitStatus"
            && (enabled(flag) || enabled("gitBranch"))
            && !v("git_state").is_empty()
        {
            left.push(v("git_state").into());
        }
    }
    if enabled("modelInfo") {
        let normalize = |s: &str| {
            s.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_lowercase()
        };
        let provider = if normalize(v("model")).contains(&normalize(v("provider"))) {
            ""
        } else {
            v("provider")
        };
        right.push(join([v("model"), provider], " "));
    }
    if !v("codex_quota").is_empty() {
        right.push(v("codex_quota").into());
    }
    if enabled("context") {
        right.push(join([v("context"), v("auto_compaction")], " "));
    }
    if enabled("tokens") {
        right.push(join([v("tokens"), v("cache_read"), v("cache_write")], " "));
    }
    if enabled("cost") {
        right.push(join([v("cost"), v("subscription")], " "));
    }
    if enabled("time") {
        right.push(v("time").into());
    }
    [left.join(" "), String::new(), right.join(sep)]
}

pub fn render(c: &Config, data: &Data, width: usize) -> Option<Vec<String>> {
    if c.footer_style() == "native" {
        return None;
    }
    let hidden = c.footer_style() == "hidden";
    let statuses = status_zones(c, data, hidden);
    if hidden {
        return Some(layout::hidden(statuses.map(|s| s.join(" ")), width));
    }
    let star = c.star();
    let inner = width.saturating_sub(2).max(1);
    let mut values = data.values(c, "footer");
    let sep = paint::footer(
        c,
        &data.theme,
        "separator",
        match text(&star["separator"]) {
            "dot" => " · ",
            "chevron" => " › ",
            "none" => " ",
            _ => " | ",
        },
    );
    let format = plain(text(&star["format"]));
    let tokens = template::parse(&format);
    let fill = tokens.iter().any(|t| matches!(t, Token::Var("fill")));
    let draw = |values: &Values| {
        let mut zones = if format.is_empty() {
            built_in(c, data, values, &sep)
        } else {
            template::zones(&tokens, values)
        };
        for (i, group) in statuses.iter().enumerate() {
            let status = group.join(&sep);
            zones[i] = if i == 2 {
                join([status.as_str(), &zones[i]], &sep)
            } else {
                join([zones[i].as_str(), &status], &sep)
            };
        }
        layout::wide(&zones, inner, star["responsive"] == true, fill).unwrap_or_else(|| {
            let max = match star["compactMaxLines"].as_u64() {
                Some(n @ 1..=3) => n as usize,
                _ if star["compactMaxLines"] == "unlimited" => usize::MAX,
                _ => 2,
            };
            layout::compact(
                &plain(text(&star["compactFormat"])),
                values,
                inner,
                max,
                &statuses.iter().flatten().cloned().collect::<Vec<_>>(),
            )
        })
    };
    let mut rows = draw(&values);
    // Never present a clipped percentage as account quota.
    if !get(&values, "codex_quota").is_empty()
        && !rows.iter().any(|r| r.contains(get(&values, "codex_quota")))
    {
        values.remove("codex_quota");
        rows = draw(&values);
    }
    Some(
        rows.into_iter()
            .map(|row| {
                if width > 2 {
                    format!(" {} ", style::truncate_with(&row, inner, ""))
                } else {
                    style::truncate_with(&row, width, "")
                }
            })
            .collect(),
    )
}
