//! Live handover: the daemon replaces its program image in place, with `execve`, and keeps
//! every pi process, connection, and queued byte.
//!
//! The process id stays, so pi processes stay its children and the login service sees no exit.
//! The steps:
//!
//! 1. Suspend: peers hold new requests; accepts wait in the listen queue.
//! 2. Drain: requests, connection setups, and stops finish (at most [`DRAIN`]).
//! 3. Freeze: client input stops, pi's output stops at a byte boundary and waits in memory, then
//!    event queues and writers stop.
//! 4. Hand over: the state and the descriptors go to [`channel`], and the new image starts with
//!    `serve --handover` ([`restore`]).
//!
//! When a step fails, everything thaws and the daemon goes on as it was.

mod channel;
mod restore;
mod state;

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use self::state::{Arena, ConnKind, ConnState, LiveState, SessionState, State};
use super::conns::Frozen;
use super::{Daemon, HandoverRequest, attach, conn, dlog, notify};
use crate::ipc::Listener;
use crate::proto::Event;
use crate::pty::pump::{self, Pump};
use crate::util::now_ms;

pub use restore::take_over;

/// How long requests and stops may take to finish before a handover gives up.
const DRAIN: Duration = Duration::from_secs(30);
/// How long pi's output may take to stop at a byte boundary.
const PARK: Duration = Duration::from_secs(10);

/// What a freeze stopped.
struct Freeze {
    conns: Vec<Frozen>,
    pumps: Vec<Pump>,
    notifier: Option<(tokio::sync::broadcast::Receiver<Event>, Vec<Event>)>,
    problem: Option<String>,
}

/// Hands the daemon over to `request.exe`. Returns only when the handover was given up, with
/// the reason; the daemon then runs as before.
pub async fn run(
    daemon: &Arc<Daemon>,
    listener: &Listener,
    lock: &std::fs::File,
    request: HandoverRequest,
) -> String {
    let begun = now_ms();
    if !daemon.busy.begin() {
        return "a handover runs already".into();
    }
    dlog!(
        "handing over to {} ({})",
        request.exe.display(),
        request.reason
    );
    for peer in daemon.peers() {
        peer.suspend();
    }
    if let Err(left) = daemon.busy.idle(DRAIN).await {
        release(daemon);
        return format!(
            "{left} requests or stops did not finish within {} seconds",
            DRAIN.as_secs()
        );
    }
    let freeze = freeze(daemon).await;
    let reason = match &freeze.problem {
        Some(problem) => problem.clone(),
        None if daemon.shutdown.is_cancelled() => "the daemon stops".into(),
        None => match exec(daemon, listener, lock, &freeze, &request, begun) {
            Ok(never) => match never {},
            Err(err) => err,
        },
    };
    thaw(daemon, freeze);
    release(daemon);
    reason
}

fn release(daemon: &Daemon) {
    daemon.busy.end();
    for peer in daemon.peers() {
        peer.release();
    }
}

async fn freeze(daemon: &Arc<Daemon>) -> Freeze {
    let entries: Vec<_> = std::mem::take(&mut *daemon.conns.lock().unwrap())
        .into_values()
        .collect();
    for entry in &entries {
        entry.stops.read.cancel();
    }
    // Input and status reports that the readers took are handled before the event loop stops.
    let read = entries
        .iter()
        .map(|entry| entry.stops.read_done.cancelled());
    let mut problem = None;
    if tokio::time::timeout(PARK, futures_all(read)).await.is_err() {
        problem = Some("a connection did not stop reading in time".to_owned());
    }
    for entry in &entries {
        entry.stops.absorb.cancel();
    }
    let pumps: Vec<Pump> = daemon
        .sessions()
        .iter()
        .filter_map(|session| {
            let inner = session.lock();
            inner.live.as_ref().map(|live| live.input.pump().clone())
        })
        .collect();
    for pump in &pumps {
        pump.request_freeze();
    }
    if let Err(err) = pump::raise_wake() {
        problem.get_or_insert(err.to_string());
    }
    let parking = pumps.clone();
    let parked = tokio::task::spawn_blocking(move || {
        let deadline = Instant::now() + PARK;
        parking.iter().all(|pump| pump.wait_frozen(deadline))
    })
    .await
    .unwrap_or(false);
    if !parked {
        problem.get_or_insert_with(|| "pi's output did not stop in time".into());
    }
    let notifier = notify::freeze(daemon).await;
    if notifier.is_none() {
        problem.get_or_insert_with(|| "the event loop did not stop".into());
    }
    for entry in &entries {
        entry.stops.write.cancel();
    }
    let mut conns = Vec::with_capacity(entries.len());
    for entry in entries {
        // A connection that ended meanwhile sends nothing.
        match tokio::time::timeout(PARK, entry.frozen).await {
            Ok(Ok(frozen)) => conns.push(frozen),
            Ok(Err(_)) => {}
            Err(_) => {
                problem.get_or_insert_with(|| "a connection did not stop writing in time".into());
            }
        }
    }
    Freeze {
        conns,
        pumps,
        notifier,
        problem,
    }
}

