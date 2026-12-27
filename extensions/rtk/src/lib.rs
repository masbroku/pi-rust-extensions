use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard};

use pi_ext_sdk::prelude::*;

mod calls;
mod commands;
mod compact;
mod config;
#[cfg(test)]
mod describe;
mod filters;
mod rewrite;

use config::Config;

#[derive(Default)]
struct Stats {
    rewrites: u64,
    suggestions: u64,
    failures: u64,
    tools: std::collections::BTreeMap<String, compact::Savings>,
}

struct Session {
    config: Config,
    source: &'static str,
    runtime: rewrite::Runtime,
    notices: calls::Notices,
    stats: Stats,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            config: Config {
                enabled: false,
                ..Config::default()
            },
            source: config::FILE,
            runtime: rewrite::Runtime::default(),
            notices: calls::Notices::default(),
            stats: Stats::default(),
        }
    }
}

type Shared = Arc<Mutex<Session>>;

fn lock(state: &Shared) -> MutexGuard<'_, Session> {
    state.lock().unwrap_or_else(|err| err.into_inner())
}

async fn start(state: Shared, ev: EventCtx) -> Result<EventReply> {
    let host = ev.host();
    let mut session = Session::default();
    match config::load(&host.agent_dir()) {
        Ok((config, source)) => {
            session.config = config;
            session.source = source;
        }
        Err(err) => {
            pi_ext_sdk::warn!("RTK settings: {err}");
            if host.has_ui() {
                host.notify_error("RTK disabled. Check /rtk path and run /rtk reload.")
                    .await?;
            }
        }
    }
    *lock(&state) = session;
    Ok(EventReply::none())
}

pub fn extension() -> Extension {
    let state = Shared::default();
    let calls = state.clone();
    let results = state.clone();
    let commands = state.clone();
    Extension::new("rtk")
        .on("session_start", move |ev| start(state.clone(), ev))
        .on("tool_call", move |ev| calls::handle(calls.clone(), ev))
        .on("tool_result", move |ev| {
            compact::handle(results.clone(), ev)
        })
        .command(
            "rtk",
            "RTK settings, command previews, and session savings",
            move |args, ctx| commands::run(commands.clone(), args, ctx),
        )
        .completions("rtk", |prefix, _host| async move {
            Ok(commands::complete(&prefix))
        })
}

pub fn main() -> ExitCode {
    extension().run()
}
