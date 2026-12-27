//! Live daemon restarts with a scripted pi and clients that stay connected.

#![cfg(unix)]

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::{Daemon, binary, eventually, lines};
use pi_ext_daemon::proto::frame;
use serde_json::{Value, json};

struct Rpc(BufReader<UnixStream>);

impl Rpc {
    fn open(daemon: &Daemon) -> Self {
        let socket = UnixStream::connect(daemon.path("state/daemon.sock")).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        Self(BufReader::new(socket))
    }

    fn connect(daemon: &Daemon, client: Value) -> Self {
        let mut rpc = Self::open(daemon);
        let hello = rpc.call(
            "hello",
            json!({"protocol": 1, "mode": "rpc", "client": client}),
        );
        assert_eq!(hello["daemon"]["handover"], true);
        rpc
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        writeln!(self.0.get_ref(), "{request}").unwrap();
        let reply = self.read();
        assert_eq!(reply["id"], 1, "{reply}");
        assert!(reply.get("result").is_some(), "{reply}");
        reply["result"].clone()
    }
}

#[test]
fn repeated_restarts_preserve_subscriptions_and_both_proxy_streams() {
    let daemon = Daemon::new(json!({}));
    let mut rpc = daemon.spawn_proxy(&["--daemon", "--mode", "rpc"]);
    let mut acp = daemon.spawn_proxy(&["--daemon=editor", "--mode", "acp"]);
    rpc.send("rpc");
    acp.send("acp");
    assert_eq!(rpc.line(), "echo:rpc");
    assert_eq!(acp.line(), "echo:acp");
    let mut events = Rpc::connect(&daemon, json!({}));
    events.call("events.subscribe", json!({"topics": ["daemon."]}));
    let before = events.call("daemon.info", json!({}));
    let sessions = daemon.sessions();

    for n in 1..=2 {
        daemon.ok(&["restart"]);
        let event = events.read();
        assert_eq!(event["params"]["topic"], "daemon.reloaded");
        assert_eq!(event["params"]["data"]["reloads"], n);
        let after = events.call("daemon.info", json!({}));
        assert_eq!(after["pid"], before["pid"]);
        assert_eq!(after["startedAt"], before["startedAt"]);
        assert_eq!(after["reloadedFrom"], before["version"]);
        assert_eq!(after["reloads"], n);
        assert_eq!(after["live"], 2);
        for session in &sessions {
            let current = daemon.session(session["name"].as_str().unwrap()).unwrap();
            assert_eq!(current["pid"], session["pid"]);
            assert_eq!(current["clients"], session["clients"]);
        }
        rpc.send(&format!("rpc-{n}"));
        acp.send(&format!("acp-{n}"));
        assert_eq!(rpc.line(), format!("echo:rpc-{n}"));
        assert_eq!(acp.line(), format!("echo:acp-{n}"));
    }
    assert_eq!(lines(&daemon.path("args")).len(), 2);
    assert_eq!(rpc.finish().0, Some(0));
    assert_eq!(acp.finish().0, Some(0));
}

#[test]
fn a_connection_in_hello_queues_requests_until_takeover() {
    let daemon = Daemon::new(json!({}));
    daemon.ok(&["start"]);
    // Accept this socket before the restart client, but leave setup unfinished.
    let mut pending = Rpc::open(&daemon);
    let mut control = Rpc::connect(&daemon, json!({}));
    assert_eq!(control.call("daemon.handover", json!({}))["accepted"], true);
    eventually("handover started", || {
        daemon.log().contains("handing over to").then_some(())
    })
    .unwrap();

    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "hello",
        "params": {"protocol": 1, "mode": "rpc", "client": {}}});
    let info = json!({"jsonrpc": "2.0", "id": 2, "method": "daemon.info"});
    writeln!(pending.0.get_ref(), "{hello}\n{info}").unwrap();
    assert_eq!(pending.read()["result"]["daemon"]["reloads"], 0);
    let reply = pending.read();
    assert_eq!(reply["id"], 2);
    assert_eq!(reply["result"]["reloads"], 1);
    assert_eq!(control.call("daemon.info", json!({}))["reloads"], 1);
}

#[test]
fn an_attached_terminal_finishes_a_split_frame_after_restart() {
    let daemon = Daemon::new(json!({}));
    daemon.agents(&["new", "-d", "-n", "term"]);
    let mut term = Rpc::open(&daemon);
    let hello = term.call(
        "hello",
        json!({
            "protocol": 1, "mode": "attach", "client": {"name": "tty"},
            "attach": {"session": "term", "cols": 80, "rows": 24}
        }),
    );
    let client = &hello["session"]["clients"][0];
    let mut frames = Vec::new();
    frame::encode(frame::INPUT, b"from-terminal\r", &mut frames);
    frame::encode(frame::RESIZE, &frame::resize(98, 37), &mut frames);
    term.0.get_ref().write_all(&frames[..8]).unwrap();
    daemon.ok(&["restart"]);
    term.0.get_ref().write_all(&frames[8..]).unwrap();
    let mut output = Vec::new();
    let echo = b"echo:from-terminal";
    while !output.windows(echo.len()).any(|w| w == echo) {
        let mut header = [0; 5];
        term.0.read_exact(&mut header).unwrap();
        assert_eq!(header[0], frame::OUTPUT);
        let len = u32::from_be_bytes(header[1..].try_into().unwrap()) as usize;
        assert!(len <= frame::MAX_LEN);
        let start = output.len();
        output.resize(start + len, 0);
        term.0.read_exact(&mut output[start..]).unwrap();
    }
    let session = daemon.wait_for("term", "resize", |s| s["clients"][0]["cols"] == 98);
    assert_eq!(session["clients"][0]["id"], client["id"]);
    assert_eq!(session["clients"][0]["rows"], 37);
}