/// Waits for all of `futures`.
async fn futures_all<F: std::future::Future<Output = ()>>(futures: impl Iterator<Item = F>) {
    for future in futures {
        future.await;
    }
}

/// Lets everything go on after a freeze that no new image took over.
fn thaw(daemon: &Arc<Daemon>, freeze: Freeze) {
    pump::clear_wake();
    for pump in &freeze.pumps {
        pump.thaw();
    }
    match freeze.notifier {
        Some((events, left)) => notify::start(daemon, events, left),
        None => notify::start(daemon, daemon.bus.subscribe(), Vec::new()),
    }
    for frozen in freeze.conns {
        match frozen {
            Frozen::Rpc(frozen) => conn::resume_rpc(frozen),
            Frozen::Bridge(frozen) => conn::resume_bridge(frozen),
            Frozen::Attach(frozen) => attach::run(daemon.clone(), frozen),
        }
    }
}

enum Never {}

/// Writes the state and replaces this program image. Returns only on failure.
fn exec(
    daemon: &Arc<Daemon>,
    listener: &Listener,
    lock: &std::fs::File,
    freeze: &Freeze,
    request: &HandoverRequest,
    begun: u64,
) -> Result<Never, String> {
    daemon.persist();
    let (bytes, fds) = capture(daemon, listener, lock, freeze, request, begun)
        .map_err(|err| format!("cannot capture the state: {err}"))?;
    let rx = channel::send(&bytes, &fds, &daemon.paths.dir)
        .map_err(|err| format!("cannot write the state: {err}"))?;
    drop(fds);
    let stdin = rustix::stdio::stdin()
        .try_clone_to_owned()
        .map_err(|err| err.to_string())?;
    rustix::stdio::dup2_stdin(&rx).map_err(|err| err.to_string())?;
    dlog!(
        "{} {} takes over ({} sessions, {} connections)",
        request.exe.display(),
        crate::NAME,
        daemon.sessions().len(),
        freeze.conns.len()
    );
    let mut command = std::process::Command::new(&request.exe);
    if let Some(dir) = crate::paths::custom_state_dir() {
        command.env("PI_DAEMON_DIR", dir);
    }
    let err = command
        .args([
            crate::NAME,
            "serve",
            "--launched-by",
            &daemon.launched_by,
            "--handover",
        ])
        .exec();
    let _ = rustix::stdio::dup2_stdin(&stdin);
    Err(format!("cannot run {}: {err}", request.exe.display()))
}

fn null(write: bool) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(!write)
        .write(write)
        .open("/dev/null")
}

