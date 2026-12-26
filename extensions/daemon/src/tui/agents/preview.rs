//! A single in-flight transcript read. Moving the selection drops the old request.

use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{Agents, Tone};
use crate::proto::{Event, TranscriptItem, methods as m};
use crate::tui::link::Link;

type Transcript = Result<Vec<TranscriptItem>, String>;
type Fetch = Pin<Box<dyn Future<Output = Transcript> + Send>>;

pub enum Update {
    Daemon(Option<Event>),
    Transcript(Transcript),
}

#[derive(Default)]
pub(super) struct Preview {
    pending: Option<(String, Fetch)>,
    changed: bool,
    last: Option<Instant>,
}

impl Preview {
    pub async fn next(&mut self, link: &mut Link) -> Update {
        let Some((_, fetch)) = &mut self.pending else {
            return Update::Daemon(link.next().await);
        };
        tokio::select! {
            event = link.next() => Update::Daemon(event),
            result = fetch => Update::Transcript(result),
        }
    }

    pub fn load(&mut self, link: &Link, state: &Agents, mark_seen: bool) {
        let (Some(info), Ok(client)) = (state.current(), link.client()) else {
            return;
        };
        let client = client.clone();
        let id = info.id.clone();
        let mark = mark_seen && info.attention.is_some();
        self.changed = false;
        self.last = Some(Instant::now());
        let fetch = Box::pin(async move {
            let fetch = async {
                if mark {
                    client.call_value(m::MARK_SEEN, json!({ "id": id })).await?;
                }
                client.transcript(&id, 30).await
            };
            tokio::time::timeout(Duration::from_secs(6), fetch)
                .await
                .map_err(|_| "Preview timed out.".to_owned())?
                .map_err(|err| err.message)
        });
        self.pending = Some((info.id.clone(), fetch));
    }

    pub fn refresh(&mut self, link: &Link, state: &Agents, changed: bool) {
        if !state.peek {
            *self = Self::default();
            return;
        }
        self.changed |= changed;
        if self.changed
            && self.pending.is_none()
            && self
                .last
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(900))
        {
            self.load(link, state, false);
        }
    }

    pub fn finish(&mut self, state: &mut Agents, result: Transcript) {
        if let Some((id, _)) = self.pending.take()
            && state.peek
            && state.selected.as_ref() == Some(&id)
        {
            match result {
                Ok(items) => state.transcript = Some((id, items)),
                Err(err) => state.tell(Tone::Bad, err),
            }
        }
    }
}
