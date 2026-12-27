//! Where events go besides subscribers: notices in attached terminals and pi sessions, desktop
//! notifications, and the user's hooks.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::task::JoinHandle;

use super::{Daemon, dlog};
use crate::config::Hook;
use crate::proto::{Attention, Control, Event, methods as m};
use crate::util::now_ms;

#[cfg_attr(windows, allow(dead_code))]
/// The running event loop.
pub struct Notifier {
    stop: CancellationToken,
    task: JoinHandle<(broadcast::Receiver<Event>, Vec<Event>)>,
}

/// Hook and notification programs that run: pid and the time to kill them.
static CHILDREN: Mutex<BTreeMap<u32, u64>> = Mutex::new(BTreeMap::new());

#[cfg_attr(windows, allow(dead_code))]
/// The programs of hooks and notifications that run now, with the time each is killed.
pub fn children() -> Vec<(u32, u64)> {
    let children = CHILDREN.lock().unwrap_or_else(|p| p.into_inner());
    children.iter().map(|(pid, at)| (*pid, *at)).collect()
}

fn track(pid: Option<u32>, timeout: Duration) {
    if let Some(pid) = pid {
        let at = now_ms() + timeout.as_millis() as u64;
        CHILDREN
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(pid, at);
    }
}

fn untrack(pid: Option<u32>) {
    if let Some(pid) = pid {
        CHILDREN
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&pid);
    }
}

/// Starts the event loop on `events`; `replay` are events that an earlier loop had not handled.
pub fn start(daemon: &Arc<Daemon>, events: broadcast::Receiver<Event>, replay: Vec<Event>) {
    let stop = CancellationToken::new();
    let task = tokio::spawn(run(daemon.clone(), events, replay, stop.clone()));
    *daemon.notifier.lock().unwrap() = Some(Notifier { stop, task });
}

#[cfg_attr(windows, allow(dead_code))]
/// Stops the event loop; its receiver and the events it had not handled.
pub async fn freeze(daemon: &Daemon) -> Option<(broadcast::Receiver<Event>, Vec<Event>)> {
    let notifier = daemon.notifier.lock().unwrap().take()?;
    notifier.stop.cancel();
    notifier.task.await.ok()
}

