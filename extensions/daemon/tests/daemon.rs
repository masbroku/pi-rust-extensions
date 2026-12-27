//! The daemon with a scripted pi: agents that outlive their client, stop and start again, RPC and
//! ACP clients, and the daemon's restart.

#![cfg(unix)]

mod common;

use common::{Daemon, eventually, lines};
use serde_json::json;

fn live(session: &serde_json::Value) -> bool {
    matches!(
        session["state"].as_str(),
        Some("starting" | "idle" | "working" | "asking")
    )
}

#[test]
fn an_agent_runs_in_the_background_and_comes_back_with_its_conversation() {
    let daemon = Daemon::new(json!({}));
    let events = daemon.spawn_events(&["session.created"]);
    let out = daemon.agents(&["new", "-d", "-n", "one", "--", "--flag"]);
    assert!(out.starts_with("one started\n"), "{out}");
    assert!(
        out.contains("pi-rust-ext daemon agents attach one"),
        "{out}"
    );
    let created = events.line();
    assert!(
        created.contains("\"topic\":\"session.created\""),
        "{created}"
    );

    let args = daemon.path("args");
    let first = eventually("pi started", || lines(&args).first().cloned()).unwrap();
    let id = first
        .strip_prefix("--session-id ")
        .and_then(|rest| rest.strip_suffix(" --flag"))
        .unwrap_or_else(|| panic!("{first}"))
        .to_owned();
    let session = daemon.wait_for("one", "running", live);
    assert_eq!(
        (session["kind"].as_str(), session["piSessionId"].as_str()),
        (Some("pty"), Some(id.as_str()))
    );

    daemon.agents(&["send", "one", "hello there", "--keys"]);
    let input = daemon.path("input");
    eventually("pi read the keys", || {
        lines(&input)
            .contains(&"hello there".to_owned())
            .then_some(())
    })
    .expect("the typed line reached pi");

    daemon.agents(&["stop", "one"]);
    let stopped = daemon.wait_for("one", "stopped", |s| s["state"] == "stopped");
    assert_eq!(stopped["exitReason"], "stopped");
    assert!(stopped["pid"].is_null());

    daemon.agents(&["respawn", "one"]);
    daemon.wait_for("one", "running again", live);
    let started = |n: usize| eventually("pi started", || lines(&args).get(n).cloned()).unwrap();
    let same = format!("--session-id {id} --flag");
    assert_eq!(started(1), same, "the same conversation");

    daemon.agents(&["stop", "one", "--now"]);
    daemon.agents(&["send", "one", "go on"]);
    assert_eq!(started(2), format!("{same} -- go on"));

    daemon.agents(&["pin", "one"]);
    assert_eq!(daemon.session("one").unwrap()["pinned"], true);
    daemon.agents(&["rename", "one", "two"]);
    daemon.agents(&["rm", "-f", "two"]);
    assert!(daemon.sessions().is_empty());
}

