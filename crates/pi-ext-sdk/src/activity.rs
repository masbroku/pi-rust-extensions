//! Short, public summaries for custom TUI footers. Unlike ui.setStatus, these are
//! visible on the extension event bus. Never include prompts, commands or output.

use std::collections::BTreeMap;

use serde_json::json;

use crate::{Host, Result};

pub const CHANNEL: &str = "statusline:activity";
pub const SYNC: &str = "statusline:activity:sync";

#[derive(Default)]
pub(crate) struct Published {
    listening: bool,
    session: Option<String>,
    entries: BTreeMap<String, String>,
}

impl Host {
    /// Publish a plain-text summary under a stable extension ID. Pass None to clear it.
    /// No traffic outside the TUI or for unchanged summaries. A footer loading later
    /// can request the current values on [SYNC].
    pub async fn publish_activity(&self, id: &str, text: Option<&str>) {
        if let Err(error) = self.update_activity(id, text).await {
            crate::warn!("cannot publish activity for {id}: {error}");
        }
    }

    async fn update_activity(&self, id: &str, text: Option<&str>) -> Result<()> {
        let Some(ctx) = self.snapshot() else {
            return Ok(());
        };
        let mode = ctx
            .mode
            .clone()
            .or_else(|| self.init().map(|init| init.mode));
        if mode.as_deref() != Some("tui") {
            return Ok(());
        }
        // Serialize updates and sync replies so a replay cannot resurrect a cleared entry.
        let mut state = self.inner.activity.lock().await;
        if state.session != ctx.session_id {
            state.entries.clear();
            state.session.clone_from(&ctx.session_id);
        }
        let text = text.map(str::trim).filter(|s| !s.is_empty());
        if state.entries.get(id).map(String::as_str) == text {
            return Ok(());
        }
        if !state.listening {
            let mut sync = self.subscribe(SYNC).await?;
            let host = self.clone();
            tokio::spawn(async move {
                while let Some(request) = sync.recv().await {
                    let state = host.inner.activity.lock().await;
                    if request["sessionId"].as_str() != state.session.as_deref() {
                        continue;
                    }
                    for (id, text) in &state.entries {
                        if let Err(error) = host.send_activity(&state, id, Some(text)).await {
                            crate::warn!("cannot replay activity for {id}: {error}");
                        }
                    }
                }
            });
            state.listening = true;
        }
        self.send_activity(&state, id, text).await?;
        match text {
            Some(text) => {
                state.entries.insert(id.to_owned(), text.to_owned());
            }
            None => {
                state.entries.remove(id);
            }
        }
        Ok(())
    }

    async fn send_activity(&self, state: &Published, id: &str, text: Option<&str>) -> Result<()> {
        self.emit(
            CHANNEL,
            json!({ "sessionId": state.session, "id": id, "text": text }),
        )
        .await
    }
}
