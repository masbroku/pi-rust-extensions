//! A JSON-RPC 2.0 peer over newline-delimited JSON. Both sides of a connection can send requests,
//! responses, and notifications, as in the native extension protocol.
//!
//! For a handover the daemon suspends a peer, which then holds the requests and notifications
//! that arrive, and stops its tasks at byte boundaries: [`ReadEnd::Frozen`] and
//! [`WriteEnd::Frozen`] give back the stream halves with the bytes read but not handled and the
//! bytes not written yet.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

/// Longest accepted line. Session lists and transcripts stay far below it.
const MAX_LINE: usize = 16 << 20;
/// Bytes queued for the other side and not written yet. A side that stops reading, as a paused
/// `events | less`, is disconnected past this instead of growing memory without limit.
const MAX_BACKLOG: usize = 4 * MAX_LINE;

#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_params(err: impl fmt::Display) -> Self {
        Self::new(-32602, err.to_string())
    }

    pub fn internal(err: impl fmt::Display) -> Self {
        Self::new(-32603, err.to_string())
    }

    pub fn closed() -> Self {
        Self::new(-32000, "the connection closed")
    }

    fn from_json(value: &Value) -> Self {
        Self {
            code: value["code"].as_i64().unwrap_or(-32603),
            message: value["message"].as_str().unwrap_or("error").to_owned(),
        }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RpcError {}

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
/// The handler queues its reply before releasing any resources protecting the request.
pub type Handler = Arc<dyn Fn(String, Value, Reply) -> BoxFuture<()> + Send + Sync>;

pub struct Reply {
    id: Value,
    out: Outbox,
}

impl Reply {
    pub fn send(self, result: Result<Value, RpcError>) {
        self.out.send(response(&self.id, result).to_string());
    }
}

/// Receives notifications of the other side: `(method, params)`.
pub type Notes = mpsc::UnboundedSender<(String, Value)>;

/// The lines for the other side, counted until they are written.
#[derive(Clone)]
struct Outbox {
    tx: mpsc::UnboundedSender<String>,
    backlog: Arc<Backlog>,
}

struct Backlog {
    bytes: AtomicUsize,
    /// Cancelled when the other side fell too far behind; both tasks then end the connection.
    overflow: CancellationToken,
}

impl Outbox {
    /// Queues `line`; false when the connection closed or fell too far behind.
    fn send(&self, line: String) -> bool {
        if self.backlog.overflow.is_cancelled() {
            return false;
        }
        let size = line.len() + 1;
        if self.backlog.bytes.fetch_add(size, Ordering::Relaxed) + size > MAX_BACKLOG {
            self.backlog.overflow.cancel();
            return false;
        }
        self.tx.send(line).is_ok()
    }
}

type Pending = Mutex<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>;

#[derive(Clone)]
pub struct Peer {
    inner: Arc<Inner>,
    closed: watch::Receiver<bool>,
}

struct Inner {
    out: Outbox,
    pending: Pending,
    next: AtomicU64,
    handler: Option<Handler>,
    notes: Option<Notes>,
    gate: Mutex<Gate>,
}

/// Requests and notifications wait here while the peer is suspended.
#[derive(Default)]
struct Gate {
    suspended: bool,
    /// Whole lines, each with its newline.
    held: Vec<u8>,
}

/// Tokens that stop the tasks of a peer for a handover.
#[derive(Clone, Default)]
pub struct Stops {
    pub read: CancellationToken,
    pub write: CancellationToken,
}

/// What a peer carries over from a stopped one.
#[derive(Default)]
pub struct Carried {
    /// Bytes read from the other side and not handled, from the start of a line.
    pub unread: Vec<u8>,
    /// Bytes for the other side, written before any new message.
    pub unsent: Vec<u8>,
    /// The id of the next request this side sends.
    pub next_id: u64,
}

pub enum ReadEnd<R> {
    Closed,
    Frozen(FrozenRead<R>),
}

pub struct FrozenRead<R> {
    pub reader: R,
    pub unread: Vec<u8>,
    closed_tx: watch::Sender<bool>,
}

pub enum WriteEnd<W> {
    Closed,
    Frozen(FrozenWrite<W>),
}

pub struct FrozenWrite<W> {
    pub writer: W,
    pub unsent: Vec<u8>,
    rx: mpsc::UnboundedReceiver<String>,
    backlog: Arc<Backlog>,
}

pub struct Tasks<R, W> {
    pub read: JoinHandle<ReadEnd<R>>,
    pub write: JoinHandle<WriteEnd<W>>,
}

impl Peer {
    /// Starts the reader and writer tasks. Requests without a `handler` get `-32601`.
    pub fn start<R, W>(reader: R, writer: W, handler: Option<Handler>, notes: Option<Notes>) -> Peer
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let (peer, read, write) = Self::prepare(reader, writer, Carried::default(), handler, notes);
        peer.resume(read, write, Stops::default());
        peer
    }

    /// Allows registration and subscription setup before any buffered requests run.
    pub fn prepare<R, W>(
        reader: R,
        writer: W,
        carried: Carried,
        handler: Option<Handler>,
        notes: Option<Notes>,
    ) -> (Peer, FrozenRead<R>, FrozenWrite<W>) {
        let (tx, out_rx) = mpsc::unbounded_channel::<String>();
        let backlog = Arc::new(Backlog {
            bytes: AtomicUsize::new(carried.unsent.len()),
            overflow: CancellationToken::new(),
        });
        let (closed_tx, closed) = watch::channel(false);
        let inner = Arc::new(Inner {
            out: Outbox {
                tx,
                backlog: backlog.clone(),
            },
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(carried.next_id.max(1)),
            handler,
            notes,
            gate: Mutex::new(Gate::default()),
        });
        let read = FrozenRead {
            reader,
            unread: carried.unread,
            closed_tx,
        };
        let write = FrozenWrite {
            writer,
            unsent: carried.unsent,
            rx: out_rx,
            backlog,
        };
        (Peer { inner, closed }, read, write)
    }

    /// Starts the tasks of a frozen peer again, as when a handover was given up.
    pub fn resume<R, W>(
        &self,
        read: FrozenRead<R>,
        write: FrozenWrite<W>,
        stops: Stops,
    ) -> Tasks<R, W>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        Tasks {
            read: tokio::spawn(read_task(self.inner.clone(), read, stops.read)),
            write: tokio::spawn(write_task(write, stops.write)),
        }
    }

    /// Holds the requests and notifications that arrive; responses still reach their callers.
    pub fn suspend(&self) {
        self.inner.gate.lock().unwrap().suspended = true;
    }

    /// Ends a suspension that no freeze followed, handling the held messages in order.
    pub fn release(&self) {
        let mut gate = self.inner.gate.lock().unwrap();
        let held = std::mem::take(&mut gate.held);
        for line in held.split_inclusive(|b| *b == b'\n') {
            if let Ok(message) = serde_json::from_slice::<Value>(line) {
                self.inner.dispatch(message);
            }
        }
        gate.suspended = false;
    }

    /// The id of the next request this side sends.
    pub fn next_id(&self) -> u64 {
        self.inner.next.load(Ordering::Relaxed)
    }
}