#[test]
fn a_background_task_names_its_agent_and_keeps_the_options_of_pi() {
    let daemon = Daemon::new(json!({}));
    let task = ["--", "fix", "the", "login test"];
    let out = daemon.agents(&[&["bg", "--bg", "--model", "m"], &task[..]].concat());
    assert!(
        out.starts_with("fix-login-test started in the background"),
        "{out}"
    );
    let args = daemon.path("args");
    let first = eventually("pi started", || lines(&args).first().cloned()).unwrap();
    assert!(
        first.ends_with(" --model m -- fix the login test"),
        "{first}"
    );
    let session = daemon.session("fix-login-test").unwrap();
    assert_eq!(session["status"]["lastPrompt"], "fix the login test");
    let out = daemon.run(&["agents", "bg", "--bg", "--"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("needs a task"));
}

#[test]
fn a_restart_keeps_running_agents_and_leaves_stopped_ones_alone() {
    let daemon = Daemon::new(json!({}));
    daemon.agents(&["new", "-d", "-n", "keep"]);
    daemon.agents(&["new", "-d", "-n", "ended"]);
    let before = daemon.wait_for("keep", "running", live)["pid"].clone();
    daemon.wait_for("ended", "running", live);
    daemon.agents(&["stop", "ended"]);
    daemon.wait_for("ended", "stopped", |s| s["state"] == "stopped");
    let out = daemon.ok(&["restart"]);
    assert!(
        out.contains("took over") && out.contains("1 agent(s)"),
        "{out}"
    );
    let after = daemon.wait_for("keep", "running after the restart", live);
    assert_eq!(after["pid"], before);
    daemon.agents(&["send", "keep", "still here", "--keys"]);
    eventually("pi read the keys after restart", || {
        lines(&daemon.path("input"))
            .contains(&"still here".to_owned())
            .then_some(())
    })
    .unwrap();
    assert_eq!(daemon.session("ended").unwrap()["state"], "stopped");

    // The list needs no daemon, and an action starts one.
    daemon.ok(&["stop"]);
    assert_eq!(daemon.session("keep").unwrap()["state"], "stopped");
    let status = daemon.run(&["status"]);
    let text = String::from_utf8_lossy(&status.stdout);
    assert!(text.contains("not running"), "{text}");
    daemon.agents(&["rename", "keep", "kept"]);
    assert_eq!(daemon.session("kept").unwrap()["state"], "stopped");
}

#[test]
fn an_unreadable_agent_list_is_kept_for_the_user() {
    let daemon = Daemon::new(json!({}));
    let state = daemon.path("state");
    std::fs::create_dir_all(&state).unwrap();
    let saved = r#"{"version":2,"sessions":[{"id":"newer","kind":"web"}]}"#;
    std::fs::write(state.join("sessions.json"), saved).unwrap();

    let listed = daemon.run(&["agents", "--json"]);
    let stderr = String::from_utf8_lossy(&listed.stderr);
    assert!(!listed.status.success(), "{stderr}");
    assert!(stderr.contains("cannot read"), "{stderr}");

    // A daemon starts without the agents and moves the file instead of saving over it.
    daemon.agents(&["new", "-d", "-n", "fresh"]);
    daemon.wait_for("fresh", "running", live);
    let kept: Vec<_> = std::fs::read_dir(&state)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains("sessions.json.bad-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}\nlog:\n{}", daemon.log());
    assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), saved);
    assert!(daemon.log().contains("cannot read"), "{}", daemon.log());
    daemon.ok(&["stop"]);
}

#[test]
fn a_proxy_pipes_stdio_and_its_unnamed_agent_stops_when_the_client_left() {
    let daemon = Daemon::new(json!({}));
    let mut pipe = daemon.spawn_proxy(&["--daemon", "--mode", "rpc", "--model", "m"]);
    pipe.send(r#"{"type":"get_state"}"#);
    assert_eq!(pipe.line(), r#"echo:{"type":"get_state"}"#);
    let args = lines(&daemon.path("args"));
    assert!(args[0].starts_with("--mode rpc --session-id "), "{args:?}");
    assert!(args[0].ends_with(" --model m"), "{args:?}");

    let (code, stderr) = pipe.finish();
    assert_eq!(code, Some(0), "{stderr}");
    let name = daemon.sessions()[0]["name"].as_str().unwrap().to_owned();
    let ended = daemon.wait_for(&name, "stopped", |s| s["state"] == "stopped");
    assert_eq!(ended["exitReason"], "stopped after its connection closed");
    assert_eq!(ended["transient"], true);
}

#[test]
fn ended_unnamed_proxies_leave_the_list_before_other_agents() {
    let daemon = Daemon::new(json!({"keepEnded": 1}));
    daemon.agents(&["new", "-d", "-n", "mine"]);
    daemon.wait_for("mine", "running", live);
    daemon.agents(&["stop", "mine"]);
    for _ in 0..3 {
        let mut pipe = daemon.spawn_proxy(&["--daemon", "--mode", "rpc"]);
        pipe.send("x");
        pipe.line();
        pipe.finish();
        eventually("the unnamed agent ended", || {
            daemon.sessions().iter().all(|s| !live(s)).then_some(())
        })
        .unwrap();
        // It stays for some seconds, so that a client can still find it.
        assert!(daemon.sessions().len() >= 2);
    }
    assert_eq!(daemon.session("mine").unwrap()["state"], "stopped");
    // Then they make room.
    std::thread::sleep(std::time::Duration::from_secs(21));
    daemon.agents(&["new", "-d", "-n", "next"]);
    let mut names: Vec<_> = daemon
        .sessions()
        .iter()
        .map(|s| s["name"].clone())
        .collect();
    names.sort_by_key(ToString::to_string);
    assert_eq!(names, ["mine", "next"]);
}

#[test]
fn a_crash_restarts_a_named_agent_and_no_unnamed_one() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = Daemon::new(json!({"restart": "on-failure"}));
    let broken = daemon.path("broken-pi");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> {}/args\nread -r line\nexit 3\n",
        daemon.root.path().display()
    );
    std::fs::write(&broken, script).unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    daemon.ok(&["config", "set", "piBin", &broken.display().to_string()]);

    let mut unnamed = daemon.spawn_proxy(&["--daemon", "--mode", "rpc"]);
    unnamed.send("x");
    assert_eq!(unnamed.wait().0, Some(3));
    let mut named = daemon.spawn_proxy(&["--daemon=named", "--mode", "rpc"]);
    named.send("x");
    assert_eq!(named.wait().0, Some(3));
    // The restart of the unnamed agent would come first.
    daemon.wait_for("named", "restarted", |s| s["restarts"] == 1);
    let sessions = daemon.sessions();
    let other = sessions.iter().find(|s| s["name"] != "named").unwrap();
    assert_eq!(other["restarts"], 0);
}

