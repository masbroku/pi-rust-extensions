//! Generation speed, time to first token, stalls, tokens, and cost after each turn, as a banner,
//! a session entry, and an event for other extensions.

mod app;
mod clock;
mod config;
#[cfg(test)]
mod describe;
mod export;
mod format;
mod meter;
mod price;
mod settings;
mod stats;

use std::process::ExitCode;

use pi_ext_sdk::CompletionItem;
use pi_ext_sdk::prelude::*;

use crate::app::App;

pub const COMMAND: &str = "turn-stats";
const HELP: &str = "Show the stats of the last turn, or change the settings";
const SETTINGS: &str = "settings";
const SETTINGS_HELP: &str = "When, where, and how banners show";

pub fn main() -> ExitCode {
    extension().run()
}

/// pi waits for the reply to every event, so the extension takes only what it needs: usage comes
/// with `turn_end`, and the events of each chunk are asked for when a turn needs them.
pub fn extension() -> Extension {
    let app = App::default();
    let shared = || app.clone();
    let (started, resumed, moved) = (shared(), shared(), shared());
    let (begun, raw, updated) = (shared(), shared(), shared());
    let (ended, settled, command) = (shared(), shared(), shared());
    Extension::new(config::NAME)
        .on_start(move |host: Host| {
            let app = started.clone();
            async move { app.start(&host).await }
        })
        .on("session_start", move |ev: EventCtx| {
            restore_later(&resumed, &ev, None);
            async { Ok(()) }
        })
        .on("session_tree", move |ev: EventCtx| {
            let leaf = ev.get("newLeafId").and_then(Value::as_str);
            restore_later(&moved, &ev, leaf.map(str::to_owned));
            async { Ok(()) }
        })
        .on("turn_start", move |ev: EventCtx| {
            let app = begun.clone();
            async move { app.turn_start(&ev).await }
        })
        .on_later(app::RAW, move |ev: EventCtx| {
            raw.raw_event(&ev);
            async { Ok(()) }
        })
        .on_later(app::UPDATES, move |ev: EventCtx| {
            updated.message_update(&ev);
            async { Ok(()) }
        })
        .on("turn_end", move |ev: EventCtx| {
            let app = ended.clone();
            async move { app.turn_end(&ev).await }
        })
        .on("agent_settled", move |ev: EventCtx| {
            let app = settled.clone();
            async move { app.settled(&ev).await }
        })
        .command(COMMAND, HELP, move |args, ctx: CommandCtx| {
            let app = command.clone();
            async move {
                let host = ctx.host();
                match args.trim() {
                    "" => app.report(host).await,
                    SETTINGS => settings::run(&app, host).await,
                    _ => {
                        let usage = format!("Usage: /{COMMAND} [{SETTINGS}]");
                        host.notify_warning(usage).await
                    }
                }
            }
        })
        .completions(COMMAND, |prefix, _| async move {
            let item = CompletionItem::new(SETTINGS).description(SETTINGS_HELP);
            Ok(SETTINGS
                .starts_with(prefix.trim_start())
                .then(|| vec![item]))
        })
        .command(
            export::COMMAND,
            export::HELP,
            |args, ctx: CommandCtx| async move { export::run(&args, &ctx).await },
        )
        .completions(export::COMMAND, |prefix, _| async move {
            Ok(export::completions(&prefix))
        })
}

/// Restores in the background, so the session does not wait for it.
fn restore_later(app: &App, ev: &EventCtx, leaf: Option<String>) {
    app.reset();
    let (app, host) = (app.clone(), ev.host().clone());
    pi_ext_sdk::tokio::spawn(async move {
        if let Err(err) = app.restore(&host, leaf).await {
            pi_ext_sdk::warn!("could not restore the last stats: {err}");
        }
    });
}