async fn run(
    daemon: Arc<Daemon>,
    mut events: broadcast::Receiver<Event>,
    replay: Vec<Event>,
    stop: CancellationToken,
) -> (broadcast::Receiver<Event>, Vec<Event>) {
    for event in replay {
        handle(&daemon, event);
    }
    loop {
        let event = tokio::select! {
            biased;
            _ = stop.cancelled() => {
                let mut left = Vec::new();
                loop {
                    match events.try_recv() {
                        Ok(event) => left.push(event),
                        Err(TryRecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                return (events, left);
            }
            event = events.recv() => event,
        };
        match event {
            Ok(event) => handle(&daemon, event),
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return (events, Vec::new()),
        }
    }
}

fn handle(daemon: &Daemon, event: Event) {
    {
        let config = daemon.config();
        if event.topic == "attention" {
            notice(daemon, &event, config.notify.in_pi);
            if config.notify.desktop {
                desktop(&event);
            }
        }
        for hook in &config.hooks {
            let wants = if hook.on.is_empty() {
                event.topic == "attention"
            } else {
                hook.on.iter().any(|on| on == &event.topic)
            };
            if wants {
                let hook = hook.clone();
                let event = event.clone();
                tokio::spawn(run_hook(hook, event));
            }
        }
    }
}

/// Waits for the programs that an earlier program image started, and kills each at its time.
#[cfg(unix)]
pub fn reap_carried(children: Vec<(u32, u64)>) {
    use rustix::process::{Pid, WaitOptions};
    if children.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("pi-daemon-reap".into())
        .spawn(move || {
            let mut left: Vec<(Pid, u64)> = children
                .into_iter()
                .filter_map(|(pid, at)| Some((Pid::from_raw(pid as i32)?, at)))
                .collect();
            while !left.is_empty() {
                left.retain(|(pid, at)| {
                    match rustix::process::waitpid(Some(*pid), WaitOptions::NOHANG) {
                        Ok(None) => {
                            if now_ms() > *at {
                                // Unreaped, so the id is still this program's.
                                let _ = rustix::process::kill_process(
                                    *pid,
                                    rustix::process::Signal::KILL,
                                );
                            }
                            true
                        }
                        _ => false,
                    }
                });
                std::thread::sleep(Duration::from_millis(50));
            }
        });
}

/// Tells every attached terminal, and, with `in_pi`, the pi of each attached session other than the
/// one that wants attention.
fn notice(daemon: &Daemon, event: &Event, in_pi: bool) {
    let Some(id) = event.session.as_deref() else {
        return;
    };
    let Ok(kind) = serde_json::from_value::<Attention>(event.data["kind"].clone()) else {
        return;
    };
    let name = event.data["name"].as_str().unwrap_or(id).to_owned();
    let text = event.data["text"].as_str().unwrap_or_default().to_owned();
    let control = Control::Notice {
        session: id.to_owned(),
        name: name.clone(),
        kind,
        text: text.clone(),
    };
    for session in daemon.sessions() {
        if session.id == id {
            continue;
        }
        let watched = session.tell_clients(control.clone(), None) > 0;
        if in_pi
            && watched
            && let Some(bridge) = session.bridge()
        {
            bridge.notify(
                m::BRIDGE_NOTIFY,
                json!({ "session": id, "name": name, "kind": kind, "text": text }),
            );
        }
    }
}

fn desktop(event: &Event) {
    let name = event.data["name"].as_str().unwrap_or("pi");
    let kind = serde_json::from_value::<Attention>(event.data["kind"].clone())
        .map(Attention::label)
        .unwrap_or("attention");
    let text = event.data["text"].as_str().unwrap_or_default();
    let title = format!("pi · {name} · {kind}");
    let mut command = if cfg!(target_os = "macos") {
        let script = format!(
            "display notification {} with title {}",
            applescript_string(text),
            applescript_string(&title)
        );
        let mut command = tokio::process::Command::new("osascript");
        command.arg("-e").arg(script);
        command
    } else if cfg!(windows) {
        return;
    } else {
        let mut command = tokio::process::Command::new("notify-send");
        command.args(["--app-name=pi", "--", &title, text]);
        command
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    match command.spawn() {
        Ok(mut child) => {
            let pid = child.id();
            track(pid, Duration::from_secs(10));
            tokio::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(10), child.wait()).await;
                untrack(pid);
            });
        }
        Err(err) => dlog!("desktop notification: {err}"),
    }
}

fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Replaces `{id}`, `{name}`, `{state}`, `{kind}`, `{summary}`, `{cwd}`, and `{topic}`.
fn expand(arg: &str, event: &Event) -> String {
    let field = |key: &str| -> String {
        match &event.data[key] {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        }
    };
    arg.replace("{id}", event.session.as_deref().unwrap_or_default())
        .replace("{name}", &field("name"))
        .replace("{state}", &field("state"))
        .replace("{kind}", &field("kind"))
        .replace("{summary}", &field("text"))
        .replace("{cwd}", &field("cwd"))
        .replace("{topic}", &event.topic)
}

async fn run_hook(hook: Hook, event: Event) {
    let Some((program, args)) = hook.command.split_first() else {
        return;
    };
    let mut command = tokio::process::Command::new(expand(program, &event));
    command
        .args(args.iter().map(|arg| expand(arg, &event)))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            dlog!("hook {program}: {err}");
            return;
        }
    };
    let pid = child.id();
    let timeout = Duration::from_secs(hook.timeout_secs.max(1));
    track(pid, timeout);
    if let Some(mut stdin) = child.stdin.take() {
        let mut payload = serde_json::to_vec(&event).unwrap_or_default();
        payload.push(b'\n');
        let _ = stdin.write_all(&payload).await;
    }
    let waited = tokio::time::timeout(timeout, child.wait_with_output()).await;
    untrack(pid);
    match waited {
        Ok(Ok(output)) if !output.status.success() => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            dlog!(
                "hook {program} for {}: {} {}",
                event.topic,
                output.status,
                crate::util::first_line(&stderr, 200)
            );
        }
        Ok(Ok(_)) => {}
        Ok(Err(err)) => dlog!("hook {program}: {err}"),
        Err(_) => dlog!(
            "hook {program} for {} timed out after {timeout:?}",
            event.topic
        ),
    }
}
