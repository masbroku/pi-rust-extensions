//! Stopping and restarting the daemon, for the command line and the settings page.

use std::time::Duration;

use serde_json::{Value, json};

use crate::client::Client;
use crate::paths::Paths;
use crate::proto::methods as m;

const NAME: &str = "cli";

/// Connects without starting a daemon; `None` when none runs.
pub async fn running(paths: &Paths) -> Result<Option<Client>, String> {
    match Client::connect(paths, NAME).await {
        Ok(client) => Ok(Some(client)),
        Err(err) if crate::ipc::not_running(&err) => Ok(None),
        Err(err) => Err(format!("cannot reach the daemon: {err}")),
    }
}

pub async fn connect_or_start(paths: &Paths) -> Result<Client, String> {
    Client::connect_or_start(paths, NAME)
        .await
        .map_err(|err| format!("cannot reach the daemon: {err}"))
}

/// Asks the daemon to stop and waits until it did. Returns how many sessions it stopped.
pub async fn stop(paths: &Paths, client: Client) -> Result<usize, String> {
    let reply = client
        .call_value(m::DAEMON_SHUTDOWN, json!({}))
        .await
        .map_err(|err| err.message)?;
    client.closed().await;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while running(paths).await?.is_some() {
        if std::time::Instant::now() > deadline {
            return Err("the daemon did not stop within 30 seconds".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(reply["stopping"].as_u64().unwrap_or(0) as usize)
}

pub struct Restarted {
    pub client: Client,
    /// Sessions that ran before, and how many of them run again.
    pub before: usize,
    pub again: usize,
    /// Why the others did not start.
    pub problems: Vec<String>,
    /// The `daemon.reloaded` event of a live handover; `None` after a stop and a start.
    pub handover: Option<Value>,
    /// Why the daemon stopped and started instead of handing over.
    pub note: Option<String>,
}

impl Restarted {
    /// One line for the user.
    pub fn summary(&self) -> String {
        let daemon = &self.client.daemon;
        match &self.handover {
            Some(event) => format!(
                "pi daemon {} took over in {} ms (pid {}); {} agent(s) and {} connection(s) kept running.",
                daemon.version,
                event["ms"].as_u64().unwrap_or(0),
                daemon.pid,
                event["sessions"].as_u64().unwrap_or(0),
                event["connections"].as_u64().unwrap_or(0),
            ),
            None => format!(
                "pi daemon {} runs (pid {}); {} of {} agent(s) run again.",
                daemon.version, daemon.pid, self.again, self.before
            ),
        }
    }
}

enum Handover {
    Done(Value),
    /// The daemon cannot hand over, as an older one or one on Windows.
    Unsupported(String),
    Failed(String),
}

/// Asks the daemon to move to this program in place and waits for the new image.
async fn hand_over(client: &Client) -> Handover {
    let mut events = match client.subscribe(&["daemon."]).await {
        Ok(events) => events,
        Err(err) => return Handover::Failed(err.message),
    };
    let exe = std::env::current_exe()
        .map(|exe| exe.to_string_lossy().into_owned())
        .unwrap_or_default();
    match client
        .call_value(m::DAEMON_HANDOVER, json!({ "exe": exe }))
        .await
    {
        Ok(_) => {}
        Err(err) if err.code == -32601 || err.code == crate::proto::codes::UNSUPPORTED => {
            return Handover::Unsupported(err.message);
        }
        Err(err) => return Handover::Failed(err.message),
    }
    let wait = async {
        while let Some(event) = events.recv().await {
            match event.topic.as_str() {
                "daemon.reloaded" => return Handover::Done(event.data),
                "daemon.handoverFailed" => {
                    let reason = event.data["reason"].as_str().unwrap_or("unknown");
                    return Handover::Failed(reason.to_owned());
                }
                _ => {}
            }
        }
        Handover::Failed("the connection to the daemon closed".into())
    };
    tokio::time::timeout(Duration::from_secs(90), wait)
        .await
        .unwrap_or_else(|_| Handover::Failed("no answer within 90 seconds".into()))
}

/// Moves the running daemon to this program with its agents and connections. A daemon that
/// cannot hand over stops, starts again, and starts the agents that ran.
pub async fn restart(paths: &Paths) -> Result<Restarted, String> {
    let mut live = Vec::new();
    let mut note = None;
    if let Some(mut client) = running(paths).await? {
        match hand_over(&client).await {
            Handover::Done(event) => {
                client.daemon = client.info().await.map_err(|err| err.message)?;
                let kept = event["sessions"].as_u64().unwrap_or(0) as usize;
                return Ok(Restarted {
                    client,
                    before: kept,
                    again: kept,
                    problems: Vec::new(),
                    handover: Some(event),
                    note: None,
                });
            }
            Handover::Failed(reason) => {
                return Err(format!(
                    "the daemon did not hand over: {reason}; it runs on with its agents"
                ));
            }
            Handover::Unsupported(reason) => {
                note = Some(format!(
                    "the daemon {} cannot hand over ({reason}); it stops, and editor and Paseo sessions end",
                    client.daemon.version
                ));
            }
        }
        let sessions = client.list().await.map_err(|err| err.to_string())?;
        live.extend(
            sessions
                .into_iter()
                .filter(|s| s.state.is_live() && !s.transient),
        );
        stop(paths, client).await?;
    }
    let client = connect_or_start(paths).await?;
    let env = crate::cli::session_env();
    let mut problems = Vec::new();
    for session in &live {
        if let Err(err) = client.revive(&session.id, &env).await {
            problems.push(format!("{}: {}", session.label(), err.message));
        }
    }
    Ok(Restarted {
        client,
        before: live.len(),
        again: live.len() - problems.len(),
        problems,
        handover: None,
        note,
    })
}
