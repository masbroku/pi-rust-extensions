//! One connection: `hello`, then RPC requests, a bridge, or an attached terminal
//! ([`super::attach`]). Steady connections register in [`super::conns`] so a handover can carry
//! them.

use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use serde_json::{Value, json};
use tokio::io::BufReader;
use tokio::sync::mpsc;

use super::busy::Hold;
use super::conns::{ConnStops, Frozen, FrozenBridge, FrozenRpc};
use super::methods::{self, FrozenSub, Subscription};
use super::session::Session;
use super::{Daemon, dlog};
use crate::ipc::{Accepted, ServerReader, ServerWriter};
use crate::peer::{self, Carried, Handler, Peer, ReadEnd, RpcError, Stops, WriteEnd};
use crate::proto::{
    ClientHello, ConnMode, Hello, HelloReply, PROTOCOL_VERSION, StatusUpdate, codes, methods as m,
};
use crate::util;

/// What the methods of one connection know about it.
pub struct Ctx {
    pub daemon: Arc<Daemon>,
    pub peer: OnceLock<Peer>,
    /// Cancelled when the connection closes; ends its event subscription.
    pub closed: CancellationToken,
    pub subscription: std::sync::Mutex<Option<Subscription>>,
    /// The session of a bridge connection.
    pub session: Option<Arc<Session>>,
    pub conn: u64,
}

impl Ctx {
    pub fn new(daemon: &Arc<Daemon>, session: Option<Arc<Session>>, conn: u64) -> Arc<Ctx> {
        Arc::new(Ctx {
            daemon: daemon.clone(),
            peer: OnceLock::new(),
            closed: CancellationToken::new(),
            subscription: std::sync::Mutex::new(None),
            session,
            conn,
        })
    }
}

/// Counts a connected client while it lives.
pub struct ClientGuard(Arc<Daemon>);

impl ClientGuard {
    pub fn new(daemon: &Arc<Daemon>) -> ClientGuard {
        daemon.clients.fetch_add(1, Ordering::Relaxed);
        ClientGuard(daemon.clone())
    }
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.clients.fetch_sub(1, Ordering::Relaxed);
    }
}

pub async fn handle(daemon: Arc<Daemon>, conn: Accepted, _setup: Hold) {
    let mut reader = BufReader::new(conn.reader);
    let mut writer = conn.writer;
    let message =
        match tokio::time::timeout(Duration::from_secs(5), peer::read_message(&mut reader)).await {
            Ok(Ok(Some(message))) => message,
            _ => return,
        };
    let id = message.get("id").cloned().unwrap_or(json!(0));
    let hello = match check_hello(&daemon, &message, conn.same_user) {
        Ok(hello) => hello,
        Err(err) => {
            let _ = peer::write_message(&mut writer, &peer::response(&id, Err(err))).await;
            return;
        }
    };
    daemon.update_for(&hello.client);
    match hello.mode {
        ConnMode::Rpc => serve_rpc(daemon, hello, id, reader, writer).await,
        ConnMode::Bridge => serve_bridge(daemon, hello, id, reader, writer).await,
        ConnMode::Attach => super::attach::serve(daemon, hello, id, reader, writer).await,
    }
}

fn check_hello(daemon: &Daemon, message: &Value, same_user: bool) -> Result<Hello, RpcError> {
    if message.get("method").and_then(Value::as_str) != Some(m::HELLO) {
        return Err(RpcError::new(
            codes::PROTOCOL,
            "the first request must be hello",
        ));
    }
    let hello: Hello = serde_json::from_value(message.get("params").cloned().unwrap_or_default())
        .map_err(RpcError::invalid_params)?;
    if hello.protocol != PROTOCOL_VERSION {
        return Err(RpcError::new(
            codes::PROTOCOL,
            format!(
                "the daemon speaks protocol {PROTOCOL_VERSION}, the client {}; restart the daemon with `pi-rust-ext daemon restart`",
                hello.protocol
            ),
        ));
    }
    let token_ok = hello
        .token
        .as_deref()
        .is_some_and(|token| util::constant_time_eq(token.as_bytes(), daemon.token.as_bytes()));
    if !same_user && !token_ok {
        return Err(RpcError::new(
            codes::UNAUTHORIZED,
            "a valid daemon token is required",
        ));
    }
    Ok(hello)
}

