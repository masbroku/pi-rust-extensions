//! The pi process above this extension. With JavaScript extensions on Node (`extensionRuntime`
//! `node` or `auto`), pi runs all its extensions under one Node process, which is then the parent
//! of this one.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::sys::{self, Process};

/// The pi that loaded this extension.
pub struct Host {
    pub pid: u32,
    /// Its executable. macOS knows only the name of a program that was started without a path.
    pub exe: PathBuf,
    /// Whether pi runs its extensions on Node: a Node process is between pi and this one.
    pub on_node: bool,
}

/// The pi that loaded this extension. `None` when its processes cannot be read.
pub fn host() -> Option<&'static Host> {
    static HOST: OnceLock<Option<Host>> = OnceLock::new();
    HOST.get_or_init(|| {
        let node = node_of_pi();
        first_past_node(sys::parent_pid(), sys::process, |exe| {
            is_node(exe, node.as_deref())
        })
    })
    .as_ref()
}

/// The first process from `pid` up that is neither Node nor a launcher of it.
fn first_past_node(
    mut pid: u32,
    process: impl Fn(u32) -> Option<Process>,
    is_node: impl Fn(&Path) -> bool,
) -> Option<Host> {
    // A version manager's `node` can start the real one as its child.
    const MAX_SKIPPED: usize = 3;
    let mut on_node = false;
    for _ in 0..=MAX_SKIPPED {
        let found = process(pid)?;
        // Windows starts a `node.cmd` with `cmd.exe`, which then starts Node.
        let skip = is_node(&found.exe) || (on_node && stem_is(&found.exe, &["cmd"]));
        if !skip {
            return Some(Host {
                pid,
                exe: found.exe,
                on_node,
            });
        }
        on_node = true;
        pid = found.parent;
    }
    None
}

fn stem_is(exe: &Path, names: &[&str]) -> bool {
    exe.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| names.iter().any(|name| stem.eq_ignore_ascii_case(name)))
}

/// Whether `exe` is Node: by its name, or as the file pi starts for Node, which can have any name
/// in `PI_NODE_PATH` and be a link to a version manager's launcher.
fn is_node(exe: &Path, node: Option<&Path>) -> bool {
    stem_is(exe, &["node", "nodejs"])
        || node.is_some_and(|node| std::fs::canonicalize(exe).is_ok_and(|exe| exe == node))
}

/// The Node that pi starts, found as pi finds it: `PI_NODE_PATH`, else the first `node` on `PATH`.
fn node_of_pi() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["node.exe", "node.cmd", "node"]
    } else {
        &["node"]
    };
    let file = match std::env::var_os("PI_NODE_PATH").filter(|path| !path.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => std::env::split_paths(&std::env::var_os("PATH")?)
            .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
            .find(|candidate| candidate.is_file())?,
    };
    std::fs::canonicalize(file).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What [`first_past_node`] finds from process 1, each process started by the next one.
    /// `node` stands for the file pi starts as Node.
    fn found(exes: &[&str], node: Option<&str>) -> Option<(u32, String, bool)> {
        let process = |pid: u32| {
            Some(Process {
                parent: pid + 1,
                exe: PathBuf::from(exes.get(pid as usize - 1)?),
            })
        };
        let is_node =
            |exe: &Path| stem_is(exe, &["node", "nodejs"]) || node.is_some_and(|n| exe == n);
        let host = first_past_node(1, process, is_node)?;
        Some((host.pid, host.exe.display().to_string(), host.on_node))
    }

    fn pi(pid: u32, exe: &str, on_node: bool) -> Option<(u32, String, bool)> {
        Some((pid, exe.to_owned(), on_node))
    }

    #[test]
    fn pi_is_the_parent_on_quickjs() {
        assert_eq!(
            found(&["/bin/pi", "/bin/zsh"], None),
            pi(1, "/bin/pi", false)
        );
        assert_eq!(found(&["/opt/pi-dev"], None), pi(1, "/opt/pi-dev", false));
    }

    #[test]
    fn pi_is_the_first_process_above_node() {
        let nvm = ["/nvm/bin/node", "/bin/pi", "/bin/zsh"];
        assert_eq!(found(&nvm, None), pi(2, "/bin/pi", true));
        let debian = ["/usr/bin/nodejs", "/bin/pi"];
        assert_eq!(found(&debian, None), pi(2, "/bin/pi", true));
        let shim = ["/bin/node", "/shims/node", "/opt/pi-dev"];
        assert_eq!(found(&shim, None), pi(3, "/opt/pi-dev", true));
    }

    #[test]
    fn node_under_another_name_is_the_one_pi_starts() {
        let custom = ["/opt/node22/bin/node22", "/bin/pi"];
        let node = Some("/opt/node22/bin/node22");
        assert_eq!(found(&custom, node), pi(2, "/bin/pi", true));
        let volta = [
            "/volta/tools/node/bin/node",
            "/volta/bin/volta-shim",
            "/bin/pi",
        ];
        assert_eq!(
            found(&volta, Some("/volta/bin/volta-shim")),
            pi(3, "/bin/pi", true)
        );
    }

    #[test]
    fn cmd_is_skipped_only_as_the_launcher_of_node() {
        let windows = ["C:/node/node.exe", "C:/Windows/cmd.exe", "C:/pi/pi.exe"];
        assert_eq!(found(&windows, None), pi(3, "C:/pi/pi.exe", true));
        let alone = ["C:/Windows/cmd.exe", "C:/pi/pi.exe"];
        assert_eq!(found(&alone, None), pi(1, "C:/Windows/cmd.exe", false));
    }

    #[test]
    fn only_node_above_finds_nothing() {
        assert_eq!(found(&["/usr/bin/node"], None), None);
        let nodes = ["/a/node", "/b/node", "/c/node", "/d/node", "/bin/pi"];
        assert_eq!(found(&nodes, None), None);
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