#[test]
fn a_named_proxy_reconnects_and_the_newest_connection_takes_over() {
    let daemon = Daemon::new(json!({}));
    let mut first = daemon.spawn_proxy(&["--daemon=editor", "--mode", "acp"]);
    first.send("a");
    assert_eq!(first.line(), "echo:a");
    let pid = daemon.wait_for("editor", "attached", |s| {
        s["clients"].as_array().is_some_and(|c| c.len() == 1)
    })["pid"]
        .clone();

    let mut second = daemon.spawn_proxy(&["--daemon=editor", "--mode", "acp"]);
    second.send("b");
    assert_eq!(second.line(), "echo:b");
    let (code, stderr) = first.wait();
    assert_eq!(code, Some(1));
    assert!(stderr.contains("another connection took over"), "{stderr}");

    let (code, _) = second.finish();
    assert_eq!(code, Some(0));
    let session = daemon.wait_for("editor", "no client", |s| {
        s["clients"].as_array().is_some_and(|c| c.is_empty())
    });
    assert_eq!(session["pid"], pid, "one pi served both connections");
    assert!(live(&session), "a named session keeps running");
    assert_eq!(lines(&daemon.path("args")).len(), 1);

    let mut wrong = daemon.spawn_proxy(&["--daemon=editor", "--mode", "rpc"]);
    let (code, stderr) = wrong.wait();
    assert_eq!(code, Some(1));
    assert!(stderr.contains("acp mode, not rpc"), "{stderr}");
}

#[test]
fn an_unnamed_proxy_reconnects_to_the_pi_of_its_conversation() {
    let daemon = Daemon::new(json!({}));
    let id = "11111111-2222-4333-8444-555555555555";
    let mut first = daemon.spawn_proxy(&["--daemon", "--mode", "rpc", "--session-id", id]);
    first.send("one");
    assert_eq!(first.line(), "echo:one");
    let mut second = daemon.spawn_proxy(&["--daemon", "--mode", "rpc", "--session-id", id]);
    second.send("two");
    assert_eq!(second.line(), "echo:two");
    assert_eq!(first.wait().0, Some(1));
    assert_eq!(
        daemon.sessions().len(),
        1,
        "no second pi on the same session"
    );
    assert_eq!(lines(&daemon.path("input")), ["one", "two"]);
}

