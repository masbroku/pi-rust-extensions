use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;

use pi_ext_sdk::prelude::*;

use crate::config::Mode;
use crate::rewrite::{self, Decision};
use crate::{Shared, lock};

#[derive(Default)]
pub struct Notices {
    suggestions: VecDeque<u64>,
    warned: bool,
}

impl Notices {
    fn first(&mut self, command: &str) -> bool {
        let mut hash = DefaultHasher::new();
        command.hash(&mut hash);
        let key = hash.finish();
        if self.suggestions.contains(&key) {
            return false;
        }
        if self.suggestions.len() == 200 {
            self.suggestions.pop_front();
        }
        self.suggestions.push_back(key);
        true
    }
}

async fn failed(state: &Shared, host: &Host, err: io::Error) -> Result<EventReply> {
    let warn = {
        let mut session = lock(state);
        if err.kind() == io::ErrorKind::NotFound {
            session.runtime.unavailable();
        }
        session.stats.failures += 1;
        !std::mem::replace(&mut session.notices.warned, true)
    };
    pi_ext_sdk::warn!("RTK rewrite skipped: {err}");
    if warn && host.has_ui() {
        let _ = host
            .notify_warning("RTK skipped a rewrite. Run /rtk verify.")
            .await;
    }
    Ok(EventReply::none())
}

pub async fn handle(state: Shared, ev: EventCtx) -> Result<EventReply> {
    let event = ev.event();
    if event["toolName"] != "bash" {
        return Ok(EventReply::none());
    }
    let Some(command) = event["input"]["command"]
        .as_str()
        .filter(|s| rewrite::eligible(s))
    else {
        return Ok(EventReply::none());
    };
    let (config, path) = {
        let mut session = lock(&state);
        let config = session.config;
        if !config.enabled {
            return Ok(EventReply::none());
        }
        (config, session.runtime.path(config.guard_when_rtk_missing))
    };
    let host = ev.host();
    let path = match path {
        Ok(Some(path)) => path,
        Ok(None) => return Ok(EventReply::none()),
        Err(err) => return failed(&state, host, err).await,
    };
    let cwd = host.cwd();
    let decision = tokio::select! {
        _ = ev.cancelled() => return Ok(EventReply::none()),
        result = rewrite::decide(&path, &cwd, command) => match result {
            Ok(decision) => decision,
            Err(err) => return failed(&state, host, err).await,
        }
    };
    let mut reply = EventReply::none();
    let notice = {
        let mut session = lock(&state);
        if !session.config.enabled || session.config.mode != config.mode {
            return Ok(reply);
        }
        session.notices.warned = false;
        match decision {
            Decision::Keep => None,
            Decision::Block(reason) if config.mode == Mode::Rewrite => {
                return Ok(EventReply::block(reason));
            }
            Decision::Block(_) => Some("RTK would block this command.".to_owned()),
            Decision::Replace(text) if config.mode == Mode::Suggest => {
                session.stats.suggestions += 1;
                (ev.snapshot().has_ui && session.notices.first(&text)).then(|| {
                    let preview: String =
                        text.chars().filter(|c| !c.is_control()).take(120).collect();
                    format!("RTK suggestion: {preview}")
                })
            }
            Decision::Replace(text) => {
                session.stats.rewrites += 1;
                reply = EventReply::patch(json!({"input": {"command": text}}));
                (ev.snapshot().has_ui && config.show_rewrite_notifications)
                    .then(|| "RTK rewrote the bash command.".to_owned())
            }
        }
    };
    if let Some(message) = notice.filter(|_| ev.snapshot().has_ui) {
        let _ = host.notify_info(message).await;
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pi_ext_sdk::test_util::TestHost;

    #[tokio::test]
    async fn unavailable_notification_cannot_block_bash() {
        let ext = Extension::new("fixture").on("tool_call", |ev: EventCtx| async move {
            failed(
                &Shared::default(),
                ev.host(),
                io::ErrorKind::NotFound.into(),
            )
            .await
        });
        let mut host = TestHost::start(ext);
        host.initialize().await;
        host.request(
            3,
            "event",
            json!({"name":"tool_call","ctx":{"cwd":".","hasUI":true},"event":{}}),
        )
        .await;
        let (id, _) = host.expect_request("ui.notify").await;
        host.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"no UI"}}))
            .await;
        assert_eq!(host.expect_response(3).await["result"], json!({}));
        host.finish().await.unwrap();
    }
}
