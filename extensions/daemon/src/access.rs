//! Whether this process can read a working directory, the git directories pi reads there, and
//! the files that pi's arguments name. macOS grants access to `~/Downloads`, `~/Documents`, `~/Desktop` and similar folders per app,
//! and a daemon that launchd starts does not have the access of the app that asked for the
//! agent. Reads without that access can block instead of failing, so they run on their own
//! thread with a time limit.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::peer::RpcError;
use crate::proto::codes;

/// How long the reads of one check may take.
const TIMEOUT: Duration = Duration::from_secs(3);

/// The largest `.git` file that git reads (`read_gitfile_raw`). The same limit applies to
/// `commondir`.
const MAX_GIT_FILE: u64 = 1 << 20;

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
    let dir = cwd.to_path_buf();
    read_within(cwd, timeout, move |reading| read_folders(&dir, reading))
        .await
        .map_err(|unreadable| unreadable.folder_message())
}

/// Fails with [`codes::NO_ACCESS`] naming the first of `files` this process cannot see. The
/// client that sent them sees them, so the daemon runs with other mounts, as when the client is
/// a systemd service with its own `/tmp` (`PrivateTmp`).
pub async fn require_files(files: &[String]) -> Result<(), RpcError> {
    let files: Vec<PathBuf> = files
        .iter()
        .map(PathBuf::from)
        .filter(|file| file.is_absolute())
        .collect();
    let Some(first) = files.first().cloned() else {
        return Ok(());
    };
    read_within(&first, TIMEOUT, move |reading| see_files(&files, reading))
        .await
        .map_err(|unreadable| RpcError::new(codes::NO_ACCESS, unreadable.file_message()))
}

fn see_files(files: &[PathBuf], reading: &Mutex<PathBuf>) -> Result<(), Unreadable> {
    for file in files {
        *reading.lock().unwrap() = file.clone();
        std::fs::metadata(file).map_err(|err| Unreadable {
            path: file.clone(),
            reason: err.to_string(),
        })?;
    }
    Ok(())
}

/// Runs `read` on its own thread and stops waiting after `timeout`, naming the path that `read`
/// was at. That path is `start` until `read` sets another.
async fn read_within<F>(start: &Path, timeout: Duration, read: F) -> Result<(), Unreadable>
where
    F: FnOnce(&Mutex<PathBuf>) -> Result<(), Unreadable> + Send + 'static,
{
    let reading = Arc::new(Mutex::new(start.to_path_buf()));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let current = reading.clone();
    let failed = |reason: String| Unreadable {
        path: start.to_path_buf(),
        reason,
    };
    // A read that blocks keeps its thread. A plain thread does not hold a place in the
    // runtime's blocking pool.
    std::thread::Builder::new()
        .name("pi-daemon-access".into())
        .spawn(move || {
            let _ = tx.send(read(&current));
        })
        .map_err(|err| failed(err.to_string()))?;
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(failed("the check stopped".into())),
        Err(_) => Err(Unreadable {
            path: reading.lock().unwrap().clone(),
            reason: format!("no answer in {} s", timeout.as_secs_f32()),
        }),
    }
}

struct Unreadable {
    path: PathBuf,
    reason: String,
}

impl Unreadable {
    fn shown_path(&self) -> String {
        crate::util::tilde(&self.path.to_string_lossy())
    }

    fn folder_message(&self) -> String {
        let mut message = format!(
            "the daemon cannot read {}: {}",
            self.shown_path(),
            self.reason
        );
        if cfg!(target_os = "macos") {
            message.push_str(
                ". macOS grants folder access per app: allow pi in System Settings > Privacy & Security > Full Disk Access",
            );
        }
        message
    }

    fn file_message(&self) -> String {
        let mut message = format!(
            "the daemon cannot see {}, which the client can: {}",
            self.shown_path(),
            self.reason
        );
        if cfg!(target_os = "linux") {
            message.push_str(
                ". The client has its own /tmp or mounts, as a systemd service with PrivateTmp",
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
            path: folder.to_path_buf(),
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
        path: folder.to_path_buf(),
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
        let text = read_git_file(&dot_git).map_err(|err| failed(&dot_git, err))?;
        let Some(target) = text
            .as_deref()
            .and_then(|text| text.trim().strip_prefix("gitdir:"))
        else {
            return Ok(Vec::new());
        };
        let git_dir = dir.join(target.trim());
        *reading.lock().unwrap() = git_dir.clone();
        let common = match read_git_file(&git_dir.join("commondir")) {
            Ok(common) => common.map(|common| git_dir.join(common.trim())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(failed(&git_dir, err)),
        };
        return Ok(std::iter::once(git_dir).chain(common).collect());
    }
    Ok(Vec::new())
}

/// The text of a `.git` file or `commondir`, or `None` when it is longer than git reads or not
/// UTF-8. Reads at most [`MAX_GIT_FILE`] bytes: `.git` can link to `/dev/zero`, and a read that
/// does not end would fill memory after the check stopped waiting.
fn read_git_file(path: &Path) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_GIT_FILE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_GIT_FILE {
        return Ok(None);
    }
    Ok(String::from_utf8(bytes).ok())
}

#[cfg(test)]
#[path = "access_tests.rs"]
mod tests;
