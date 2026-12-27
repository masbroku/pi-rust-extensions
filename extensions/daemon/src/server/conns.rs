//! The connections that a handover carries. Each connection registers once it is set up, and a
//! handover stops it in steps: [`ConnStops::read`], then [`ConnStops::absorb`] (attached
//! terminals keep pi's output in memory), then [`ConnStops::write`]. The connection then sends
//! its [`Frozen`] parts, which go on in place or in the next program image.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use pi_ext_sdk::CancellationToken;
use serde_json::Value;
use tokio::sync::{Notify, mpsc, oneshot};

use super::Daemon;
use super::conn::{ClientGuard, Ctx};
use super::methods::FrozenSub;
use super::session::{Out, Session};
use crate::ipc::{ServerReader, ServerWriter};
use crate::peer::{FrozenRead, FrozenWrite, Peer};
use crate::proto::ClientHello;

#[derive(Clone, Default)]
pub struct ConnStops {
    pub read: CancellationToken,
    /// Cancelled by the connection once its reader stopped and what it read was handled.
    pub read_done: CancellationToken,
    pub absorb: CancellationToken,
    pub write: CancellationToken,
}

#[cfg_attr(windows, allow(dead_code))]
pub struct Entry {
    pub peer: Option<Peer>,
    pub stops: ConnStops,
    pub frozen: oneshot::Receiver<Frozen>,
}

#[cfg_attr(windows, allow(dead_code))]
pub enum Frozen {
    Rpc(FrozenRpc),
    Bridge(FrozenBridge),
    Attach(FrozenAttach),
}

#[cfg_attr(windows, allow(dead_code))]
pub struct FrozenRpc {
    pub id: u64,
    pub ctx: Arc<Ctx>,
    pub client: ClientHello,
    pub read: FrozenRead<ServerReader>,
    pub write: FrozenWrite<ServerWriter>,
    pub subscription: Option<FrozenSub>,
    pub guard: ClientGuard,
}

#[cfg_attr(windows, allow(dead_code))]
pub struct FrozenBridge {
    pub id: u64,
    pub ctx: Arc<Ctx>,
    pub read: FrozenRead<ServerReader>,
    pub write: FrozenWrite<ServerWriter>,
    /// Status reports that arrived before the suspension and were not handled.
    pub notes: mpsc::UnboundedReceiver<(String, Value)>,
}

pub struct FrozenAttach {
    pub id: u64,
    pub session: Arc<Session>,
    pub client: u64,
    pub reader: ServerReader,
    pub unread: Vec<u8>,
    pub writer: ServerWriter,
    /// Encoded frames for the client.
    pub unsent: Vec<u8>,
    /// The connection ends once `unsent` is written.
    pub close_after: bool,
    pub rx: mpsc::Receiver<Out>,
    pub lagged: Arc<AtomicBool>,
    pub kick: Arc<Notify>,
    pub guard: ClientGuard,
}

impl Daemon {
    pub fn next_conn_id(&self) -> u64 {
        self.next_conn
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    /// Registers a connection that is set up; it sends its parts on the sender when frozen.
    pub fn register_conn(
        &self,
        id: u64,
        peer: Option<Peer>,
        stops: ConnStops,
    ) -> oneshot::Sender<Frozen> {
        let (tx, frozen) = oneshot::channel();
        let entry = Entry {
            peer,
            stops,
            frozen,
        };
        let mut conns = self.conns.lock().unwrap();
        // A hello already in progress may finish after the first peers were suspended.
        if self.busy.draining()
            && let Some(peer) = &entry.peer
        {
            peer.suspend();
        }
        conns.insert(id, entry);
        tx
    }

    #[cfg(unix)]
    pub fn peers(&self) -> Vec<Peer> {
        self.conns
            .lock()
            .unwrap()
            .values()
            .filter_map(|entry| entry.peer.clone())
            .collect()
    }

    pub fn unregister_conn(&self, id: u64) {
        self.conns.lock().unwrap().remove(&id);
    }
}
