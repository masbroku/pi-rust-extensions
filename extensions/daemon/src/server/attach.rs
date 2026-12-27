//! Attached terminals and stdio proxies: binary frames between a client and a session's pi.
//!
//! The writer joins queued output into frames and writes them with cancel-safe writes, so a
//! handover knows each byte that went out. While a handover freezes pi, the writer keeps pi's
//! output in memory instead of the socket, so a stalled client cannot hold the handover up.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use super::Daemon;
use super::conn::{ClientGuard, reply, unbuffer};
use super::conns::{ConnStops, Frozen, FrozenAttach};
use super::session::{Out, Session};
use crate::ipc::{ServerReader, ServerWriter};
use crate::peer::{self, RpcError};
use crate::proto::{Control, Hello, HelloReply, PROTOCOL_VERSION, codes, frame};

/// Largest output frame; queued chunks are joined up to it.
const FRAME_JOIN: usize = 64 * 1024;
/// Bytes encoded at once before they are written.
const BATCH: usize = 256 * 1024;

fn restarting() -> RpcError {
    RpcError::new(
        codes::RESTARTING,
        "the daemon moves to a new program; try again",
    )
}

pub async fn serve(
    daemon: Arc<Daemon>,
    hello: Hello,
    id: Value,
    reader: BufReader<ServerReader>,
    mut writer: ServerWriter,
) {
    let fail = |err: RpcError| peer::response(&id, Err(err));
    let Some(request) = hello.attach.clone() else {
        let err = RpcError::invalid_params("attach mode needs `attach`");
        let _ = peer::write_message(&mut writer, &fail(err)).await;
        return;
    };
    let session = match daemon.find(&request.session) {
        Ok(session) => session,
        Err(err) => {
            let _ = peer::write_message(&mut writer, &fail(err)).await;
            return;
        }
    };
    let policy = daemon.config().size_policy;
    // A session created with `waitPid` starts once the old pi exited. A handover does not wait
    // for these waits; the client tries again once it is done.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(16);
    while !session.is_live()
        && session.lock().info.state == crate::proto::State::Starting
        && tokio::time::Instant::now() < deadline
    {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            _ = daemon.busy.until_draining() => {
                let _ = peer::write_message(&mut writer, &fail(restarting())).await;
                return;
            }
        }
    }
    // A client that reaches a pi on its way out would lose it a moment later. It gets the error
    // below once pi exited, and can start the conversation again.
    tokio::select! {
        biased;
        _ = session.stopped() => {}
        _ = daemon.busy.until_draining() => {
            let _ = peer::write_message(&mut writer, &fail(restarting())).await;
            return;
        }
    }
    let Some(new_client) =
        session.add_client(&hello.client, request.cols, request.rows, request.read_only)
    else {
        let info = session.info();
        let err = if session.lock().stopping.is_some() {
            // Not BAD_STATE: another try would only wait again.
            RpcError::internal(format!("{} is still stopping", info.label()))
        } else {
            RpcError::new(
                codes::BAD_STATE,
                format!(
                    "{} is {}; revive it to attach",
                    info.label(),
                    info.state.label()
                ),
            )
        };
        let _ = peer::write_message(&mut writer, &fail(err)).await;
        return;
    };
    let client = new_client.id;
    let answer = HelloReply {
        protocol: PROTOCOL_VERSION,
        daemon: daemon.info(),
        session: Some(session.info()),
    };
    if !reply(&mut writer, &id, &answer).await {
        session.remove_client(client, policy);
        return;
    }
    let guard = ClientGuard::new(&daemon);
    // Two writers would mix their messages on pi's stdin, so the newest connection replaces an
    // older one, such as one left behind by a dropped SSH connection.
    if !session.is_pty() {
        session.detach_clients("another connection took over", Some(client));
    }
    daemon.updated(&session);
    daemon.emit(
        "client.attached",
        Some(&session.id),
        json!({ "client": client, "name": hello.client.name, "readOnly": request.read_only }),
    );
    session.redraw(policy);
    let (reader, unread) = unbuffer(reader);
    let conn = FrozenAttach {
        id: daemon.next_conn_id(),
        session,
        client,
        reader,
        unread,
        writer,
        unsent: Vec::new(),
        close_after: false,
        rx: new_client.rx,
        lagged: new_client.lagged,
        kick: new_client.kick,
        guard,
    };
    run(daemon, conn);
}

