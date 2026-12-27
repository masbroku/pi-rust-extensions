use super::*;

fn event(tool: &str, text: &str) -> Value {
    json!({"toolName":tool, "input":{"command":"printf output", "path":"lib.rs"},
        "content":[{"type":"text", "text":text, "extra":42}],"details":{"other":1}})
}

fn result(event: &Value, cfg: &Compaction) -> Value {
    compact(event, cfg).unwrap().0.patch.unwrap()
}

#[test]
fn exact_reads_errors_and_prior_compaction_pass_through() {
    let mut cfg = Compaction::default();
    let text = "\x1b[32mgreen\x1b[0m\n".repeat(2000);
    for tool in ["read", "edit", "tool_result_get"] {
        assert!(compact(&event(tool, &text), &cfg).is_none());
    }
    for flag in [
        json!({"toolResults":{"resultId":"x"}}),
        json!({"rtkCompaction":{}}),
    ] {
        let mut bash = event("bash", &text);
        bash["details"] = flag;
        assert!(compact(&bash, &cfg).is_none());
    }
    let mut bash = event("bash", &text);
    bash["isError"] = json!(true);
    assert!(compact(&bash, &cfg).is_none());
    cfg.read_compaction.enabled = true;
    for input in [
        json!({"path":"lib.rs","offset":1}),
        json!({"path":"lib.rs","limit":3}),
        json!({"path":".agents/skills/x/SKILL.md"}),
        json!({"path":"C:\\pi\\skills\\abc.md"}),
    ] {
        let mut read = event("read", &text);
        read["input"] = input;
        assert!(compact(&read, &cfg).is_none());
    }
    assert!(compact(&event("read", &"a".repeat(15_000)), &cfg).is_none());
}

