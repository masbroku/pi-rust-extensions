use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::timeout;

const RETRY: Duration = Duration::from_secs(30);
const LIMIT: u64 = 128 * 1024;

#[derive(Default)]
pub struct Runtime {
    executable: Option<PathBuf>,
    missing: Option<Instant>,
}

impl Runtime {
    /// Cache discovery, never a decision: RTK checks the current rules on every rewrite.
    pub fn path(&mut self, guard: bool) -> io::Result<Option<PathBuf>> {
        if guard && self.missing.is_some_and(|t| t.elapsed() < RETRY) {
            return Ok(None);
        }
        if self.executable.is_none() {
            self.executable = find();
            if self.executable.is_none() {
                self.unavailable();
                return Err(io::Error::new(ErrorKind::NotFound, "rtk not found on PATH"));
            }
            self.missing = None;
        }
        Ok(self.executable.clone())
    }

    pub fn unavailable(&mut self) {
        self.executable = None;
        self.missing = Some(Instant::now());
    }

    pub fn status(&self) -> String {
        match &self.executable {
            Some(path) => path.display().to_string(),
            None if self.missing.is_some() => "unavailable".into(),
            None => "not checked".into(),
        }
    }
}

fn find() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let name = if cfg!(windows) { "rtk.exe" } else { "rtk" };
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| {
            let Ok(meta) = file.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o111 == 0 {
                    return false;
                }
            }
            meta.is_file()
        })
}

pub fn eligible(command: &str) -> bool {
    let first = command.split_ascii_whitespace().next();
    first.is_some_and(|word| word != "rtk")
        && !command.contains(['\0', '\n', '\r'])
        && command.len() < LIMIT as usize
}

async fn read(pipe: impl AsyncRead + Unpin) -> io::Result<String> {
    let mut text = String::new();
    pipe.take(LIMIT + 1).read_to_string(&mut text).await?;
    if text.len() > LIMIT as usize {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "rtk response too large",
        ));
    }
    Ok(text)
}

async fn run(path: &Path, cwd: &Path, args: &[&str]) -> io::Result<(Option<i32>, String, String)> {
    let mut child = Command::new(path)
        .current_dir(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let (status, out, err) = timeout(Duration::from_secs(3), async {
        tokio::try_join!(child.wait(), read(stdout), read(stderr))
    })
    .await
    .map_err(|_| io::Error::new(ErrorKind::TimedOut, "rtk timed out"))??;
    Ok((status.code(), out, err))
}

pub async fn verify(path: &Path, cwd: &Path) -> io::Result<String> {
    let (code, out, err) = run(path, cwd, &["--version"]).await?;
    if code == Some(0) && !out.trim().is_empty() {
        Ok(out.trim().to_owned())
    } else {
        Err(io::Error::other(format!(
            "rtk --version exited {code:?}: {err}"
        )))
    }
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Keep,
    Replace(String),
    Block(String),
}

pub async fn decide(path: &Path, cwd: &Path, command: &str) -> io::Result<Decision> {
    let (code, stdout, stderr) = run(path, cwd, &["rewrite", "--", command]).await?;
    let output = stdout.trim_end_matches(['\r', '\n']);
    match code {
        Some(1) => Ok(Decision::Keep),
        // A policy denial with no message defers to the host. A pipeline denial must block.
        Some(2) if output.is_empty() => Ok(Decision::Keep),
        Some(2) => Ok(Decision::Block(output.to_owned())),
        Some(0 | 3) if output == command => Ok(Decision::Keep),
        Some(0 | 3) if !output.trim().is_empty() && !output.contains(['\0', '\r', '\n']) => {
            Ok(Decision::Replace(output.to_owned()))
        }
        Some(0 | 3) => Err(io::Error::new(
            ErrorKind::InvalidData,
            "invalid rtk rewrite output",
        )),
        _ => Err(io::Error::other(format!(
            "rtk rewrite exited {code:?}: {stderr}"
        ))),
    }
}

#[cfg(test)]
#[path = "rewrite_tests.rs"]
mod tests;
