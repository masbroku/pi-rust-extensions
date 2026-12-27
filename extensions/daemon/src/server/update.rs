//! When the daemon moves to another program image: `daemon.handover`, and an update when a client
//! of a newer installed version connects.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Daemon, HandoverRequest, dlog};
use crate::peer::RpcError;
use crate::proto::{ClientHello, codes};
use crate::util::now_ms;

/// The hidden command that tells whether a program can take over from this daemon.
pub const CHECK_COMMAND: &str = "__handover-check";
/// The handover formats this program reads. 1: the first.
pub const FORMATS: &[u32] = if cfg!(unix) { &[1] } else { &[] };
/// The format this program writes.
pub const FORMAT: u32 = 1;

/// An update to the same program waits this long after a try.
const RETRY_MS: u64 = 10 * 60_000;

/// `__handover-check`: the version and the formats, as JSON.
pub fn check_main() -> std::process::ExitCode {
    let reply = serde_json::json!({ "version": crate::VERSION, "formats": FORMATS });
    println!("{reply}");
    std::process::ExitCode::SUCCESS
}

/// Whether version `a` is newer than `b`, comparing the numbers of `major.minor.patch`. A
/// version with other text compares only its numbers.
pub fn newer(a: &str, b: &str) -> bool {
    fn numbers(version: &str) -> Vec<u64> {
        let core = version.split(['-', '+']).next().unwrap_or_default();
        core.split('.')
            .map(|part| part.trim().parse().unwrap_or(0))
            .collect()
    }
    let (a, b) = (numbers(a), numbers(b));
    let len = a.len().max(b.len());
    let at = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..len)
        .map(|i| at(&a, i).cmp(&at(&b, i)))
        .find(|order| order.is_ne())
        .is_some_and(|order| order.is_gt())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

impl Daemon {
    /// Checks that `exe` (default: this daemon's program) can take over, then queues the
    /// handover. The daemon emits `daemon.reloaded` from the new image, or
    /// `daemon.handoverFailed`.
    pub async fn request_handover(
        self: &Arc<Self>,
        exe: Option<String>,
        reason: &str,
    ) -> Result<(), RpcError> {
        if !cfg!(unix) {
            return Err(RpcError::new(
                codes::UNSUPPORTED,
                "a handover needs Linux or macOS",
            ));
        }
        if self.busy.draining() {
            return Err(RpcError::new(codes::BAD_STATE, "a handover runs already"));
        }
        let exe = exe
            .filter(|exe| !exe.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.exe.clone());
        check_target(&exe).await?;
        let request = HandoverRequest {
            exe,
            reason: reason.to_owned(),
        };
        self.handover_tx
            .try_send(request)
            .map_err(|_| RpcError::new(codes::BAD_STATE, "a handover is pending"))
    }

    /// Moves the daemon to the program of `client` when it is a newer installed version: an
    /// update of the extension then reaches the running daemon with its agents.
    pub fn update_for(self: &Arc<Self>, client: &ClientHello) {
        if !cfg!(unix) || self.busy.draining() || !newer(&client.version, crate::VERSION) {
            return;
        }
        let Some(exe) = client.exe.as_deref().map(PathBuf::from) else {
            return;
        };
        if !exe.is_absolute() || same_file(&exe, &self.exe) {
            return;
        }
        // Only programs that pi installed, not a build in some checkout.
        let installed = match (
            std::fs::canonicalize(&exe),
            std::fs::canonicalize(&self.paths.agent_dir),
        ) {
            (Ok(exe), Ok(dir)) => exe.starts_with(dir),
            _ => false,
        };
        if !installed {
            return;
        }
        {
            let mut tried = self.tried_handovers.lock().unwrap();
            let now = now_ms();
            if tried
                .get(&exe)
                .is_some_and(|at| now.saturating_sub(*at) < RETRY_MS)
            {
                return;
            }
            tried.insert(exe.clone(), now);
        }
        let reason = format!(
            "{} {} connected",
            if client.name.is_empty() {
                "a client"
            } else {
                &client.name
            },
            client.version
        );
        dlog!(
            "updating to {} from {}: {reason}",
            client.version,
            exe.display()
        );
        let daemon = self.clone();
        tokio::spawn(async move {
            let exe = exe.to_string_lossy().into_owned();
            if let Err(err) = daemon.request_handover(Some(exe), &reason).await {
                dlog!("no update: {err}");
            }
        });
    }
}

/// Runs `exe daemon __handover-check` and accepts a program that reads [`FORMAT`].
async fn check_target(exe: &Path) -> Result<(), RpcError> {
    if !exe.is_absolute() || !exe.is_file() {
        return Err(RpcError::invalid_params(format!(
            "{} is not a program",
            exe.display()
        )));
    }
    let run = tokio::process::Command::new(exe)
        .args([crate::NAME, CHECK_COMMAND])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(std::time::Duration::from_secs(10), run)
        .await
        .map_err(|_| RpcError::new(codes::BAD_STATE, "the new program did not answer"))?
        .map_err(|err| RpcError::new(codes::BAD_STATE, format!("{}: {err}", exe.display())))?;
    let reply: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or(serde_json::Value::Null);
    let reads = reply["formats"]
        .as_array()
        .is_some_and(|formats| formats.iter().any(|f| f.as_u64() == Some(FORMAT.into())));
    if !output.status.success() || !reads {
        return Err(RpcError::new(
            codes::BAD_STATE,
            format!(
                "{} cannot take over from this daemon; stop and start the daemon",
                exe.display()
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(newer("0.5.48", "0.5.47"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0", "0.99.99"));
        assert!(!newer("0.5.47", "0.5.47"));
        assert!(!newer("0.5.46", "0.5.47"));
        assert!(!newer("0.5.47-rc.1", "0.5.47"));
        assert!(!newer("", "0.5.47"));
    }
}