#[test]
fn truncation_preserves_both_ends_and_whole_anchors() {
    let mut cfg = Compaction::default();
    cfg.read_compaction.enabled = true;
    cfg.truncate.max_chars = 1000;
    let raw: String = (1..=150)
        .map(|i| format!("{i}#AB:🦀 source line {i}\n"))
        .collect();
    for smart in [false, true] {
        cfg.smart_truncate.enabled = smart;
        cfg.smart_truncate.max_lines = 40;
        let patch = result(&event("read", &raw), &cfg);
        let text = patch["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("1#AB:") && text.ends_with("source line 150\n"));
        assert!(text.chars().count() <= 1000);
        assert!(text.contains("middle omitted"));
        if smart {
            assert_eq!(text.lines().count(), 40);
        }
        for line in text.lines().filter(|s| !s.starts_with("[RTK:")) {
            assert!(raw.lines().any(|s| s == line));
        }
    }
    let wide = "🦀".repeat(1001);
    assert_eq!(
        by_chars(&wide, 1000, false, false).unwrap().chars().count(),
        1000
    );
    assert!(by_chars(&wide, 1001, false, false).is_none());
}

#[test]
fn keeps_non_text_blocks_and_counts_unicode_characters() {
    let mut ev = event("bash", "\x1b[31m🦀\x1b[0m");
    let image = json!({"type":"image","data":"abcd"});
    ev["content"].as_array_mut().unwrap().push(image.clone());
    let (reply, saved) = compact(&ev, &Compaction::default()).unwrap();
    let patch = reply.patch.unwrap();
    assert_eq!(patch["content"][0]["extra"], 42);
    assert_eq!(patch["content"][0]["text"], "🦀");
    assert_eq!(patch["content"][1], image);
    assert_eq!(saved, 9);
    assert_eq!(patch["details"]["rtkCompaction"]["compactedCharCount"], 1);
    assert!(patch["details"].get("other").is_none());
}

#[test]
fn keeps_unchanged_blocks_between_truncated_results() {
    let large = json!({"type":"text", "text":"x".repeat(30_000)});
    let unchanged = json!({"type":"text", "text":"keep"});
    let mut ev = event("bash", "");
    ev["content"] = json!([unchanged, large, unchanged, large, unchanged]);
    let patch = result(&ev, &Compaction::default());
    assert_eq!(patch["content"].as_array().unwrap().len(), 5);
    for index in [0, 2, 4] {
        assert_eq!(patch["content"][index], unchanged);
    }
    for index in [1, 3] {
        assert_eq!(
            patch["content"][index]["text"].as_str().unwrap().len(),
            20_000
        );
    }
}

#[test]
fn default_truncation_waits_for_the_tool_results_storage_threshold() {
    let cfg = Compaction::default();
    let threshold = pi_ext_tool_results::config::Settings::default().threshold;
    assert_eq!(cfg.truncate.max_chars, threshold);
    assert!(compact(&event("bash", &"x".repeat(threshold)), &cfg).is_none());
    for command in ["rtk recall 1", "  rtk  recall 1", "rtk\trecall\t1"] {
        let mut ev = event("bash", &"x".repeat(threshold + 1));
        ev["input"]["command"] = json!(command);
        assert!(compact(&ev, &cfg).is_none());
    }
}

#[test]
fn grep_tail_keeps_the_filename_after_truncation() {
    let mut cfg = Compaction::default();
    cfg.truncate.max_chars = 1000;
    let raw = format!(
        "{}{}",
        "a.rs:1:match a\n".repeat(100),
        "b.rs:2:match b\n".repeat(100)
    );
    let patch = result(&event("grep", &raw), &cfg);
    let tail = patch["content"][0]["text"]
        .as_str()
        .unwrap()
        .split_once(GAP)
        .unwrap()
        .1;
    assert!(tail.starts_with("b.rs:2:match b\n"), "{tail}");
    let long = format!("file.rs:3:{}", "x".repeat(3000));
    let patch = result(&event("grep", &long), &cfg);
    assert!(
        patch["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("file.rs:3:")
    );

    let repeated = "long_filename.rs:4:match\n".repeat(60);
    let patch = result(&event("grep", &repeated), &cfg);
    let grouped = patch["content"][0]["text"].as_str().unwrap();
    assert!(!grouped.contains(GAP));
    assert_eq!(grouped.matches("4:match").count(), 60);
}

#[test]
fn run_arguments_are_not_build_or_test_subcommands() {
    for command in ["cargo run test", "go run build"] {
        let mut ev = event(
            "bash",
            &"PASS application\nChecking application\n".repeat(20),
        );
        ev["input"]["command"] = json!(command);
        assert!(compact(&ev, &Compaction::default()).is_none());
    }
}

#[test]
fn groups_adjacent_paths_without_reordering_diagnostics() {
    let raw = "C:\\file:1:a\nC:\\file:2:b\nwarning\nC:\\file:4:c\nother:2:d";
    let expected = "C:\\file:\n1:a\n2:b\nwarning\nC:\\file:4:c\nother:2:d";
    let mut cfg = Compaction::default();
    let ev = event("grep", raw);
    assert_eq!(result(&ev, &cfg)["content"][0]["text"], expected);
    cfg.group_search_output = false;
    assert!(compact(&ev, &cfg).is_none());
}

#[test]
fn filters_progress_not_failures_or_compound_commands() {
    for (cmd, noise) in [
        ("cargo test", "test tests::passed ... ok\n"),
        ("cargo build", "   Compiling example v1.0\n"),
        ("git status", "  (use \"git add\" to update)\n"),
        ("cargo clippy", "    Checking workspace v1.0\n"),
    ] {
        let raw = format!(
            "{}warning: check this\ntest x ... FAILED\n",
            noise.repeat(12)
        );
        let mut ev = event("bash", &raw);
        ev["input"]["command"] = json!(cmd);
        let cfg = Compaction::default();
        let patch = result(&ev, &cfg);
        let text = patch["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("warning: check this\ntest x ... FAILED"));
        assert!(!text.contains(noise));
        ev["input"]["command"] = json!(format!("{cmd} && cat log"));
        assert!(compact(&ev, &cfg).is_none());
    }
}

#[test]
fn source_filters_require_both_switches() {
    let raw = "// verbose note\n        call();\n".repeat(100);
    let ev = event("read", &raw);
    let mut cfg = Compaction::default();
    cfg.read_compaction.enabled = true;
    cfg.source_code_filtering = Filter::Minimal;
    assert!(compact(&ev, &cfg).is_none());
    cfg.source_code_filtering_enabled = true;
    let minimal = result(&ev, &cfg);
    let text = minimal["content"][0]["text"].as_str().unwrap();
    assert!(!text.contains("verbose note") && text.contains("call();"));
    cfg.source_code_filtering = Filter::Aggressive;
    assert!(
        !result(&ev, &cfg)["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("call();")
    );
}
