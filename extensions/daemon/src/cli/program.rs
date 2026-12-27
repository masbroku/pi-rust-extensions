//! The pi that started this program, and the commands to show in hints.

use std::path::PathBuf;
use std::sync::OnceLock;

use super::pi_process;
use crate::config::Config;
use crate::sys;

/// Set by pi for the programs of its extension commands.
const PI_CLI_PROGRAM: &str = "PI_CLI_PROGRAM";

/// pi's choice of extension engine, which outranks `PI_EXTENSION_RUNTIME` and the settings.
const RUNTIME_FLAG: &str = "--extension-runtime";

/// Whether the pi that runs this extension also runs its shell commands (host feature `cli`).
/// Set once pi loaded this program as its extension.
static HOST_RUNS_COMMANDS: OnceLock<bool> = OnceLock::new();

pub fn host_runs_commands(yes: bool) {
    let _ = HOST_RUNS_COMMANDS.set(yes);
}

/// Whether pi loaded this program as its extension. pi runs the program of a command in its own
/// place, so a command's parent is whatever started pi, which can be a Node program too.
fn is_extension() -> bool {
    HOST_RUNS_COMMANDS.get().is_some()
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

/// The process id of the pi that runs this extension.
pub fn pi_pid() -> u32 {
    pi_process::host().map_or_else(sys::parent_pid, |pi| pi.pid)
}

/// Whether the pi that runs this extension runs its extensions on Node.
fn pi_runs_node() -> bool {
    is_extension() && pi_process::host().is_some_and(|pi| pi.on_node)
}

/// The pi that started this program: from its environment, else from its process. The pi of an
/// extension can have any file name; the parent of a command counts only when it is `pi`.
pub fn pi_file() -> Option<PathBuf> {
    if let Some(pi) = from_env(PI_CLI_PROGRAM) {
        return Some(pi);
    }
    let exe = if is_extension() {
        pi_process::host()?.exe.clone()
    } else {
        let exe = sys::process(sys::parent_pid())?.exe;
        let name = exe.file_stem()?.to_str()?.to_ascii_lowercase();
        (name == "pi").then_some(exe)?
    };
    (exe.is_absolute() && exe.is_file()).then_some(exe)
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

/// `args` for a new agent, with `--extension-runtime node` first when this pi runs its extensions
/// on Node. An agent keeps its arguments each time it starts but takes the environment of whoever
/// starts it, and neither holds this pi's own `--extension-runtime`.
pub fn agent_args(args: Vec<String>) -> Vec<String> {
    with_node_runtime(args, pi_runs_node())
}

fn with_node_runtime(mut args: Vec<String>, on_node: bool) -> Vec<String> {
    let chosen = args
        .iter()
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| arg.split('=').next() == Some(RUNTIME_FLAG));
    if on_node && !chosen {
        args.splice(0..0, [RUNTIME_FLAG.to_owned(), "node".to_owned()]);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn an_agent_of_pi_on_node_runs_its_extensions_on_node() {
        let session = args(&["--session", "/s.jsonl"]);
        assert_eq!(
            with_node_runtime(session.clone(), true),
            args(&["--extension-runtime", "node", "--session", "/s.jsonl"])
        );
        assert_eq!(with_node_runtime(session.clone(), false), session);
    }

    #[test]
    fn the_engine_in_the_arguments_stays() {
        let chosen = args(&["--extension-runtime", "quickjs"]);
        assert_eq!(with_node_runtime(chosen.clone(), true), chosen);
        let joined = args(&["--extension-runtime=auto"]);
        assert_eq!(with_node_runtime(joined.clone(), true), joined);
        let prompt = args(&["--", "--extension-runtime"]);
        assert_eq!(
            with_node_runtime(prompt, true),
            args(&["--extension-runtime", "node", "--", "--extension-runtime"])
        );
    }
}