/// Relays the frames of an attached client, a new one or one that a handover carried or froze.
pub fn run(daemon: Arc<Daemon>, conn: FrozenAttach) {
    let FrozenAttach {
        id,
        session,
        client,
        reader,
        unread,
        writer,
        unsent,
        close_after,
        rx,
        lagged,
        kick,
        guard,
    } = conn;
    let stops = ConnStops::default();
    let frozen_tx = daemon.register_conn(id, None, stops.clone());
    tokio::spawn(async move {
        let writer_stop = CancellationToken::new();
        let mut send = tokio::spawn(write_frames(
            session.clone(),
            client,
            rx,
            lagged.clone(),
            writer,
            daemon.clone(),
            (unsent, close_after),
            stops.absorb.clone(),
            writer_stop.clone(),
        ));
        let reader = frame::Reader::with_buffer(reader, unread);
        let mut receive = tokio::spawn(read_frames(
            session.clone(),
            client,
            reader,
            daemon.clone(),
            stops.read.clone(),
        ));
        // The writer ends when pi exits or the daemon detaches the client, after its last message;
        // the reader ends when the client detaches or leaves, and then nothing is left to send.
        let read_frozen = tokio::select! {
            _ = &mut send => {
                receive.abort();
                None
            }
            read = &mut receive => match read {
                Ok(Read::Frozen(reader, unread)) => Some((reader, unread)),
                _ => {
                    send.abort();
                    None
                }
            },
            _ = kick.notified() => {
                // The writer gets a moment to deliver the reason; a stalled client loses it.
                if tokio::time::timeout(Duration::from_secs(2), &mut send).await.is_err() {
                    send.abort();
                }
                receive.abort();
                None
            }
        };
        stops.read_done.cancel();
        if let Some((reader, unread)) = read_frozen {
            let sent = tokio::select! {
                biased;
                _ = stops.write.cancelled() => {
                    writer_stop.cancel();
                    send.await.ok()
                }
                sent = &mut send => sent.ok(),
            };
            if let Some(Write::Frozen {
                writer,
                unsent,
                close_after,
                rx,
            }) = sent
            {
                let frozen = FrozenAttach {
                    id,
                    session: session.clone(),
                    client,
                    reader,
                    unread,
                    writer,
                    unsent,
                    close_after,
                    rx,
                    lagged,
                    kick,
                    guard,
                };
                if frozen_tx.send(Frozen::Attach(frozen)).is_ok() {
                    return;
                }
            }
        }
        daemon.unregister_conn(id);
        session.remove_client(client, daemon.config().size_policy);
        daemon.updated(&session);
        daemon.emit(
            "client.detached",
            Some(&session.id),
            json!({ "client": client }),
        );
        daemon.stop_if_left(&session);
    });
}

enum Read {
    Left,
    Frozen(ServerReader, Vec<u8>),
}

async fn read_frames(
    session: Arc<Session>,
    client: u64,
    mut reader: frame::Reader<ServerReader>,
    daemon: Arc<Daemon>,
    stop: CancellationToken,
) -> Read {
    loop {
        let next = tokio::select! {
            biased;
            _ = stop.cancelled() => None,
            next = reader.next() => Some(next),
        };
        let Some(next) = next else {
            let (reader, unread) = reader.into_parts();
            return Read::Frozen(reader, unread);
        };
        let (kind, payload) = match next {
            Ok(Some(frame)) => frame,
            Ok(None) | Err(_) => return Read::Left,
        };
        match kind {
            frame::INPUT => session.input(client, payload, daemon.config().size_policy),
            frame::RESIZE => {
                if let Some((cols, rows)) = frame::parse_resize(&payload) {
                    session.resize_client(client, cols, rows, daemon.config().size_policy);
                }
            }
            frame::CONTROL => {
                if let Ok(Control::Detach) = serde_json::from_slice::<Control>(&payload) {
                    return Read::Left;
                }
            }
            _ => {}
        }
    }
}