async fn read_task<R: AsyncRead + Unpin>(
    inner: Arc<Inner>,
    frozen: FrozenRead<R>,
    stop: CancellationToken,
) -> ReadEnd<R> {
    let FrozenRead {
        mut reader,
        unread: mut buf,
        closed_tx,
    } = frozen;
    // The reader must not keep an abandoned panel's socket and subscription alive.
    let stopped = tokio::select! {
        _ = closed_tx.closed() => false,
        _ = inner.out.backlog.overflow.cancelled() => false,
        stopped = inner.read_lines(&mut reader, &mut buf, &stop) => stopped,
    };
    if stopped {
        let mut unread = std::mem::take(&mut inner.gate.lock().unwrap().held);
        unread.extend_from_slice(&buf);
        return ReadEnd::Frozen(FrozenRead {
            reader,
            unread,
            closed_tx,
        });
    }
    let pending: Vec<_> = inner.pending.lock().unwrap().drain().collect();
    for (_, tx) in pending {
        let _ = tx.send(Err(RpcError::closed()));
    }
    let _ = closed_tx.send(true);
    ReadEnd::Closed
}

impl Inner {
    /// Handles the lines of `buf` and of the reader until the end of the stream (false) or until
    /// `stop` (true). Then `buf` holds the start of a line that was not complete.
    async fn read_lines<R: AsyncRead + Unpin>(
        &self,
        reader: &mut R,
        buf: &mut Vec<u8>,
        stop: &CancellationToken,
    ) -> bool {
        let mut scanned = 0;
        loop {
            if let Some(at) = buf[scanned..].iter().position(|b| *b == b'\n') {
                let end = scanned + at + 1;
                self.handle_line(&buf[..end]);
                buf.drain(..end);
                scanned = 0;
                continue;
            }
            scanned = buf.len();
            if scanned > MAX_LINE {
                return false;
            }
            if buf.capacity() - buf.len() < 4096 {
                buf.reserve(16 * 1024);
            }
            tokio::select! {
                biased;
                _ = stop.cancelled() => return true,
                read = reader.read_buf(buf) => match read {
                    Ok(0) | Err(_) => {
                        // A last message without a newline.
                        if !buf.is_empty() {
                            let rest = std::mem::take(buf);
                            self.handle_line(&rest);
                        }
                        return false;
                    }
                    Ok(_) => {}
                },
            }
        }
    }

    fn handle_line(&self, line: &[u8]) {
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if message.get("method").is_none() {
            self.dispatch(message);
            return;
        }
        let mut gate = self.gate.lock().unwrap();
        if gate.suspended {
            gate.held.extend_from_slice(line);
            if !line.ends_with(b"\n") {
                gate.held.push(b'\n');
            }
            return;
        }
        // Under the gate, so a suspension that returns finds no request on its way in.
        self.dispatch(message);
    }

