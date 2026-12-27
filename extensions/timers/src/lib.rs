//! Timers for the agent: `sleep`, `heartbeat`, `schedule`, and `/timers`.

mod clock;
mod command;
mod config;
mod cron;
#[cfg(test)]
mod describe;
mod runtime;
mod state;
mod tools;

#[cfg(test)]
mod protocol_tests;
#[cfg(test)]
mod test_host;
#[cfg(test)]
mod tests;

use std::process::ExitCode;
use std::sync::Arc;

use pi_ext_sdk::prelude::*;

use runtime::Runtime;

const POLICY_SECTION: &str = "pi_timers_policy";

fn policy(ev: &EventCtx) -> Option<String> {
    let mut rules = Vec::new();
    if ev.selects_any(&[tools::SLEEP]) {
        rules.push("Use sleep only to wait a fixed time. To wait for background tasks, subagents, or messages, end the turn; their notifications wake you.");
    }
    if ev.selects_any(&[tools::HEARTBEAT]) {
        rules.push(
            "Use heartbeat to wake you while idle during long unattended work. Ack it when done.",
        );
    }
    if ev.selects_any(&[tools::SCHEDULE]) {
        rules.push("Use schedule for prompts due at a set time, after a delay, or on a repeating interval or cron.");
    }
    (!rules.is_empty()).then(|| rules.join(" "))
}

pub fn main() -> ExitCode {
    extension().run()
}

/// Arms the timers of the session in `snapshot`, or of the host's latest snapshot.
pub(crate) fn ensure(host: &Host, snapshot: &Snapshot, runtime: &Arc<Runtime>) {
    let session = snapshot
        .session_id
        .clone()
        .or_else(|| host.snapshot().and_then(|s| s.session_id.clone()));
    runtime.bind(host, session.as_deref());
}

/// A steering message or a prompt ends a `sleep`; a queued follow-up waits until the agent
/// stops, so it leaves the sleep running.
pub fn input_wakes_sleep(streaming_behavior: Option<&str>) -> bool {
    streaming_behavior != Some("followUp")
}

pub fn extension() -> Extension {
    let runtime = Arc::new(Runtime::default());
    let ext = Extension::new("timers");
    let ext = tools::register(ext, runtime.clone());
    let ext = command::register(ext, runtime.clone());
    let (start, input, shutdown) = (runtime.clone(), runtime.clone(), runtime);
    ext.on("before_agent_start", |ev: EventCtx| async move {
        Ok(EventReply::none().with_section(POLICY_SECTION, policy(&ev)))
    })
    .on("session_start", move |ev: EventCtx| {
        let runtime = start.clone();
        async move {
            ensure(ev.host(), ev.snapshot(), &runtime);
            Ok(())
        }
    })
    .on("input", move |ev: EventCtx| {
        let runtime = input.clone();
        let behavior = ev.get("streamingBehavior").and_then(Value::as_str);
        if input_wakes_sleep(behavior) {
            let _ = runtime.wake.send("user input".into());
        }
        async { Ok(()) }
    })
    .on("session_shutdown", move |_ev: EventCtx| {
        let runtime = shutdown.clone();
        async move {
            runtime.unbind();
            Ok(())
        }
    })
}