#[test]
fn a_proxy_that_reconnects_to_a_stopping_pi_starts_its_conversation_again() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = Daemon::new(json!({}));
    // A pi that takes three seconds to exit, as the real one does while its extensions shut down.
    let slow = daemon.path("slow-pi");
    let script = format!(
        "#!/bin/sh\ntrap 'touch {0}/stopping; sleep 3; exit 143' TERM\necho \"$*\" >> {0}/args\n\
         while :; do if IFS= read -r line; then echo \"$$:$line\"; else sleep 0.1; fi; done\n",
        daemon.root.path().display()
    );
    std::fs::write(&slow, script).unwrap();
    std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
    daemon.ok(&["config", "set", "piBin", &slow.display().to_string()]);

    let id = "11111111-2222-4333-8444-555555555555";
    let args = ["--daemon", "--mode", "rpc", "--session-id", id];
    let mut first = daemon.spawn_proxy(&args);
    first.send("one");
    let before = first.line();
    let name = daemon.sessions()[0]["name"].as_str().unwrap().to_owned();
    daemon.wait_for(&name, "idle", |s| s["state"] == "idle");
    assert_eq!(first.finish().0, Some(0));
    eventually("the daemon stops pi", || {
        daemon.path("stopping").exists().then_some(())
    })
    .unwrap();

    let mut second = daemon.spawn_proxy(&args);
    second.send("two");
    let after = second.line();
    assert!(after.ends_with(":two"), "{after}");
    assert_ne!(
        before.split(':').next(),
        after.split(':').next(),
        "a new pi"
    );
    assert_eq!(lines(&daemon.path("args")).len(), 2);
    std::thread::sleep(std::time::Duration::from_millis(500));
    second.send("three");
    assert!(second.line().ends_with(":three"));
}

#[test]
fn a_pi_that_ends_at_once_is_started_once() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = Daemon::new(json!({}));
    let broken = daemon.path("broken-pi");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> {}/args\nexit 3\n",
        daemon.root.path().display()
    );
    std::fs::write(&broken, script).unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    daemon.ok(&["config", "set", "piBin", &broken.display().to_string()]);
    for args in [
        &["--daemon", "--mode", "rpc"][..],
        &["--daemon=named", "--mode", "rpc"],
    ] {
        let before = lines(&daemon.path("args")).len();
        assert_ne!(daemon.spawn_proxy(args).wait().0, Some(0));
        assert_eq!(lines(&daemon.path("args")).len(), before + 1, "{args:?}");
    }
}

#[test]
fn the_cli_reports_bad_input_plainly() {
    let daemon = Daemon::new(json!({}));
    let out = daemon.run(&["agents", "proxy", "--daemon", "--model", "m"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--mode rpc or --mode acp"));
    for bad in ["tail", "link"] {
        assert!(!daemon.run(&["agents", bad]).status.success(), "{bad}");
        assert!(!daemon.run(&[bad]).status.success(), "{bad}");
    }
    let out = daemon.run(&["agents", "attach", "nothing-here"]);
    assert!(!out.status.success());
    let out = daemon.run(&["config", "set", "detachKey", "ctrl+c"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("pi needs"));
    daemon.ok(&["config", "set", "keepEnded", "5"]);
    assert_eq!(daemon.ok(&["config", "get", "keepEnded"]).trim(), "5");
}

#[test]
fn a_moved_conversation_starts_when_its_pi_gave_it_up() {
    use std::io::{BufRead, BufReader, Write};
    let daemon = Daemon::new(json!({}));
    daemon.ok(&["start"]);
    let socket = daemon.path("state/daemon.sock");
    let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
    let mut answers = BufReader::new(stream.try_clone().unwrap()).lines();
    let mut call = |method: &str, params: serde_json::Value| {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        writeln!(&stream, "{request}").unwrap();
        let answer = answers.next().unwrap().unwrap();
        serde_json::from_str::<serde_json::Value>(&answer).unwrap()
    };
    let client = json!({"name": "test", "version": "1", "pid": 1});
    call(
        "hello",
        json!({"protocol": 1, "mode": "rpc", "client": client}),
    );
    // This process stands for a pi that another program replaced: its id stays alive.
    let request = json!({"cwd": daemon.work, "name": "moved", "waitPid": std::process::id()});
    let created = call("sessions.create", request);
    let id = created["result"]["id"].as_str().unwrap().to_owned();
    daemon.ok(&["restart"]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        lines(&daemon.path("args")).is_empty(),
        "pi still has the conversation"
    );
    let out = daemon.agents(&["moved", &id]);
    assert!(out.starts_with("moved runs in the background"), "{out}");
    eventually("pi started", || {
        lines(&daemon.path("args")).first().cloned()
    })
    .unwrap();
}
