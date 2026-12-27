//! `serve --handover`: the new program image reads the channel on fd 0 and goes on with every
//! session, connection, and timer of the image before it.

use std::collections::BTreeMap;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc;

use super::super::conn::{self, ClientGuard, Ctx};
use super::super::conns::FrozenAttach;
use super::super::methods::FrozenSub;
use super::super::session::{Live, NewClient, Session};
use super::super::{Daemon, Lineage, Options, attach, dlog, notify, serve};
use super::channel;
use super::state::{self, Arena, ConnKind, ConnState, SessionState, State};
use crate::config::Config;
use crate::ipc::Listener;
use crate::peer::Carried;
use crate::proto::Kind;
use crate::pty;
use crate::util::now_ms;

/// Positions of the descriptors that every handover sends first.
const STDIN: usize = 0;
const LOCK: usize = 1;
const LISTENER: usize = 2;

pub fn take_over(options: Options) -> ExitCode {
    let received = rustix::stdio::stdin()
        .try_clone_to_owned()
        .map(UnixStream::from)
        .and_then(|stream| channel::receive(&stream));
    let (bytes, fds) = match received {
        Ok(received) => received,
        Err(err) => {
            eprintln!("pi daemon: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut fds: Vec<Option<OwnedFd>> = fds.into_iter().map(Some).collect();
    let mut take = |at: usize| fds.get_mut(at).and_then(Option::take);
    if let Some(stdin) = take(STDIN) {
        let _ = rustix::stdio::dup2_stdin(&stdin);
    }
    let (Some(lock), Some(listener)) = (take(LOCK), take(LISTENER)) else {
        eprintln!("pi daemon: the handover has no listener");
        return ExitCode::FAILURE;
    };
    let lock = std::fs::File::from(lock);
    let runtime = match super::super::runtime() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("pi daemon: {err}");
            return ExitCode::FAILURE;
        }
    };
    let result = runtime.block_on(async move {
        let listener = Listener::adopt(listener)?;
        let (handover_tx, handover_rx) = mpsc::channel(1);
        let token = options.paths.token()?;
        let daemon = match state::decode(&bytes) {
            Ok((state, arena)) => restore(options, token, handover_tx, state, arena, fds),
            // Sessions are lost; clients still reach a daemon.
            Err(err) => {
                dlog!("cannot read the handover state: {err}; starting without it");
                let daemon = Arc::new(Daemon::load(options, token, handover_tx)?);
                let events = daemon.bus.subscribe();
                notify::start(&daemon, events, Vec::new());
                daemon
            }
        };
        serve(daemon, listener, lock, handover_rx).await
    });
    super::super::exit_code(result)
}

fn restore(
    options: Options,
    token: String,
    handover_tx: mpsc::Sender<super::super::HandoverRequest>,
    state: State,
    arena: Arena,
    mut fds: Vec<Option<OwnedFd>>,
) -> Arc<Daemon> {
    let mut take = move |at: usize| fds.get_mut(at).and_then(Option::take);
    let (config, warning) = Config::load(&options.paths.config);
    let now = now_ms();
    let lineage = Lineage {
        started_at: state.started_at,
        reloads: state.reloads + 1,
        reloaded_at: Some(now),
        reloaded_from: Some(state.from_version.clone()),
    };
    let mut parts = Vec::new();
    for saved in state.sessions {
        let session = Arc::new(Session::new(
            saved.info.clone(),
            saved.env.clone(),
            saved.token.clone(),
        ));
        session.set_counters(saved.generation, saved.next_client);
        {
            let mut inner = session.lock();
            inner.prompt = saved.prompt.clone();
            inner.restart_times = saved.restart_times.clone();
            inner.restart_at = saved.restart_at;
            inner.wait_pid = saved.wait_pid;
            inner.stopping = saved.stopping;
            inner.stop_deadline = saved.stop_deadline;
            inner.bridge_conn = saved.bridge_conn;
            // A bridge counts once its connection is back.
            inner.info.bridge = false;
        }
        parts.push((session, saved));
    }
    let sessions: Vec<Arc<Session>> = parts.iter().map(|(s, _)| s.clone()).collect();
    let daemon = Arc::new(Daemon::assemble(
        options,
        config,
        warning,
        sessions,
        token,
        lineage,
        handover_tx,
    ));
    let events = daemon.bus.subscribe();
    daemon
        .next_conn
        .store(state.next_conn.max(1), std::sync::atomic::Ordering::Relaxed);
    *daemon.idle_since.lock().unwrap() = state.idle_since;

    let mut clients: BTreeMap<(String, u64), NewClient> = BTreeMap::new();
    for (session, saved) in &parts {
        if let Some(live) = &saved.live {
            let wanted: Vec<(u64, bool)> = state
                .conns
                .iter()
                .filter_map(|conn| match &conn.kind {
                    ConnKind::Attach {
                        session: id,
                        client,
                        lagged,
                        ..
                    } if *id == session.id => Some((*client, *lagged)),
                    _ => None,
                })
                .collect();
            let output = take(live.output);
            let input = live.input.and_then(&mut take);
            let restored = restore_live(&daemon, session, saved, &arena, output, input, &wanted);
            match restored {
                Ok(new) => clients.extend(
                    new.into_iter()
                        .map(|(client, new)| ((session.id.clone(), client), new)),
                ),
                Err(err) => {
                    dlog!("session {}: cannot take over pi: {err}", session.id);
                    let mut inner = session.lock();
                    inner.info.state = crate::proto::State::Lost;
                    inner.info.ended_at = Some(now);
                    inner.info.exit_reason = Some(format!("lost in a handover: {err}"));
                    inner.info.pid = None;
                    inner.info.clients.clear();
                }
            }
        }
    }

    // Bridges first, so the held requests of other connections find them.
    let mut conns: Vec<ConnState> = state.conns;
    conns.sort_by_key(|conn| !matches!(conn.kind, ConnKind::Bridge { .. }));
    let mut restored = 0;
    for saved in conns {
        let Some(fd) = take(saved.fd) else { continue };
        match restore_conn(&daemon, saved, &arena, fd, &mut clients) {
            Ok(()) => restored += 1,
            Err(err) => dlog!("cannot take over a connection: {err}"),
        }
    }
    // Clients whose connection did not come back.
    for (session, _) in &parts {
        let mut inner = session.lock();
        if let Some(live) = inner.live.as_mut() {
            let gone = |id: u64| clients.contains_key(&(session.id.clone(), id));
            live.clients.retain(|slot| !gone(slot.info.id));
        }
        Session::sync_clients(&mut inner);
    }

    for (session, saved) in &parts {
        rearm(&daemon, session, saved);
    }
    notify::reap_carried(state.children);
    notify::start(&daemon, events, state.events);
    let took = now.saturating_sub(state.begun_at);
    dlog!(
        "pi daemon {} (pid {}) took over from {} in {took} ms: {} sessions, {restored} connections ({})",
        crate::VERSION,
        std::process::id(),
        state.from_version,
        parts.len(),
        state.reason
    );
    daemon.emit(
        "daemon.reloaded",
        None,
        json!({
            "from": state.from_version,
            "to": crate::VERSION,
            "pid": std::process::id(),
            "reloads": state.reloads + 1,
            "ms": took,
            "sessions": parts.iter().filter(|(s, _)| s.is_live()).count(),
            "connections": restored,
        }),
    );
    daemon
}

/// Starts the pump of a session's pi on the descriptors that the handover passed, with the
/// clients that come back with their connections.
fn restore_live(
    daemon: &Arc<Daemon>,
    session: &Arc<Session>,
    saved: &SessionState,
    arena: &Arena,
    output: Option<OwnedFd>,
    input: Option<OwnedFd>,
    clients: &[(u64, bool)],
) -> Result<Vec<(u64, NewClient)>, String> {
    let live = saved.live.as_ref().ok_or("no pi")?;
    let pid = saved.info.pid.ok_or("no process id")?;
    let output = output.ok_or("no descriptor")?;
    let spawned = if live.pty {
        pty::adopt_pty(output, pid)
    } else {
        let input = input.ok_or("no input descriptor")?;
        pty::adopt_pipes(output, input, pid)
    };
    let control = spawned.control.clone();
    let mut inner = session.lock();
    let input = daemon
        .run_io(session, spawned, live.generation, arena.get(live.pending))
        .map_err(|err| err.to_string())?;
    inner.live = Some(Live {
        generation: live.generation,
        pty: live.pty,
        control: control.clone(),
        input,
        clients: Vec::new(),
        modes: live.modes.clone(),
        output_seq: live.output_seq,
        size: live.size,
    });
    let infos = std::mem::take(&mut inner.info.clients);
    let mut back = Vec::new();
    for info in infos {
        let id = info.id;
        let Some(&(_, lagged)) = clients.iter().find(|(client, _)| *client == id) else {
            continue;
        };
        if let Some(new) = Session::restore_client(&mut inner, info, lagged) {
            back.push((id, new));
        }
    }
    Session::sync_clients(&mut inner);
    drop(inner);
    if live.pty {
        // A redraw may have changed the width for a moment.
        let _ = control.resize(live.size.0, live.size.1);
    }
    Ok(back)
}

fn stream(fd: OwnedFd) -> std::io::Result<tokio::net::UnixStream> {
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(true)?;
    tokio::net::UnixStream::from_std(stream)
}

fn restore_conn(
    daemon: &Arc<Daemon>,
    saved: ConnState,
    arena: &Arena,
    fd: OwnedFd,
    clients: &mut BTreeMap<(String, u64), NewClient>,
) -> Result<(), String> {
    let (reader, writer) = stream(fd).map_err(|err| err.to_string())?.into_split();
    let unread = arena.get(saved.unread);
    let unsent = arena.get(saved.unsent);
    match saved.kind {
        ConnKind::Rpc {
            client,
            topics,
            next_id,
        } => {
            let ctx = Ctx::new(daemon, None, saved.id);
            let carried = Carried {
                unread,
                unsent,
                next_id,
            };
            let subscription = topics.map(|topics| FrozenSub {
                topics,
                events: daemon.bus.subscribe(),
            });
            let guard = ClientGuard::new(daemon);
            conn::start_rpc(ctx, client, reader, writer, carried, guard, subscription);
        }
        ConnKind::Bridge { session, next_id } => {
            let session = daemon
                .sessions()
                .into_iter()
                .find(|s| s.id == session && s.is_live())
                .ok_or("its session does not run")?;
            let ctx = Ctx::new(daemon, Some(session), saved.id);
            let carried = Carried {
                unread,
                unsent,
                next_id,
            };
            conn::start_bridge(ctx, reader, writer, carried);
        }
        ConnKind::Attach {
            session,
            client,
            close_after,
            ..
        } => {
            let new = clients
                .remove(&(session.clone(), client))
                .ok_or("its client is gone")?;
            let session = daemon
                .sessions()
                .into_iter()
                .find(|s| s.id == session)
                .ok_or("its session is gone")?;
            let conn = FrozenAttach {
                id: saved.id,
                session,
                client,
                reader,
                unread,
                writer,
                unsent,
                close_after,
                rx: new.rx,
                lagged: new.lagged,
                kick: new.kick,
                guard: ClientGuard::new(daemon),
            };
            attach::run(daemon.clone(), conn);
        }
    }
    Ok(())
}

/// Starts the timers of a session again: a crash restart, a `waitPid` start, the idle state of a
/// pi without a bridge, and the kill of a stop.
fn rearm(daemon: &Arc<Daemon>, session: &Arc<Session>, saved: &SessionState) {
    if let Some(at) = saved.restart_at {
        daemon.arm_restart(session.clone(), at);
    }
    if let Some(pid) = saved.wait_pid {
        daemon.arm_start_after(session.clone(), pid);
    }
    let Some(live) = &saved.live else { return };
    if !session.is_live() {
        return;
    }
    if saved.info.state == crate::proto::State::Starting && !saved.info.bridge {
        let at = saved.info.started_at.unwrap_or_else(now_ms) + 5_000;
        daemon.arm_settle(session.clone(), live.generation, at);
    }
    if saved.stopping.is_some() {
        let at = saved.stop_deadline.unwrap_or_else(now_ms);
        let session = session.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(at.saturating_sub(now_ms()))).await;
            let control = {
                let inner = session.lock();
                inner
                    .live
                    .as_ref()
                    .filter(|_| inner.stopping.is_some())
                    .map(|live| live.control.clone())
            };
            if let Some(control) = control {
                control.kill();
            }
        });
    }
    if saved.info.kind != Kind::Pty && saved.info.clients.is_empty() {
        daemon.stop_if_left(session);
    }
}