#[test]
fn a_partial_request_continues_after_restart() {
    let daemon = Daemon::new(json!({}));
    daemon.ok(&["start"]);
    let mut rpc = Rpc::connect(&daemon, json!({}));
    rpc.0
        .get_ref()
        .write_all(br#"{"jsonrpc":"2.0","id":42,"method":"daemon."#)
        .unwrap();
    daemon.ok(&["restart"]);
    rpc.0.get_ref().write_all(b"info\"}\n").unwrap();
    let reply = rpc.read();
    assert_eq!(reply["id"], 42);
    assert_eq!(reply["result"]["reloads"], 1);
    rpc.0.get_ref().shutdown(Shutdown::Write).unwrap();
    assert_eq!(rpc.0.read_line(&mut String::new()).unwrap(), 0);
}

#[test]
fn failed_exec_resumes_the_session_and_the_subscriber() {
    let daemon = Daemon::new(json!({}));
    let mut pipe = daemon.spawn_proxy(&["--daemon", "--mode", "rpc"]);
    pipe.send("before");
    assert_eq!(pipe.line(), "echo:before");
    let mut rpc = Rpc::connect(&daemon, json!({}));
    rpc.call("events.subscribe", json!({"topics": ["daemon."]}));
    // Pass the format check but disappear before exec.
    let exe = daemon.path("removed");
    std::fs::write(&exe, "#!/bin/sh\nrm \"$0\"\necho '{\"formats\":[1]}'\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let reply = rpc.call("daemon.handover", json!({"exe": exe}));
    assert_eq!(reply["accepted"], true);
    let failed = rpc.read();
    assert_eq!(failed["params"]["topic"], "daemon.handoverFailed");
    assert!(
        failed["params"]["data"]["reason"]
            .as_str()
            .unwrap()
            .contains("cannot run")
    );
    assert_eq!(rpc.call("daemon.info", json!({}))["reloads"], 0);
    pipe.send("after");
    assert_eq!(pipe.line(), "echo:after");
    daemon.ok(&["restart"]);
    assert_eq!(rpc.read()["params"]["topic"], "daemon.reloaded");
    pipe.send("again");
    assert_eq!(pipe.line(), "echo:again");
}

#[test]
fn a_restart_preserves_a_state_directory_from_the_command_line() {
    let daemon = Daemon::new(json!({}));
    let state = daemon.path("state");
    let mut process = daemon
        .command(&["serve", "--state-dir"])
        .arg(&state)
        .env_remove("PI_DAEMON_DIR")
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    eventually("daemon socket", || {
        state.join("daemon.sock").exists().then_some(())
    })
    .unwrap();
    daemon.ok(&["restart"]);
    let info: Value = serde_json::from_str(&daemon.ok(&["status", "--json"])).unwrap();
    assert_eq!(info["stateDir"], json!(state));
    assert_eq!(info["pid"], process.id());
    daemon.ok(&["stop"]);
    assert!(process.wait().unwrap().success());
}

#[test]
fn an_unsuccessful_format_check_leaves_the_daemon_running() {
    let daemon = Daemon::new(json!({}));
    daemon.ok(&["start"]);
    let mut rpc = Rpc::connect(&daemon, json!({}));
    let exe = daemon.path("incompatible");
    std::fs::write(&exe, "#!/bin/sh\necho '{\"formats\":[1]}'\nexit 1\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let request =
        json!({"jsonrpc": "2.0", "id": 1, "method": "daemon.handover", "params": {"exe": exe}});
    writeln!(rpc.0.get_ref(), "{request}").unwrap();
    assert!(
        rpc.read()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("cannot take over")
    );
    assert_eq!(rpc.call("daemon.info", json!({}))["reloads"], 0);
}

#[test]
fn a_newer_installed_client_triggers_a_live_update() {
    let daemon = Daemon::new(json!({}));
    daemon.ok(&["start"]);
    let mut events = Rpc::connect(&daemon, json!({}));
    events.call("events.subscribe", json!({"topics": ["daemon."]}));
    let installed = daemon.agent.join("ext/new-daemon");
    std::fs::copy(binary(), &installed).unwrap();
    let client = json!({"name": "new", "version": "999.0.0", "exe": installed});
    let mut newer = Rpc::connect(&daemon, client);
    let event = events.read();
    assert_eq!(event["params"]["topic"], "daemon.reloaded", "{event}");
    assert_eq!(newer.call("daemon.info", json!({}))["reloads"], 1);
}
