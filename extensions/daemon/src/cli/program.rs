//! The pi that started this program, and the commands to show in hints.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::config::Config;
use crate::sys::{self, Process};

/// Set by pi for the programs of its extension commands.
const PI_CLI_PROGRAM: &str = "PI_CLI_PROGRAM";

/// Whether the pi that runs this extension also runs its shell commands (host feature `cli`).
static HOST_RUNS_COMMANDS: OnceLock<bool> = OnceLock::new();

pub fn host_runs_commands(yes: bool) {
    let _ = HOST_RUNS_COMMANDS.set(yes);
}

fn from_env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

/// Whether `pi agents` and `pi daemon` work in the pi that started this program.
pub fn started_by_pi() -> bool {
    from_env(PI_CLI_PROGRAM).is_some() || HOST_RUNS_COMMANDS.get() == Some(&true)
}

/// `pi attach NAME`, `pi agents send NAME`: how to run a command of the agents.
pub fn agents_hint(command: &str) -> String {
    const SHORT: &[&str] = &["attach", "logs", "stop", "respawn", "rm"];
    let verb = command.split(' ').next().unwrap_or_default();
    let hint = match (started_by_pi(), SHORT.contains(&verb)) {
        (true, true) => format!("pi {command}"),
        (true, false) => format!("pi agents {command}"),
        (false, _) => format!("pi-rust-ext daemon agents {command}"),
    };
    hint.trim_end().to_owned()
}

/// `pi daemon restart`: how to run a command of the daemon.
pub fn daemon_hint(command: &str) -> String {
    let program = if started_by_pi() { "pi" } else { "pi-rust-ext" };
    format!("{program} daemon {command}").trim_end().to_owned()
}

/// The process that started this one, or the one that started its Node.
fn pi_process() -> Option<&'static (u32, Process)> {
    static PI: OnceLock<Option<(u32, Process)>> = OnceLock::new();
    PI.get_or_init(|| past_node(sys::parent_pid(), sys::process))
        .as_ref()
}

/// The first process from `pid` up that is not Node. pi with JavaScript extensions can run all
/// extensions in a Node process, which is then the parent of this one.
fn past_node(mut pid: u32, process: impl Fn(u32) -> Option<Process>) -> Option<(u32, Process)> {
    // A Node from a version manager can have a second one as its launcher.
    const MAX_NODES: usize = 3;
    for _ in 0..=MAX_NODES {
        let found = process(pid)?;
        let name = found.exe.file_stem()?.to_str()?.to_ascii_lowercase();
        if name != "node" && name != "nodejs" {
            return Some((pid, found));
        }
        pid = found.parent;
    }
    None
}

/// The process id of the pi that runs this extension.
pub fn pi_pid() -> u32 {
    pi_process().map_or_else(sys::parent_pid, |(pid, _)| *pid)
}

/// The pi that started this program: from its environment, else from its process. The pi of an
/// extension can have any file name.
pub fn pi_file() -> Option<PathBuf> {
    from_env(PI_CLI_PROGRAM).or_else(|| {
        let (_, Process { exe, .. }) = pi_process()?;
        let name = exe.file_stem()?.to_str()?.to_ascii_lowercase();
        let is_pi = name == "pi" || HOST_RUNS_COMMANDS.get().is_some();
        (is_pi && exe.is_absolute() && exe.is_file()).then(|| exe.clone())
    })
}

/// The pi for the login service, which needs one that runs `pi daemon`. The `pi` on `PATH` is
/// used when it is the same file, because an update may move the file itself.
pub fn service_pi() -> Option<PathBuf> {
    let exe = pi_file().filter(|_| started_by_pi())?;
    let on_path = crate::launcher::find_on_path(if cfg!(windows) { "pi.exe" } else { "pi" });
    let same =
        |path: &PathBuf| std::fs::canonicalize(path).ok() == std::fs::canonicalize(&exe).ok();
    Some(on_path.filter(same).unwrap_or(exe))
}

/// The pi of new sessions: `None` leaves it to the daemon when the settings name one.
pub fn pi_program(config: &Config) -> Option<String> {
    if config
        .pi_bin
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty())
    {
        return None;
    }
    let pi = from_env("PI_BIN").or_else(pi_file)?;
    Some(pi.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pid that [`past_node`] finds from process 1, each started by the next one.
    fn found(exes: &[&str]) -> Option<u32> {
        let process = |pid: u32| {
            Some(Process {
                parent: pid + 1,
                exe: PathBuf::from(exes.get(pid as usize - 1)?),
            })
        };
        past_node(1, process).map(|(pid, _)| pid)
    }

    #[test]
    fn pi_is_the_first_process_above_node() {
        assert_eq!(found(&["/bin/pi", "/bin/zsh"]), Some(1));
        assert_eq!(found(&["/nvm/bin/node", "/bin/pi", "/bin/zsh"]), Some(2));
        assert_eq!(found(&["/bin/node", "/shims/node", "/opt/pi-dev"]), Some(3));
        assert_eq!(found(&["/usr/bin/node"]), None);
    }

    #[test]
    fn this_process_and_its_parent_are_found() {
        let me = sys::process(std::process::id()).unwrap();
        assert_eq!(me.parent, sys::parent_pid());
        assert_eq!(
            me.exe.file_name(),
            std::env::current_exe().unwrap().file_name()
        );
    }
}