/// Keep the request counted until even the handover acknowledgement is queued.
fn handler(ctx: &Arc<Ctx>) -> Handler {
    // Ctx owns this peer. A strong reference back would keep its writer open after EOF.
    let ctx = Arc::downgrade(ctx);
    Arc::new(move |method, params, reply| {
        let Some(ctx) = ctx.upgrade() else {
            return Box::pin(async move { reply.send(Err(RpcError::closed())) });
        };
        let hold = ctx.daemon.busy.hold();
        Box::pin(async move {
            let _hold = hold;
            reply.send(methods::call(&ctx, &method, params).await);
        })
    })
}

pub async fn reply(writer: &mut ServerWriter, id: &Value, reply: &HelloReply) -> bool {
    let result = serde_json::to_value(reply).map_err(RpcError::internal);
    peer::write_message(writer, &peer::response(id, result))
        .await
        .is_ok()
}

/// The bytes that the `hello` reader took beyond the `hello`, and the stream.
pub fn unbuffer(reader: BufReader<ServerReader>) -> (ServerReader, Vec<u8>) {
    let unread = reader.buffer().to_vec();
    (reader.into_inner(), unread)
}

async fn serve_rpc(
    daemon: Arc<Daemon>,
    hello: Hello,
    id: Value,
    reader: BufReader<ServerReader>,
    mut writer: ServerWriter,
) {
    let answer = HelloReply {
        protocol: PROTOCOL_VERSION,
        daemon: daemon.info(),
        session: None,
    };
    if !reply(&mut writer, &id, &answer).await {
        return;
    }
    let guard = ClientGuard::new(&daemon);
    let ctx = Ctx::new(&daemon, None, daemon.next_conn_id());
    let (reader, unread) = unbuffer(reader);
    let carried = Carried {
        unread,
        ..Carried::default()
    };
    start_rpc(ctx, hello.client, reader, writer, carried, guard, None);
}

/// Serves the requests of an RPC connection, a new one or one that a handover carried.
pub fn start_rpc(
    ctx: Arc<Ctx>,
    client: ClientHello,
    reader: ServerReader,
    writer: ServerWriter,
    carried: Carried,
    guard: ClientGuard,
    subscription: Option<FrozenSub>,
) {
    let (peer, read, write) = Peer::prepare(reader, writer, carried, Some(handler(&ctx)), None);
    let _ = ctx.peer.set(peer);
    resume_rpc(FrozenRpc {
        id: ctx.conn,
        ctx,
        client,
        read,
        write,
        subscription,
        guard,
    });
}

pub fn resume_rpc(conn: FrozenRpc) {
    let FrozenRpc {
        ctx,
        client,
        read,
        write,
        subscription,
        guard,
        ..
    } = conn;
    let Some(peer) = ctx.peer.get().cloned() else {
        return;
    };
    let daemon = ctx.daemon.clone();
    let stops = ConnStops::default();
    let frozen_tx = daemon.register_conn(ctx.conn, Some(peer.clone()), stops.clone());
    if let Some(subscription) = subscription {
        methods::resume_subscription(&ctx, subscription);
    }
    let peer_stops = Stops {
        read: stops.read.clone(),
        ..Stops::default()
    };
    let peer_write = peer_stops.write.clone();
    let tasks = peer.resume(read, write, peer_stops);
    tokio::spawn(async move {
        let freeze = tokio::select! {
            biased;
            _ = peer.closed() => false,
            _ = stops.read.cancelled() => true,
        };
        if freeze {
            let read = tasks.read.await;
            stops.read_done.cancel();
            if let Ok(ReadEnd::Frozen(read)) = read {
                stops.write.cancelled().await;
                let subscription = methods::freeze_subscription(&ctx).await;
                peer_write.cancel();
                if let Ok(WriteEnd::Frozen(write)) = tasks.write.await {
                    let frozen = FrozenRpc {
                        id: ctx.conn,
                        ctx: ctx.clone(),
                        client,
                        read,
                        write,
                        subscription,
                        guard,
                    };
                    if frozen_tx.send(Frozen::Rpc(frozen)).is_ok() {
                        return;
                    }
                    // The handover is gone; the connection ends here.
                }
            }
        }
        stops.read_done.cancel();
        ctx.closed.cancel();
        daemon.unregister_conn(ctx.conn);
    });
}

