use std::path::Path;

use super::check;

/// A main repository in `root/main` and a linked worktree in `root/wt`, as `git worktree add`
/// leaves them.
fn worktree(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let main_git = root.join("main/.git");
    let link = main_git.join("worktrees/wt");
    std::fs::create_dir_all(&link).unwrap();
    std::fs::write(main_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(link.join("HEAD"), "ref: refs/heads/wt\n").unwrap();
    std::fs::write(link.join("commondir"), "../..\n").unwrap();
    let wt = root.join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", link.display())).unwrap();
    (wt, link)
}

#[tokio::test]
async fn readable_folders_and_worktrees_pass() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(check(dir.path()).await, Ok(()));
    let (wt, _) = worktree(dir.path());
    assert_eq!(check(&wt).await, Ok(()));
}

#[cfg(unix)]
#[tokio::test]
async fn an_unreadable_main_repository_is_named() {
    use std::os::unix::fs::PermissionsExt;
    // Permissions do not stop root.
    if rustix::process::getuid().is_root() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (wt, link) = worktree(dir.path());
    std::fs::set_permissions(&link, std::fs::Permissions::from_mode(0o000)).unwrap();
    let err = check(&wt).await.unwrap_err();
    std::fs::set_permissions(&link, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(err.contains("worktrees/wt"), "{err}");
    assert!(err.starts_with("the daemon cannot read "), "{err}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_read_that_blocks_names_the_folder_after_the_limit() {
    use std::time::Duration;

    use super::check_within;

    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join(".git");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let started = std::time::Instant::now();
    let err = check_within(dir.path(), Duration::from_millis(200))
        .await
        .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(err.contains(".git: no answer in 0.2 s"), "{err}");
    // A writer ends the read that blocks, so the thread finishes.
    drop(std::fs::OpenOptions::new().write(true).open(&fifo));
}

#[tokio::test]
async fn a_file_the_daemon_cannot_see_is_named() {
    use super::require_files;

    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("paseo-integration.mjs");
    std::fs::write(&seen, "").unwrap();
    let seen = seen.to_string_lossy().into_owned();
    assert_eq!(require_files(&[]).await, Ok(()));
    assert_eq!(require_files(std::slice::from_ref(&seen)).await, Ok(()));
    let gone = dir
        .path()
        .join("gone/mcp.json")
        .to_string_lossy()
        .into_owned();
    let err = require_files(&[seen, gone]).await.unwrap_err();
    assert_eq!(err.code, crate::proto::codes::NO_ACCESS);
    assert!(err.message.contains("gone/mcp.json"), "{}", err.message);
    assert!(
        err.message.contains("which the client can"),
        "{}",
        err.message
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_git_file_without_end_is_not_read_whole() {
    use std::time::Duration;

    use super::check_within;

    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/dev/zero", dir.path().join(".git")).unwrap();
    assert_eq!(
        check_within(dir.path(), Duration::from_secs(2)).await,
        Ok(())
    );
}

#[tokio::test]
async fn a_git_file_longer_than_git_reads_has_no_git_directory() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = b"gitdir: /nowhere\n".to_vec();
    text.resize(super::MAX_GIT_FILE as usize + 1, b' ');
    std::fs::write(dir.path().join(".git"), text).unwrap();
    assert_eq!(check(dir.path()).await, Ok(()));
}
