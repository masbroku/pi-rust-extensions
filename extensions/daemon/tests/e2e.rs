//! The daemon with the real pi (`PI_BIN`) and the mock model: the bridge reports the agent, also a
//! run that began before it connected, `send` reaches pi through it, and the proxy serves RPC. The
//! tests skip without a pi binary.

#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};

use common::{Daemon, Pipe, binary, lines};
use pi_ext_e2e::{MockProvider, Turn, pi_bin_or_skip};
use serde_json::{Value, json};

/// A daemon whose pi uses the mock model and loads this extension from a package.
fn daemon_with_pi(provider: &MockProvider) -> Option<Daemon> {
    let pi = pi_bin_or_skip()?;
    Some(daemon_with(provider, json!({"piBin": pi})))
}

fn daemon_with(provider: &MockProvider, settings: Value) -> Daemon {
    let daemon = Daemon::new(settings);
    let pkg = daemon.path("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    let native = json!({"command": binary(), "args": ["daemon"], "env": {}});
    std::fs::write(
        pkg.join("package.json"),
        json!({"name": "e2e", "pi": {"native": [native]}}).to_string(),
    )
    .unwrap();
    let models = json!({"providers": {"mock": {"baseUrl": provider.url(), "api": "openai-completions", "apiKey": "e2e-key",
        "models": [{"id": "mock-model", "contextWindow": 100000, "maxTokens": 4000}]}}});
    std::fs::write(daemon.agent.join("models.json"), models.to_string()).unwrap();
    let settings =
        json!({"defaultProvider": "mock", "defaultModel": "mock-model", "packages": [pkg]});
    std::fs::write(daemon.agent.join("settings.json"), settings.to_string()).unwrap();
    daemon
}

fn bridged(session: &Value) -> bool {
    session["bridge"] == true
        && session["state"] == "idle"
        && session["status"]["piVersion"].is_string()
}

#[test]
fn a_terminal_session_reports_through_the_bridge_and_takes_prompts() {
    let provider = MockProvider::start(vec![Turn::text("all done")]).unwrap();
    let Some(daemon) = daemon_with_pi(&provider) else {
        return;
    };
    daemon.agents(&["new", "-d", "-n", "e2e"]);
    let session = daemon.wait_for("e2e", "the bridge reported", bridged);
    assert_eq!(session["status"]["model"], "mock/mock-model");
    assert!(session["piSessionFile"].is_string(), "{session:#}");

    daemon.ok(&["restart"]);
    let after = daemon.session("e2e").unwrap();
    assert!(bridged(&after), "{after:#}");
    assert_eq!(after["pid"], session["pid"]);
    let out = daemon.run(&["agents", "send", "e2e", "say done", "--wait"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let session = daemon.wait_for("e2e", "the reply arrived", |s| {
        s["status"]["lastText"] == "all done"
    });
    assert_eq!(session["status"]["lastPrompt"], "say done");
    assert_eq!(session["state"], "idle");
    assert_eq!(provider.requests().len(), 1);

    let tail = daemon.agents(&["logs", "e2e"]);
    assert!(
        tail.contains("say done") && tail.contains("all done"),
        "{tail}"
    );
}

#[test]
fn a_task_from_the_command_line_ends_as_done_and_goes_on_after_a_stop() {
    let turns = vec![Turn::text("first answer"), Turn::text("second answer")];
    let provider = MockProvider::start(turns).unwrap();
    let Some(daemon) = daemon_with_pi(&provider) else {
        return;
    };
    daemon.agents(&["bg", "--bg", "--", "check the build"]);
    let said = |text: &'static str| {
        move |s: &Value| s["attention"] == "done" && s["status"]["lastText"] == text
    };
    daemon.wait_for("check-build", "the first run ended", said("first answer"));
    daemon.agents(&["stop", "check-build"]);
    daemon.agents(&["send", "check-build", "go on"]);
    let session = daemon.wait_for("check-build", "the second run", said("second answer"));
    assert_eq!(session["status"]["lastPrompt"], "go on");
    let messages = provider.requests()[1]["messages"].to_string();
    assert!(
        messages.contains("first answer"),
        "one conversation: {messages}"
    );
}

#[test]
fn the_proxy_serves_rpc_from_a_pi_in_the_daemon() {
    let provider = MockProvider::start(Vec::new()).unwrap();
    let Some(daemon) = daemon_with_pi(&provider) else {
        return;
    };
    let mut pipe = daemon.spawn_proxy(&["--daemon", "--mode", "rpc"]);
    pipe.send(r#"{"id":"state-1","type":"get_state"}"#);
    let response = (0..50)
        .map(|_| pipe.line())
        .find(|line| line.contains("\"state-1\""))
        .expect("a response to get_state");
    let response: Value = serde_json::from_str(&response).unwrap();
    assert_eq!(response["success"], true, "{response}");
    let name = daemon.sessions()[0]["name"].as_str().unwrap().to_owned();
    let session = daemon.wait_for(&name, "the bridge reported", bridged);
    assert_eq!(session["kind"], "rpc");
    let (code, stderr) = pipe.finish();
    assert_eq!(code, Some(0), "{stderr}");
    daemon.wait_for(&name, "stopped after the client left", |s| {
        s["state"] == "stopped"
    });
}

/// How the pi of a test is told to run its extensions on Node.
enum NodeBy {
    Flag,
    Env,
}

/// A JavaScript extension in the package of `daemon` that appends `pi ENGINE` or `agent ENGINE`
/// to the returned file when it loads.
fn add_engine_probe(daemon: &Daemon) -> PathBuf {
    let pkg = daemon.path("pkg");
    let log = daemon.path("engines");
    let probe = format!(
        "import {{ appendFileSync }} from \"node:fs\";\n\
         export default function () {{\n\
         \x20 const who = process.env.PI_DAEMON_SESSION ? \"agent\" : \"pi\";\n\
         \x20 const v8 = /^[1-9]/.test(process.versions.v8 ?? \"\");\n\
         \x20 const engine = v8 && !process.versions.quickjs ? \"node\" : \"quickjs\";\n\
         \x20 appendFileSync({log}, `${{who}} ${{engine}}\\n`);\n\
         }}\n",
        log = json!(log)
    );
    std::fs::write(pkg.join("engine.js"), probe).unwrap();
    let path = pkg.join("package.json");
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    manifest["type"] = json!("module");
    manifest["pi"]["extensions"] = json!(["./engine.js"]);
    std::fs::write(&path, manifest.to_string()).unwrap();
    log
}

/// The lines of the engine probe, or `None` when pi found no Node 22 or later.
fn engines_on_node(engines: &Path) -> Option<Vec<String>> {
    let seen = lines(engines);
    if seen.iter().any(|line| line == "pi quickjs") {
        let required = std::env::var_os("PI_REQUIRE_E2E").is_some_and(|v| v == "1");
        assert!(!required, "pi found no Node 22 or later: {seen:?}");
        eprintln!("skipped: pi found no Node 22 or later");
        return None;
    }
    assert!(seen.iter().any(|line| line == "pi node"), "{seen:?}");
    Some(seen)
}

/// The next JSON record from `pipe` that `wanted` accepts.
fn record(pipe: &Pipe, wanted: impl Fn(&Value) -> bool) -> Value {
    (0..200)
        .filter_map(|_| serde_json::from_str::<Value>(&pipe.line()).ok())
        .find(|record| wanted(record))
        .expect("the record")
}

/// `/background` from a pi that runs its extensions on Node: the agent runs that pi, not Node, and
/// runs its extensions on Node too.
fn background_from_pi_on_node(by: NodeBy) {
    let provider = MockProvider::start(vec![Turn::text("all done")]).unwrap();
    let Some(pi) = pi_bin_or_skip() else {
        return;
    };
    let daemon = daemon_with(&provider, json!({"piBin": null}));
    let engines = add_engine_probe(&daemon);
    let mut command = daemon.program(&pi, &["--mode", "rpc"]);
    match by {
        NodeBy::Flag => command.args(["--extension-runtime", "node"]),
        NodeBy::Env => command.env("PI_EXTENSION_RUNTIME", "node"),
    };
    let mut pipe = Pipe::spawn(command);
    pipe.send(r#"{"id":"1","type":"prompt","message":"/background check the build"}"#);
    let session = daemon.wait_for("check-build", "the run ended", |s| {
        s["status"]["lastText"] == "all done" || s["state"] == "failed"
    });
    let Some(seen) = engines_on_node(&engines) else {
        return;
    };
    assert_eq!(session["program"], json!(pi), "{session:#}");
    assert_eq!(session["bridge"], true, "{session:#}");
    assert!(
        seen.iter().any(|line| line == "agent node"),
        "the agent ran its extensions on QuickJS: {seen:?}"
    );
}

#[test]
fn an_agent_of_pi_with_extension_runtime_node_runs_on_node() {
    background_from_pi_on_node(NodeBy::Flag);
}

#[test]
fn an_agent_of_pi_with_pi_extension_runtime_node_runs_on_node() {
    background_from_pi_on_node(NodeBy::Env);
}

#[test]
fn a_conversation_of_pi_on_node_moves_to_an_agent_on_node() {
    let turns = vec![Turn::text("first answer"), Turn::text("second answer")];
    let provider = MockProvider::start(turns).unwrap();
    let Some(pi) = pi_bin_or_skip() else {
        return;
    };
    let daemon = daemon_with(&provider, json!({"piBin": null}));
    let engines = add_engine_probe(&daemon);
    let command = daemon.program(&pi, &["--mode", "rpc", "--extension-runtime", "node"]);
    let mut pipe = Pipe::spawn(command);
    pipe.send(r#"{"id":"1","type":"prompt","message":"check the build"}"#);
    record(&pipe, |r| r["type"] == "agent_end");
    pipe.send(r#"{"id":"2","type":"prompt","message":"/background go on"}"#);
    let confirm = record(&pipe, |r| {
        r["type"] == "extension_ui_request" && r["method"] == "confirm"
    });
    let answer = json!({"type": "extension_ui_response", "id": confirm["id"], "confirmed": true});
    pipe.send(&answer.to_string());
    // pi answers the prompt once `/background` handed the conversation over, and in RPC mode exits
    // once its client closes its input.
    record(&pipe, |r| r["id"] == "2" && r["type"] == "response");
    let (code, stderr) = pipe.finish();
    assert_eq!(code, Some(0), "{stderr}");

    let session = daemon.wait_for("check-build", "the moved run ended", |s| {
        s["status"]["lastText"] == "second answer" || s["state"] == "failed"
    });
    let Some(seen) = engines_on_node(&engines) else {
        return;
    };
    assert_eq!(session["program"], json!(pi), "{session:#}");
    assert_eq!(session["args"][2], "--session", "{session:#}");
    assert!(seen.iter().any(|line| line == "agent node"), "{seen:?}");
    let messages = provider.requests()[1]["messages"].to_string();
    assert!(
        messages.contains("first answer"),
        "one conversation: {messages}"
    );
}
