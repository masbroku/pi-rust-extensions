//! Whether this process can read a working directory and the git directories pi reads there.
//! macOS grants access to `~/Downloads`, `~/Documents`, `~/Desktop` and similar folders per app,
//! and a daemon that launchd starts does not have the access of the app that asked for the
//! agent. Reads without that access can block instead of failing, so they run on their own
//! thread with a time limit.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::peer::RpcError;
use crate::proto::codes;

/// How long the reads of one check may take.
const TIMEOUT: Duration = Duration::from_secs(3);

/// On macOS, fails with [`codes::NO_ACCESS`] when the daemon cannot read `cwd`. Elsewhere
/// pi reports such errors itself.
pub async fn require(cwd: &str) -> Result<(), RpcError> {
    if !cfg!(target_os = "macos") || !Path::new(cwd).is_absolute() {
        return Ok(());
    }
    check(Path::new(cwd))
        .await
        .map_err(|message| RpcError::new(codes::NO_ACCESS, message))
}

/// Fails with a message that names the first folder of `cwd` this process cannot read.
pub async fn check(cwd: &Path) -> Result<(), String> {
    check_within(cwd, TIMEOUT).await
}

async fn check_within(cwd: &Path, timeout: Duration) -> Result<(), String> {
    let reading = Arc::new(Mutex::new(cwd.to_path_buf()));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (dir, current) = (cwd.to_path_buf(), reading.clone());
    // A read that blocks keeps its thread. A plain thread does not hold a place in the
    // runtime's blocking pool.
    std::thread::Builder::new()
        .name("pi-daemon-access".into())
        .spawn(move || {
            let _ = tx.send(read_folders(&dir, &current));
        })
        .map_err(|err| err.to_string())?;
    let result = match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => return Err("the folder check stopped".into()),
        Err(_) => Err(Unreadable {
            folder: reading.lock().unwrap().clone(),
            reason: format!("no answer in {} s", timeout.as_secs_f32()),
        }),
    };
    result.map_err(|unreadable| unreadable.message())
}

struct Unreadable {
    folder: PathBuf,
    reason: String,
}

impl Unreadable {
    fn message(&self) -> String {
        let folder = crate::util::tilde(&self.folder.to_string_lossy());
        let mut message = format!("the daemon cannot read {folder}: {}", self.reason);
        if cfg!(target_os = "macos") {
            message.push_str(
                ". macOS grants folder access per app: allow pi in System Settings > Privacy & Security > Full Disk Access",
            );
        }
        message
    }
}

/// Lists `cwd` and the git directories that git reads there. `reading` holds the folder being
/// read, for the message when a read blocks.
fn read_folders(cwd: &Path, reading: &Mutex<PathBuf>) -> Result<(), Unreadable> {
    let read = |folder: &Path| -> Result<(), Unreadable> {
        *reading.lock().unwrap() = folder.to_path_buf();
        list(folder).map_err(|err| Unreadable {
            folder: folder.to_path_buf(),
            reason: err.to_string(),
        })
    };
    read(cwd)?;
    for git_dir in git_dirs(cwd, reading)? {
        read(&git_dir)?;
    }
    Ok(())
}

fn list(folder: &Path) -> io::Result<()> {
    std::fs::read_dir(folder)?.next().transpose().map(drop)
}

/// The git directory of `cwd`, and for a linked worktree also the main repository's, which can
/// be in a protected folder while the worktree is not.
fn git_dirs(cwd: &Path, reading: &Mutex<PathBuf>) -> Result<Vec<PathBuf>, Unreadable> {
    let failed = |folder: &Path, err: io::Error| Unreadable {
        folder: folder.to_path_buf(),
        reason: err.to_string(),
    };
    for dir in cwd.ancestors() {
        let dot_git = dir.join(".git");
        let meta = match std::fs::metadata(&dot_git) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(failed(&dot_git, err)),
        };
        if meta.is_dir() {
            return Ok(vec![dot_git]);
        }
        *reading.lock().unwrap() = dot_git.clone();
        let text = std::fs::read_to_string(&dot_git).map_err(|err| failed(&dot_git, err))?;
        let Some(target) = text.trim().strip_prefix("gitdir:") else {
            return Ok(Vec::new());
        };
        let git_dir = dir.join(target.trim());
        *reading.lock().unwrap() = git_dir.clone();
        let common = match std::fs::read_to_string(git_dir.join("commondir")) {
            Ok(common) => Some(git_dir.join(common.trim())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(failed(&git_dir, err)),
        };
        return Ok(std::iter::once(git_dir).chain(common).collect());
    }
    Ok(Vec::new())
}

#[cfg(test)]
#[path = "access_tests.rs"]
mod tests;