    fn dispatch(&self, mut message: Value) {
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let id = message.get("id").cloned().filter(|id| !id.is_null());
        match (method, id) {
            (Some(method), Some(id)) => {
                let params = message
                    .get_mut("params")
                    .map(Value::take)
                    .unwrap_or(Value::Null);
                let reply = Reply {
                    id,
                    out: self.out.clone(),
                };
                if let Some(handler) = &self.handler {
                    // Count work before the request leaves the gate.
                    tokio::spawn(handler(method, params, reply));
                } else {
                    reply.send(Err(RpcError::new(-32601, method)));
                }
            }
            (Some(method), None) => {
                if let Some(notes) = &self.notes {
                    let params = message
                        .get_mut("params")
                        .map(Value::take)
                        .unwrap_or(Value::Null);
                    let _ = notes.send((method, params));
                }
            }
            (None, Some(id)) => {
                let Some(id) = id.as_u64() else { return };
                let tx = self.pending.lock().unwrap().remove(&id);
                if let Some(tx) = tx {
                    let result = match message.get("error") {
                        Some(error) => Err(RpcError::from_json(error)),
                        None => Ok(message
                            .get_mut("result")
                            .map(Value::take)
                            .unwrap_or(Value::Null)),
                    };
                    let _ = tx.send(result);
                }
            }
            (None, None) => {}
        }
    }
}

impl Peer {
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let id = self.inner.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().unwrap().insert(id, tx);
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if self.is_closed() || !self.inner.out.send(line.to_string()) {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(RpcError::closed());
        }
        rx.await.unwrap_or_else(|_| Err(RpcError::closed()))
    }

    pub async fn call_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        match tokio::time::timeout(timeout, self.call(method, params)).await {
            Ok(result) => result,
            Err(_) => Err(RpcError::new(-32005, format!("{method} timed out"))),
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> bool {
        let line = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.inner.out.send(line.to_string())
    }

    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Resolves when the other side closed the connection.
    pub async fn closed(&self) {
        let mut closed = self.closed.clone();
        let _ = closed.wait_for(|closed| *closed).await;
    }
}

/// Writes the queued lines. Each write is cancel safe, so a stop knows which bytes went out.
async fn write_task<W: AsyncWrite + Unpin>(
    frozen: FrozenWrite<W>,
    stop: CancellationToken,
) -> WriteEnd<W> {
    let FrozenWrite {
        mut writer,
        unsent: mut buf,
        mut rx,
        backlog,
    } = frozen;
    let mut at = 0;
    loop {
        if at == buf.len() {
            buf.clear();
            at = 0;
            let _ = writer.flush().await;
            let line = tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                _ = backlog.overflow.cancelled() => return WriteEnd::Closed,
                line = rx.recv() => line,
            };
            let Some(line) = line else {
                let _ = writer.shutdown().await;
                return WriteEnd::Closed;
            };
            push_line(&mut buf, &line);
            while let Ok(more) = rx.try_recv() {
                push_line(&mut buf, &more);
            }
        }
        tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            _ = backlog.overflow.cancelled() => return WriteEnd::Closed,
            written = writer.write(&buf[at..]) => match written {
                Ok(0) | Err(_) => return WriteEnd::Closed,
                Ok(n) => {
                    at += n;
                    backlog.bytes.fetch_sub(n, Ordering::Relaxed);
                }
            },
        }
    }
    let mut unsent = buf.split_off(at);
    while let Ok(line) = rx.try_recv() {
        push_line(&mut unsent, &line);
    }
    WriteEnd::Frozen(FrozenWrite {
        writer,
        unsent,
        rx,
        backlog,
    })
}

fn push_line(buf: &mut Vec<u8>, line: &str) {
    buf.extend_from_slice(line.as_bytes());
    buf.push(b'\n');
}

/// Reads one JSON line before a [`Peer`] takes over the reader, as for `hello`.
pub async fn read_message<R: AsyncBufRead + Unpin>(
    reader: &mut R,
) -> std::io::Result<Option<Value>> {
    let mut line = Vec::new();
    let read = (&mut *reader)
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    if read == 0 {
        return Ok(None);
    }
    if line.len() > MAX_LINE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "line too long",
        ));
    }
    serde_json::from_slice(&line)
        .map(Some)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
}

pub async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &Value,
) -> std::io::Result<()> {
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    writer.write_all(&line).await?;
    writer.flush().await
}

pub fn response(id: &Value, result: Result<Value, RpcError>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(err) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": err.code, "message": err.message },
        }),
    }
}

/// The result of a response message, or its error.
pub fn into_result(mut message: Value) -> Result<Value, RpcError> {
    if let Some(error) = message.get("error") {
        return Err(RpcError::from_json(error));
    }
    Ok(message
        .get_mut("result")
        .map(Value::take)
        .unwrap_or(Value::Null))
}

#[cfg(test)]
#[path = "peer_tests.rs"]
mod tests;
