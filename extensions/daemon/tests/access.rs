//! Folders that the daemon cannot read, as a macOS protected folder for a daemon that launchd
//! started. Permissions stand in for macOS privacy settings here.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;

use common::Daemon;
use serde_json::json;

/// Makes the daemon's work dir a worktree whose main repository cannot be read, until the guard
/// drops. `None` as root, which permissions do not stop.
fn unreadable_main_repository(daemon: &Daemon) -> Option<Restore> {
    if rustix::process::getuid().is_root() {
        return None;
    }
    let link = daemon.path("main/.git/worktrees/work");
    std::fs::create_dir_all(&link).unwrap();
    std::fs::write(link.join("commondir"), "../..\n").unwrap();
    let gitdir = format!("gitdir: {}\n", link.display());
    std::fs::write(daemon.work.join(".git"), gitdir).unwrap();
    std::fs::set_permissions(&link, std::fs::Permissions::from_mode(0o000)).unwrap();
    Some(Restore(link))
}

struct Restore(std::path::PathBuf);

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

fn doctor(daemon: &Daemon) -> String {
    String::from_utf8_lossy(&daemon.run(&["doctor"]).stdout).into_owned()
}

#[test]
fn doctor_reports_whether_the_daemon_can_read_this_folder() {
    let daemon = Daemon::new(json!({}));
    daemon.ok(&["start"]);
    let report = doctor(&daemon);
    assert!(
        report.contains("the daemon can read this folder"),
        "{report}"
    );
    if let Some(_restore) = unreadable_main_repository(&daemon) {
        let report = doctor(&daemon);
        assert!(
            report.contains("the daemon cannot read this folder"),
            "{report}"
        );
        assert!(report.contains("worktrees/work"), "{report}");
    }
    daemon.ok(&["stop"]);
}

/// Only macOS refuses to start pi there; elsewhere pi reports such errors itself.
#[cfg(target_os = "macos")]
#[test]
fn an_unnamed_proxy_runs_pi_itself_where_the_daemon_cannot_read() {
    let daemon = Daemon::new(json!({}));
    let Some(_restore) = unreadable_main_repository(&daemon) else {
        return;
    };
    let mut pipe = daemon.spawn_proxy(&["--daemon", "--mode", "rpc", "--model", "m"]);
    pipe.send(r#"{"type":"get_state"}"#);
    assert_eq!(pipe.line(), r#"echo:{"type":"get_state"}"#);
    let (code, stderr) = pipe.finish();
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("running pi without the daemon"), "{stderr}");
    assert!(stderr.contains("worktrees/work"), "{stderr}");
    assert_eq!(
        common::lines(&daemon.path("args")),
        ["--mode rpc --model m"]
    );
    assert!(daemon.sessions().is_empty());

    let named = daemon.run(&["agents", "proxy", "--daemon=w", "--mode", "rpc", "--"]);
    assert!(!named.status.success());
    let stderr = String::from_utf8_lossy(&named.stderr);
    assert!(stderr.contains("cannot read"), "{stderr}");
}