/// The extension inside a session's pi. It reports status (`bridge.status`) and answers prompts,
/// aborts, notices, and transcripts.
async fn serve_bridge(
    daemon: Arc<Daemon>,
    hello: Hello,
    id: Value,
    reader: BufReader<ServerReader>,
    mut writer: ServerWriter,
) {
    let Some(request) = hello.bridge.clone() else {
        let err = RpcError::invalid_params("bridge mode needs `bridge`");
        let _ = peer::write_message(&mut writer, &peer::response(&id, Err(err))).await;
        return;
    };
    let session = match accept_bridge(&daemon, &request) {
        Ok(session) => session,
        Err(err) => {
            let _ = peer::write_message(&mut writer, &peer::response(&id, Err(err))).await;
            return;
        }
    };
    let answer = HelloReply {
        protocol: PROTOCOL_VERSION,
        daemon: daemon.info(),
        session: Some(session.info()),
    };
    if !reply(&mut writer, &id, &answer).await {
        return;
    }
    let ctx = Ctx::new(&daemon, Some(session), daemon.next_conn_id());
    let (reader, unread) = unbuffer(reader);
    let carried = Carried {
        unread,
        ..Carried::default()
    };
    start_bridge(ctx, reader, writer, carried);
}

pub fn start_bridge(ctx: Arc<Ctx>, reader: ServerReader, writer: ServerWriter, carried: Carried) {
    let (notes_tx, notes) = mpsc::unbounded_channel();
    let (peer, read, write) =
        Peer::prepare(reader, writer, carried, Some(handler(&ctx)), Some(notes_tx));
    if let Some(session) = &ctx.session {
        let mut inner = session.lock();
        inner.bridge = Some(peer.clone());
        inner.bridge_conn = ctx.conn;
        inner.info.bridge = true;
        drop(inner);
        ctx.daemon.updated(session);
    }
    let _ = ctx.peer.set(peer);
    resume_bridge(FrozenBridge {
        id: ctx.conn,
        ctx,
        read,
        write,
        notes,
    });
}

pub fn resume_bridge(conn: FrozenBridge) {
    let FrozenBridge {
        ctx,
        read,
        write,
        notes: mut notes_rx,
        ..
    } = conn;
    let daemon = ctx.daemon.clone();
    let (Some(peer), Some(session)) = (ctx.peer.get().cloned(), ctx.session.clone()) else {
        return;
    };
    let stops = ConnStops::default();
    let frozen_tx = daemon.register_conn(ctx.conn, Some(peer.clone()), stops.clone());
    let peer_stops = Stops {
        read: stops.read.clone(),
        ..Stops::default()
    };
    let peer_write = peer_stops.write.clone();
    let tasks = peer.resume(read, write, peer_stops);
    tokio::spawn(async move {
        let freeze = loop {
            tokio::select! {
                biased;
                note = notes_rx.recv() => match note {
                    Some((method, params)) => on_note(&daemon, &session, &method, params),
                    None => break false,
                },
                _ = peer.closed() => break false,
                _ = stops.read.cancelled() => break true,
            }
        };
        if freeze {
            let read = tasks.read.await;
            // No report comes after the reader stopped; the ones before it count now.
            while let Ok((method, params)) = notes_rx.try_recv() {
                on_note(&daemon, &session, &method, params);
            }
            stops.read_done.cancel();
            if let Ok(ReadEnd::Frozen(read)) = read {
                stops.write.cancelled().await;
                peer_write.cancel();
                if let Ok(WriteEnd::Frozen(write)) = tasks.write.await {
                    let frozen = FrozenBridge {
                        id: ctx.conn,
                        ctx: ctx.clone(),
                        read,
                        write,
                        notes: notes_rx,
                    };
                    if frozen_tx.send(Frozen::Bridge(frozen)).is_ok() {
                        return;
                    }
                }
            }
        }
        stops.read_done.cancel();
        ctx.closed.cancel();
        daemon.unregister_conn(ctx.conn);
        let mut inner = session.lock();
        if inner.bridge_conn == ctx.conn {
            inner.bridge = None;
            inner.info.bridge = false;
            drop(inner);
            daemon.updated(&session);
        }
    });
}

