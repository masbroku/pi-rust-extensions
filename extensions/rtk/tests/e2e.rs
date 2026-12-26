#![cfg(unix)]

use pi_ext_e2e::{Run, Turn, cargo_bin, json, pi_bin_or_skip};

#[test]
fn pi_executes_only_the_selected_rewrite_and_sends_clean_text() {
    if pi_bin_or_skip().is_none() {
        return;
    }
    let binary = cargo_bin("pi-rust-ext", "pi-rust-ext-extra");
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    for (config, path, expected) in [
        ("{}", fixtures, "rewritten"),
        (r#"{"mode":"suggest"}"#, fixtures, "original"),
        (r#"{"enabled":false}"#, fixtures, "original"),
        ("{}", "/no-rtk", "original"),
    ] {
        let output = Run::new(&binary)
            .args(["rtk"])
            .env("PATH", path)
            .file("agent/ext/rtk.json", config)
            .turns([
                Turn::tool_call("bash", json!({"command":"echo original", "timeout":5})),
                Turn::text("done"),
            ])
            .run()
            .unwrap();
        assert!(output.status.success(), "{}", output.stderr);
        let message = output.requests[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["role"] == "tool")
            .unwrap();
        let content = &message["content"];
        let text = content
            .as_str()
            .or_else(|| content[0]["text"].as_str())
            .unwrap();
        assert_eq!(text.trim(), expected, "{config}: {}", output.stderr);
        if expected == "rewritten" {
            let result = &output.tool_results("bash")[0]["result"];
            assert_eq!(
                result["details"]["rtkCompaction"]["techniques"],
                json!(["ansi"])
            );
        }
    }
}
