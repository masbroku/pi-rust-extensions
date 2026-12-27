//! What one daemon image hands to the next: every session, connection, timer, and queued byte.
//! Fields only get added, with defaults, so a newer image reads the state of an older one; a
//! change that an older image could not read takes a new [`super::super::update::FORMAT`].

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::super::session::StopKind;
use crate::proto::{ClientHello, Event, SessionInfo};
use crate::term::ModeTracker;

const MAGIC: &[u8; 8] = b"pi-state";

/// Bytes in the arena after the JSON.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Blob {
    pub at: usize,
    pub len: usize,
}

#[derive(Default)]
pub struct Arena(Vec<u8>);

impl Arena {
    pub fn put(&mut self, bytes: &[u8]) -> Blob {
        let blob = Blob {
            at: self.0.len(),
            len: bytes.len(),
        };
        self.0.extend_from_slice(bytes);
        blob
    }

    pub fn get(&self, blob: Blob) -> Vec<u8> {
        self.0
            .get(blob.at..blob.at.saturating_add(blob.len))
            .map(<[u8]>::to_vec)
            .unwrap_or_default()
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub format: u32,
    pub from_version: String,
    pub reason: String,
    /// When the handover started (Unix ms).
    pub begun_at: u64,
    pub started_at: u64,
    pub reloads: u32,
    pub launched_by: String,
    pub idle_since: Option<u64>,
    pub next_conn: u64,
    /// Positions in the descriptors.
    pub stdin: usize,
    pub lock: usize,
    pub listener: usize,
    pub sessions: Vec<SessionState>,
    pub conns: Vec<ConnState>,
    /// Events that no hook or notice saw yet.
    pub events: Vec<Event>,
    /// Hook and notification programs: pid and the time to kill them.
    pub children: Vec<(u32, u64)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionState {
    pub info: SessionInfo,
    pub env: BTreeMap<String, String>,
    pub token: String,
    pub prompt: Option<String>,
    pub restart_times: Vec<u64>,
    pub restart_at: Option<u64>,
    pub wait_pid: Option<u32>,
    pub stopping: Option<StopKind>,
    pub stop_deadline: Option<u64>,
    pub bridge_conn: u64,
    pub generation: u64,
    pub next_client: u64,
    pub live: Option<LiveState>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveState {
    pub generation: u64,
    pub pty: bool,
    pub size: (u16, u16),
    pub output_seq: u64,
    pub modes: ModeTracker,
    pub output: usize,
    /// `None`: the same descriptor as `output`, a terminal.
    pub input: Option<usize>,
    /// Input that pi did not read yet.
    pub pending: Blob,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ConnKind {
    Rpc {
        client: ClientHello,
        topics: Option<Vec<String>>,
        next_id: u64,
    },
    Bridge {
        session: String,
        next_id: u64,
    },
    Attach {
        session: String,
        client: u64,
        lagged: bool,
        close_after: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnState {
    pub id: u64,
    pub fd: usize,
    pub unread: Blob,
    pub unsent: Blob,
    #[serde(flatten)]
    pub kind: ConnKind,
}

/// The magic, the JSON's length, the JSON, then the arena.
pub fn encode(state: &State, arena: &Arena) -> serde_json::Result<Vec<u8>> {
    let json = serde_json::to_vec(state)?;
    let mut out = Vec::with_capacity(16 + json.len() + arena.0.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(json.len() as u64).to_be_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&arena.0);
    Ok(out)
}

pub fn decode(bytes: &[u8]) -> Result<(State, Arena), String> {
    let header = bytes.get(..16).ok_or("the state is cut off")?;
    if &header[..8] != MAGIC {
        return Err("not a daemon state".into());
    }
    let len = u64::from_be_bytes(header[8..16].try_into().unwrap_or_default()) as usize;
    let json = bytes
        .get(16..16usize.saturating_add(len))
        .ok_or("the state is cut off")?;
    let state: State = serde_json::from_slice(json).map_err(|err| err.to_string())?;
    let arena = Arena(bytes[16 + len..].to_vec());
    Ok((state, arena))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_reads_back_with_its_bytes() {
        let mut arena = Arena::default();
        let pending = arena.put(b"queued input");
        let unsent = arena.put(&[0, 1, 2, 255]);
        let mut modes = ModeTracker::new();
        modes.feed(b"\x1b[?1049h\x1b[?2004h\x1b]0;title\x07");
        let state = State {
            format: 1,
            from_version: "0.5.47".into(),
            sessions: vec![SessionState {
                info: SessionInfo {
                    id: "abc".into(),
                    ..SessionInfo::default()
                },
                stopping: Some(StopKind::Left),
                live: Some(LiveState {
                    generation: 3,
                    pty: true,
                    size: (100, 30),
                    output_seq: 9,
                    modes,
                    output: 4,
                    input: None,
                    pending,
                }),
                ..SessionState::default()
            }],
            conns: vec![ConnState {
                id: 7,
                fd: 5,
                unread: Blob::default(),
                unsent,
                kind: ConnKind::Attach {
                    session: "abc".into(),
                    client: 2,
                    lagged: false,
                    close_after: true,
                },
            }],
            ..State::default()
        };
        let (back, arena) = decode(&encode(&state, &arena).unwrap()).unwrap();
        let live = back.sessions[0].live.as_ref().unwrap();
        assert_eq!(arena.get(live.pending), b"queued input");
        assert!(live.modes.alt_screen && live.modes.bracketed_paste);
        assert_eq!(live.modes.title.as_deref(), Some("title"));
        assert_eq!(back.sessions[0].stopping, Some(StopKind::Left));
        assert_eq!(arena.get(back.conns[0].unsent), [0, 1, 2, 255]);
        assert!(matches!(
            back.conns[0].kind,
            ConnKind::Attach {
                client: 2,
                close_after: true,
                ..
            }
        ));
        // A newer state's unknown fields do not stop an older reader.
        let mut value = serde_json::to_value(&back).unwrap();
        value["laterField"] = serde_json::json!(1);
        assert!(serde_json::from_value::<State>(value).is_ok());
    }
}
