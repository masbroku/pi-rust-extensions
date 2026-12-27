//! The extension under the real pi binary.

use pi_ext_e2e::{Run, TempDir, Turn, Value, cargo_bin, json, pi_bin_or_skip};

fn run() -> Run {
    Run::new(cargo_bin("pi-rust-ext", "pi-rust-ext")).args(["turn-stats"])
}

#[test]
fn each_turn_is_recorded_in_the_session() {
    if pi_bin_or_skip().is_none() {
        return;
    }
    let output = run()
        .turns([
            Turn::tool_call("bash", json!({ "command": "echo hi" })),
            Turn::text("done"),
        ])
        .prompt("Say hi")
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr);
    let entries: Vec<&Value> = output
        .events_of("entry_appended")
        .into_iter()
        .map(|event| &event["entry"])
        .filter(|entry| entry["customType"] == "tps")
        .collect();
    assert_eq!(entries.len(), 2, "{}", output.stdout);
    for entry in entries {
        let data = &entry["data"];
        assert_eq!(data["model"]["modelId"], output.requests[0]["model"]);
        assert!(data["timing"]["ttftMs"].is_f64(), "{data}");
        assert_eq!(
            data["tps"],
            Value::Null,
            "the mock sends everything at once"
        );
        assert_eq!(data["cost"], Value::Null, "a local model costs nothing");
    }
}

#[test]
fn the_export_is_a_tree_of_its_own() {
    if pi_bin_or_skip().is_none() {
        return;
    }
    // pi opens a session only when its directory exists.
    let cwd = env!("CARGO_MANIFEST_DIR");
    let time = "2026-01-02T03:04:05.000Z";
    let user = json!({ "role": "user", "content": "hi", "timestamp": 1 });
    let stats = json!({
        "model": { "provider": "openai", "modelId": "gpt-5" },
        "tokens": { "input": 5, "output": 6, "cacheRead": 0, "cacheWrite": 0, "total": 11 },
        "timing": { "ttftMs": 1, "totalMs": 2 }, "tps": 42.5, "timestamp": 3
    });
    let lines = [
        json!({ "type": "session", "version": 3, "id": "01a2b8ce-e93d-7042-b8e9-461e26f492e1", "timestamp": time, "cwd": cwd }),
        json!({ "type": "model_change", "id": "aaaaaaa1", "parentId": null, "timestamp": time, "provider": "openai", "modelId": "gpt-5" }),
        json!({ "type": "message", "id": "aaaaaaa2", "parentId": "aaaaaaa1", "timestamp": time, "message": user }),
        json!({ "type": "custom", "customType": "tps", "id": "aaaaaaa3", "parentId": "aaaaaaa2", "timestamp": time, "data": stats }),
        // The other branch ends here, so it is the current one.
        json!({ "type": "message", "id": "aaaaaaa4", "parentId": "aaaaaaa1", "timestamp": time, "message": user }),
        json!({ "type": "custom", "customType": "tps", "id": "aaaaaaa5", "parentId": "aaaaaaa4", "timestamp": time, "data": { "message": "TPS 1.0 tok/s", "timestamp": 4 } }),
    ];
    let session: Vec<String> = lines.iter().map(Value::to_string).collect();
    for (args, ids) in [
        ("tps", vec!["aaaaaaa1", "aaaaaaa5"]),
        ("--full tps", vec!["aaaaaaa1", "aaaaaaa3", "aaaaaaa5"]),
    ] {
        let cache = TempDir::new().unwrap();
        let output = run()
            .env("XDG_CACHE_HOME", cache.path().display().to_string())
            .file("work/session.jsonl", session.join("\n") + "\n")
            .pi_args(["--session", "session.jsonl"])
            .prompt(format!("/turn-export {args}"))
            .run()
            .unwrap();
        assert!(output.status.success(), "{}", output.stderr);
        let files: Vec<_> = std::fs::read_dir(cache.path().join("pi-turn-stats"))
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        let text = std::fs::read_to_string(&files[0]).unwrap();
        let entries: Vec<Value> = text.lines().map(|line| line.parse().unwrap()).collect();
        // pi itself can add a model change at the end of a resumed session.
        let entries: Vec<&Value> = entries
            .iter()
            .filter(|entry| entry["id"].as_str().unwrap().starts_with("aaaaaaa"))
            .collect();
        let found: Vec<&str> = entries.iter().map(|e| e["id"].as_str().unwrap()).collect();
        assert_eq!(found, ids);
        assert_eq!(entries[0]["parentId"], Value::Null);
        for entry in &entries[1..] {
            assert_eq!(entry["parentId"], "aaaaaaa1", "messages are left out");
        }
    }
}
