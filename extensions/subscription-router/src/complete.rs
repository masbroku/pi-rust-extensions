//! Argument completions of `/router`.

use pi_ext_sdk::{CompletionItem, complete_words};

use crate::commands::ACTIONS;
use crate::family::Family;
use crate::fsutil::now_ms;
use crate::headless::pending_logins;
use crate::pick::account_ids;
use crate::slots::{SlotInfo, status_line};
use crate::state::State;

/// The words that name a family in every `/router` command.
const FAMILIES: [(&str, Family); 2] = [("claude", Family::Anthropic), ("codex", Family::Codex)];

/// Actions that take another word.
const WITH_ARGUMENTS: [&str; 5] = ["use", "policy", "resets", "login", "remove"];

pub fn completions(state: &State, prefix: &str) -> Option<Vec<CompletionItem>> {
    let action = prefix.split_whitespace().next().unwrap_or_default();
    let mut items = actions();
    items.extend(match action {
        "use" => use_items(state),
        "policy" => family_items("policy", ""),
        "resets" => account_items(state, Family::Codex, "resets"),
        "login" => login_items(state),
        "remove" => remove_items(state),
        _ => Vec::new(),
    });
    complete_words(prefix, items)
}

fn actions() -> Vec<CompletionItem> {
    ACTIONS
        .iter()
        .map(|(name, description)| {
            let space = if WITH_ARGUMENTS.contains(name) {
                " "
            } else {
                ""
            };
            CompletionItem::new(format!("{name}{space}")).description(*description)
        })
        .collect()
}

/// `<command> claude` and `<command> codex`, each followed by `end`.
fn family_items(command: &str, end: &str) -> Vec<CompletionItem> {
    FAMILIES
        .iter()
        .map(|(word, family)| {
            CompletionItem::new(format!("{command} {word}{end}")).description(family.label())
        })
        .collect()
}

/// The name of an account, with its usage once that was read.
fn describe_account(state: &State, family: Family, slot: u32) -> String {
    let snapshot = state.usage().peek(&family.provider(slot));
    if !snapshot.as_ref().is_some_and(|s| s.measured()) {
        return family.slot_name(slot);
    }
    let info = SlotInfo {
        family,
        slot,
        snapshot,
    };
    status_line(&info, now_ms())
}

/// `<command> <n>` for each account of `family`.
fn account_items(state: &State, family: Family, command: &str) -> Vec<CompletionItem> {
    account_ids(state, family)
        .into_iter()
        .map(|slot| {
            CompletionItem::new(format!("{command} {slot}"))
                .description(describe_account(state, family, slot))
        })
        .collect()
}

fn use_items(state: &State) -> Vec<CompletionItem> {
    let mut items = family_items("use", " ");
    for (word, family) in FAMILIES {
        items.push(
            CompletionItem::new(format!("use {word} auto"))
                .description("Follow the account policy"),
        );
        items.extend(account_items(state, family, &format!("use {word}")));
    }
    items
}

fn login_items(state: &State) -> Vec<CompletionItem> {
    let mut items = vec![
        CompletionItem::new("login start ").description("Start a login and show its address"),
        CompletionItem::new("login finish ").description("Finish a login with the pasted code"),
    ];
    items.extend(family_items("login start", ""));
    items.extend(pending_logins(state).into_iter().map(|(id, pending)| {
        CompletionItem::new(format!("login finish {id} "))
            .description(pending.family.slot_name(pending.slot))
    }));
    items
}

/// The accounts the router added. The first of a family is pi's own login.
fn remove_items(state: &State) -> Vec<CompletionItem> {
    let accounts = state.accounts.list().into_iter().filter(|a| a.slot > 1);
    accounts
        .flat_map(|account| {
            let command = format!("remove {}", account.provider);
            let name = describe_account(state, account.family, account.slot);
            [
                CompletionItem::new(format!("{command} ")).description(name),
                CompletionItem::new(format!("{command} --yes")).description("Remove this account"),
            ]
        })
        .collect()
}
