use super::{arg_files, session_arg, take_mode};
use crate::proto::Kind;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_mode_becomes_the_kind_and_leaves_the_arguments() {
    let mut args = strings(&["--model", "m", "--mode", "acp", "-e", "x"]);
    assert_eq!(take_mode(&mut args), Ok(Kind::Acp));
    assert_eq!(args, strings(&["--model", "m", "-e", "x"]));
    let mut args = strings(&["--mode=rpc"]);
    assert_eq!(take_mode(&mut args), Ok(Kind::Rpc));
    assert!(args.is_empty());
}

#[test]
fn run_needs_rpc_or_acp_before_the_separator() {
    for args in [
        &["--model", "m"][..],
        &["--mode", "json"],
        &["--mode"],
        &["--", "--mode", "rpc"],
    ] {
        let mut args = strings(args);
        let error = take_mode(&mut args).unwrap_err();
        assert!(error.contains("--mode rpc or --mode acp"), "{error}");
    }
}

#[test]
fn the_session_argument_names_the_conversation() {
    assert_eq!(
        session_arg(&strings(&["--session", "/a.jsonl"])),
        Some("/a.jsonl".into())
    );
    assert_eq!(
        session_arg(&strings(&["-e", "x", "--session-id=abc"])),
        Some("abc".into())
    );
    assert_eq!(session_arg(&strings(&["--session-dir", "/d"])), None);
    assert_eq!(session_arg(&strings(&["--", "--session", "x"])), None);
    assert_eq!(session_arg(&strings(&["--session"])), None);
}

#[test]
fn absolute_paths_in_the_arguments_go_to_the_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let ext = dir.path().join("ext.mjs");
    let mcp = dir.path().join("mcp.json");
    std::fs::write(&ext, "").unwrap();
    std::fs::write(&mcp, "").unwrap();
    let (ext, mcp) = (ext.to_string_lossy(), mcp.to_string_lossy());
    let gone = dir.path().join("gone.mjs");
    let args = strings(&[
        "--extension",
        &ext,
        &format!("--mcp-config={mcp}"),
        "-e",
        "builtin:todo",
        "--extension",
        &gone.to_string_lossy(),
        "--model",
        "ext.mjs",
    ]);
    assert_eq!(arg_files(&args), [ext.into_owned(), mcp.into_owned()]);
}