enum Write {
    Closed,
    Frozen {
        writer: ServerWriter,
        unsent: Vec<u8>,
        close_after: bool,
        rx: mpsc::Receiver<Out>,
    },
}

/// Frames for the client, joined in one buffer.
struct Batch {
    buf: Vec<u8>,
    /// Where the output frame that more output may join starts.
    open: Option<usize>,
    closing: bool,
}

impl Batch {
    fn push(&mut self, out: Out) {
        if self.closing {
            return;
        }
        match out {
            Out::Data(chunk) => {
                if let Some(at) = self.open {
                    let len = self.buf.len() - at - 5;
                    if len + chunk.len() <= FRAME_JOIN {
                        self.buf.extend_from_slice(&chunk);
                        let len = (len + chunk.len()) as u32;
                        self.buf[at + 1..at + 5].copy_from_slice(&len.to_be_bytes());
                        return;
                    }
                }
                self.open = Some(self.buf.len());
                frame::encode(frame::OUTPUT, &chunk, &mut self.buf);
            }
            Out::Control(control) => {
                self.open = None;
                if let Ok(payload) = serde_json::to_vec(&control) {
                    frame::encode(frame::CONTROL, &payload, &mut self.buf);
                }
            }
            Out::Close => {
                self.open = None;
                self.closing = true;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn write_frames(
    session: Arc<Session>,
    client: u64,
    mut rx: mpsc::Receiver<Out>,
    lagged: Arc<AtomicBool>,
    mut writer: ServerWriter,
    daemon: Arc<Daemon>,
    (unsent, close_after): (Vec<u8>, bool),
    absorb: CancellationToken,
    stop: CancellationToken,
) -> Write {
    let mut batch = Batch {
        buf: unsent,
        open: None,
        closing: close_after,
    };
    let mut at = 0;
    let absorbing = loop {
        if at == batch.buf.len() {
            batch.buf.clear();
            batch.open = None;
            at = 0;
            if batch.closing {
                break false;
            }
            if lagged.load(Ordering::Relaxed) && rx.is_empty() {
                lagged.store(false, Ordering::Relaxed);
                session.resync(client, daemon.config().size_policy);
            }
            let out = tokio::select! {
                biased;
                _ = absorb.cancelled() => break true,
                out = rx.recv() => out,
            };
            let Some(out) = out else { break false };
            batch.push(out);
            while batch.buf.len() < BATCH && !batch.closing {
                match rx.try_recv() {
                    Ok(out) => batch.push(out),
                    Err(_) => break,
                }
            }
            continue;
        }
        tokio::select! {
            biased;
            _ = absorb.cancelled() => break true,
            written = writer.write(&batch.buf[at..]) => match written {
                Ok(0) | Err(_) => return Write::Closed,
                Ok(n) => at += n,
            },
        }
    };
    if !absorbing {
        let _ = writer.flush().await;
        let _ = writer.shutdown().await;
        return Write::Closed;
    }
    // pi may still write while the handover freezes it; its output waits here.
    let mut batch = Batch {
        buf: batch.buf.split_off(at),
        open: None,
        closing: batch.closing,
    };
    loop {
        let out = tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            out = rx.recv() => out,
        };
        match out {
            Some(out) => batch.push(out),
            None => break,
        }
    }
    while let Ok(out) = rx.try_recv() {
        batch.push(out);
    }
    Write::Frozen {
        writer,
        unsent: batch.buf,
        close_after: batch.closing,
        rx,
    }
}
