use std::collections::BTreeMap;
use std::sync::Arc;

use pi_ext_sdk::activity::{CHANNEL, SYNC};
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::style::strip;

use super::Footer;

impl Footer {
    /// Subscribe before requesting a replay. The subscription survives session switches.
    pub(crate) async fn sync_activity(self: &Arc<Self>, host: &Host) -> Result<()> {
        self.activity_listener
            .get_or_try_init(|| async {
                let mut messages = host.subscribe(CHANNEL).await?;
                let footer = self.clone();
                let host = host.clone();
                tokio::spawn(async move {
                    while let Some(data) = messages.recv().await {
                        if footer.update_activity(&data) {
                            footer.render(&host).await;
                        }
                    }
                });
                Ok::<(), pi_ext_sdk::Error>(())
            })
            .await?;
        let session = host.snapshot().and_then(|ctx| ctx.session_id.clone());
        host.emit(SYNC, json!({"sessionId":session})).await
    }

    fn update_activity(&self, message: &Value) -> bool {
        let Some(id) = message["id"].as_str() else {
            return false;
        };
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return false;
        }
        let mut state = self.lock();
        let Some(ctx) = &state.ctx else { return false };
        if message.get("sessionId") != Some(&json!(ctx.session_id)) {
            return false;
        }
        let entries = &mut state.extras.activity;
        let text = match message.get("text") {
            Some(Value::String(text)) => clean(text),
            Some(Value::Null) => String::new(),
            _ => return false,
        };
        if text.is_empty() {
            return entries.remove(id).is_some();
        }
        if entries.get(id) == Some(&text) || (entries.len() >= 32 && !entries.contains_key(id)) {
            return false;
        }
        entries.insert(id.to_owned(), text);
        true
    }
}

/// Keep only sanitized names. Arguments and results never enter the activity display.
pub(super) fn observe_tools(tools: &mut BTreeMap<String, String>, ev: &EventCtx) {
    if ev.name() == "agent_end" {
        tools.clear();
        return;
    }
    let Some(id) = ev.event()["toolCallId"].as_str() else {
        return;
    };
    if ev.name() == "tool_execution_end" {
        tools.remove(id);
    } else if let Some(name) = ev.event()["toolName"]
        .as_str()
        .map(clean)
        .filter(|name| !name.is_empty())
    {
        tools.insert(id.to_owned(), name);
    }
}

/// Extension text is not trusted terminal markup.
fn clean(text: &str) -> String {
    strip(text)
        .chars()
        .take(160)
        .map(|c| {
            if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