fn on_note(daemon: &Arc<Daemon>, session: &Arc<Session>, method: &str, params: Value) {
    if method != m::BRIDGE_STATUS {
        return;
    }
    match serde_json::from_value::<StatusUpdate>(params) {
        Ok(update) => on_status(daemon, session, update),
        Err(err) => dlog!("session {}: bad bridge.status: {err}", session.id),
    }
}

/// The session of a bridge `hello`. The token proves the environment; the parent pid tells the
/// session's own pi from nested pi processes (subagents) that inherited it. A wrapper script may
/// stand between the daemon and pi, so while no bridge is connected, the first one is accepted.
fn accept_bridge(
    daemon: &Daemon,
    request: &crate::proto::BridgeHello,
) -> Result<Arc<Session>, RpcError> {
    let session = daemon
        .sessions()
        .into_iter()
        .find(|s| s.id == request.session)
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such session"))?;
    let inner = session.lock();
    if inner.token.is_empty()
        || !util::constant_time_eq(inner.token.as_bytes(), request.token.as_bytes())
    {
        return Err(RpcError::new(codes::UNAUTHORIZED, "wrong session token"));
    }
    if inner.live.is_none() {
        return Err(RpcError::new(
            codes::BAD_STATE,
            "the session is not running",
        ));
    }
    let own = inner.info.pid == Some(request.parent_pid);
    let free = inner.bridge.as_ref().is_none_or(Peer::is_closed);
    if !own && !free {
        return Err(RpcError::new(
            codes::BAD_STATE,
            "another pi of this session reports to the daemon",
        ));
    }
    drop(inner);
    Ok(session)
}

fn on_status(daemon: &Arc<Daemon>, session: &Arc<Session>, update: StatusUpdate) {
    let raised = session.apply_status(update);
    daemon.updated(session);
    if let Some((kind, text)) = raised {
        let info = session.info();
        daemon.emit(
            "attention",
            Some(&session.id),
            json!({ "kind": kind, "name": info.label(), "text": text, "cwd": info.cwd, "state": info.state }),
        );
    }
}

/// `sessions.send` without a bridge, or with `mode: keys`: types the text, then Enter apart from
/// it, so the TUI does not take the Enter as part of a paste.
pub async fn type_into(session: &Session, text: &str) -> Result<(), RpcError> {
    let text = text.trim_end_matches(['\r', '\n']);
    let mut bytes = Vec::with_capacity(text.len() + 12);
    if text.contains('\n') && session.bracketed_paste() {
        bytes.extend_from_slice(b"\x1b[200~");
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
    } else {
        bytes.extend_from_slice(text.as_bytes());
    }
    let not_running = || RpcError::new(codes::BAD_STATE, "the session is not running");
    if !bytes.is_empty() && !session.type_text(bytes) {
        return Err(not_running());
    }
    tokio::time::sleep(Duration::from_millis(40)).await;
    if session.type_text(b"\r".to_vec()) {
        Ok(())
    } else {
        Err(not_running())
    }
}
