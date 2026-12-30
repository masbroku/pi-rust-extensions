//! Argument completions of `/deferred`.

use pi_ext_sdk::{CompletionItem, complete_words};

use crate::Session;
use crate::config::{Kind, Mode};

pub(crate) fn completions(session: &Session, prefix: &str) -> Option<Vec<CompletionItem>> {
    let mut items: Vec<CompletionItem> = [
        ("status", "Show the rules and what is deferred"),
        ("reload", "Read the settings again"),
        ("reset", "Forget the tools that were loaded"),
        ("set ", "Set how an item reaches the model"),
        ("unset ", "Remove a rule"),
    ]
    .into_iter()
    .map(|(value, help)| CompletionItem::new(value).description(help))
    .collect();
    let mut words = prefix.split_whitespace();
    if let Some(verb @ ("set" | "unset")) = words.next() {
        items.extend(
            Kind::ALL
                .iter()
                .map(|kind| CompletionItem::new(format!("{verb} {} ", kind.key()))),
        );
        if let Some((word, kind)) = words.next().and_then(|w| Some((w, Kind::parse(w)?))) {
            let rule = format!("{verb} {word}");
            items.extend(names(session, kind).into_iter().map(|(name, mode)| {
                CompletionItem::new(format!("{rule} {name} ")).description(mode.as_str())
            }));
            if let Some(pattern) = words.next() {
                items.extend(rule_ends(&format!("{rule} {pattern}"), verb, kind));
            }
        }
    }
    complete_words(prefix, items)
}

/// What follows `<verb> <kind> <pattern>`: a mode for `set`, then the scope.
fn rule_ends(rule: &str, verb: &str, kind: Kind) -> Vec<CompletionItem> {
    let project = |rule: &str| {
        CompletionItem::new(format!("{rule} --project")).description("Only in this project")
    };
    if verb == "unset" {
        return vec![project(rule)];
    }
    Mode::ALL
        .iter()
        .filter(|mode| mode.fits(kind))
        .flat_map(|mode| {
            let rule = format!("{rule} {}", mode.as_str());
            [CompletionItem::new(format!("{rule} ")), project(&rule)]
        })
        .collect()
}

/// The names of `kind` that the last prompt had, with their mode.
fn names(session: &Session, kind: Kind) -> Vec<(String, Mode)> {
    let Some(plan) = session.plan.as_ref() else {
        return Vec::new();
    };
    let mut names: Vec<(String, Mode)> = plan
        .items
        .iter()
        .filter(|item| item.kind == kind)
        .map(|item| (item.name.clone(), item.mode))
        .collect();
    for (listed, mode) in [(&plan.off, Mode::Off), (&plan.user, Mode::User)] {
        let of_kind = listed.iter().filter(|(k, _, _)| *k == kind);
        names.extend(of_kind.map(|(_, name, _)| (name.clone(), mode)));
    }
    if kind == Kind::Tool {
        names.extend(plan.active.iter().map(|name| (name.clone(), Mode::On)));
    }
    names.sort();
    names.dedup_by(|a, b| a.0 == b.0);
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Plan;

    fn values(prefix: &str) -> Vec<String> {
        let session = Session {
            plan: Some(Plan {
                active: vec!["read".into(), "bash".into()],
                off: vec![(Kind::Tool, "ssh_exec".into(), 90)],
                ..Plan::default()
            }),
            ..Session::default()
        };
        let items = completions(&session, prefix).unwrap_or_default();
        items.into_iter().map(|item| item.value).collect()
    }

    #[test]
    fn completes_a_rule_word_by_word() {
        assert_eq!(values("re"), ["reload", "reset"]);
        assert_eq!(values("set t"), ["set tools "]);
        assert_eq!(
            values("set tools "),
            ["set tools bash ", "set tools read ", "set tools ssh_exec "]
        );
        assert_eq!(
            values("set tools bash "),
            [
                "set tools bash on ",
                "set tools bash names ",
                "set tools bash deferred ",
                "set tools bash off "
            ]
        );
        assert_eq!(
            values("set skills x u"),
            ["set skills x user "],
            "`user` is only for skills"
        );
        assert_eq!(
            values("set tools bash off "),
            ["set tools bash off --project"]
        );
        assert_eq!(values("unset tools bash "), ["unset tools bash --project"]);
        assert_eq!(values("status "), Vec::<String>::new());
    }
}