fn capture(
    daemon: &Daemon,
    listener: &Listener,
    lock: &std::fs::File,
    freeze: &Freeze,
    request: &HandoverRequest,
    begun: u64,
) -> std::io::Result<(Vec<u8>, Vec<OwnedFd>)> {
    let mut fds: Vec<OwnedFd> = Vec::new();
    let mut add = |fd: std::os::fd::BorrowedFd<'_>| -> std::io::Result<usize> {
        fds.push(fd.try_clone_to_owned()?);
        Ok(fds.len() - 1)
    };
    // Fixed positions, so a new image that cannot read the state still has these.
    let stdin = add(rustix::stdio::stdin())?;
    let lock = add(lock.as_fd())?;
    let listener = add(listener.fd())?;
    let mut arena = Arena::default();
    let mut sessions = Vec::new();
    for session in daemon.sessions() {
        let (generation, next_client) = session.counters();
        let inner = session.lock();
        let live = match &inner.live {
            Some(live) => {
                let pump = live.input.pump();
                let (output, input) = pump.fds();
                // A side that pi closed goes on closed: reads end, writes go nowhere.
                let output = match output {
                    Some(fd) => add(fd.as_fd())?,
                    None => add(null(false)?.as_fd())?,
                };
                let input = match (pump.one_fd(), input) {
                    (true, _) => None,
                    (false, Some(fd)) => Some(add(fd.as_fd())?),
                    (false, None) => Some(add(null(true)?.as_fd())?),
                };
                Some(LiveState {
                    generation: live.generation,
                    pty: live.pty,
                    size: live.size,
                    output_seq: live.output_seq,
                    modes: live.modes.clone(),
                    output,
                    input,
                    pending: arena.put(&pump.pending_input()),
                })
            }
            None => None,
        };
        sessions.push(SessionState {
            info: inner.info.clone(),
            env: inner.env.clone(),
            token: inner.token.clone(),
            prompt: inner.prompt.clone(),
            restart_times: inner.restart_times.clone(),
            restart_at: inner.restart_at,
            wait_pid: inner.wait_pid,
            stopping: inner.stopping,
            stop_deadline: inner.stop_deadline,
            bridge_conn: inner.bridge_conn,
            generation,
            next_client,
            live,
        });
    }
    let mut conns = Vec::new();
    for frozen in &freeze.conns {
        let conn = match frozen {
            Frozen::Rpc(conn) => ConnState {
                id: conn.id,
                fd: add(conn.read.reader.as_ref().as_fd())?,
                unread: arena.put(&conn.read.unread),
                unsent: arena.put(&conn.write.unsent),
                kind: ConnKind::Rpc {
                    client: conn.client.clone(),
                    topics: conn.subscription.as_ref().map(|s| s.topics.clone()),
                    next_id: conn.ctx.peer.get().map_or(1, |peer| peer.next_id()),
                },
            },
            Frozen::Bridge(conn) => ConnState {
                id: conn.id,
                fd: add(conn.read.reader.as_ref().as_fd())?,
                unread: arena.put(&conn.read.unread),
                unsent: arena.put(&conn.write.unsent),
                kind: ConnKind::Bridge {
                    session: conn
                        .ctx
                        .session
                        .as_ref()
                        .map(|s| s.id.clone())
                        .unwrap_or_default(),
                    next_id: conn.ctx.peer.get().map_or(1, |peer| peer.next_id()),
                },
            },
            Frozen::Attach(conn) => ConnState {
                id: conn.id,
                fd: add(conn.reader.as_ref().as_fd())?,
                unread: arena.put(&conn.unread),
                unsent: arena.put(&conn.unsent),
                kind: ConnKind::Attach {
                    session: conn.session.id.clone(),
                    client: conn.client,
                    lagged: conn.lagged.load(std::sync::atomic::Ordering::Relaxed),
                    close_after: conn.close_after,
                },
            },
        };
        conns.push(conn);
    }
    let lineage = daemon.lineage.lock().unwrap().clone();
    let state = State {
        format: super::update::FORMAT,
        from_version: crate::VERSION.into(),
        reason: request.reason.clone(),
        begun_at: begun,
        started_at: lineage.started_at,
        reloads: lineage.reloads,
        launched_by: daemon.launched_by.clone(),
        idle_since: *daemon.idle_since.lock().unwrap(),
        next_conn: daemon.next_conn.load(std::sync::atomic::Ordering::Relaxed),
        stdin,
        lock,
        listener,
        sessions,
        conns,
        events: freeze
            .notifier
            .as_ref()
            .map(|(_, left)| left.clone())
            .unwrap_or_default(),
        children: notify::children(),
    };
    let bytes = state::encode(&state, &arena).map_err(std::io::Error::other)?;
    Ok((bytes, fds))
}
