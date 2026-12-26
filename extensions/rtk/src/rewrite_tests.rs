use super::*;

#[test]
fn bypasses_explicit_rtk_and_scripts() {
    for command in ["", " \t", "rtk", "  rtk\tgit status", "ls\nls", "ls\0"] {
        assert!(!eligible(command));
    }
    assert!(eligible("git status && git diff"));
    assert!(eligible("rtk-example"));
}

#[test]
fn missing_guard_expires() {
    let mut runtime = Runtime::default();
    runtime.unavailable();
    assert!(runtime.path(true).unwrap().is_none());
    runtime.missing = Some(Instant::now() - RETRY);
    assert!(!matches!(runtime.path(true), Ok(None)));
    runtime.unavailable();
    assert!(!matches!(runtime.path(false), Ok(None)));
}

#[cfg(unix)]
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rtk")
}

#[cfg(unix)]
#[tokio::test]
async fn passes_one_literal_argument_and_checks_each_decision() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let path = fixture();
    let command = "git status && echo '$(touch executed)'";
    for code in ["0", "3"] {
        std::fs::write(dir.join("code"), code).unwrap();
        assert_eq!(
            decide(&path, dir, command).await.unwrap(),
            Decision::Replace(format!("rtk {command}"))
        );
    }
    assert!(!dir.join("executed").exists());
    std::fs::write(dir.join("skip"), "").unwrap();
    for input in [command, "keep", "defer", "unchanged"] {
        assert_eq!(decide(&path, dir, input).await.unwrap(), Decision::Keep);
    }
    assert_eq!(
        decide(&path, dir, "block").await.unwrap(),
        Decision::Block("denied".into())
    );
    for input in ["empty", "failed", "invalid"] {
        assert!(decide(&path, dir, input).await.is_err());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_oversize_output_without_a_partial_command() {
    let dir = tempfile::tempdir().unwrap();
    let err = decide(&fixture(), dir.path(), "oversize")
        .await
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidData);
}
