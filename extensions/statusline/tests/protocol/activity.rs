use super::*;

#[tokio::test]
async fn activity_redraws_without_turns_and_does_not_cross_sessions() {
    let dirs = Dirs::new("activity");
    dirs.write(
        &dirs.agent().join("ext/statusline.json"),
        json!({"segments":["model"]}),
    );
    let mut host = TestHost::start(extension(PathBuf::from("/nonexistent-home")));
    host.initialize_in(dirs.cwd().to_str().unwrap(), dirs.agent().to_str().unwrap())
        .await;
    let mut seen = Seen::default();
    let start = |session: &str| {
        let mut ctx = ctx(&dirs.cwd(), false);
        ctx["sessionId"] = json!(session);
        json!({"name":"session_start","event":{},"ctx":ctx})
    };
    let update = |session: &str, id: &str, text: Value| {
        json!({
            "channel":"statusline:activity",
            "data":{"sessionId":session,"id":id,"text":text}
        })
    };
    host.request(1, "event", start("one")).await;
    pump(&mut host, &mut seen, 1, |s| {
        s.responded && !s.footers.is_empty()
    })
    .await;
    assert_eq!(seen.activity_syncs, [json!("one")]);
    let initial = seen.footers.last().unwrap().clone();
    for (id, text, expected) in [
        (
            "daemon",
            json!("\u{1b}[31m⧉ 2 working\u{1b}[0m\n\t now"),
            "⧉ 2 working now",
        ),
        (
            "subagents",
            json!("agents: 1 running"),
            "agents: 1 running • ⧉ 2 working now",
        ),
        ("daemon", Value::Null, "agents: 1 running"),
    ] {
        host.notify("events.message", update("one", id, text)).await;
        let count = seen.footers.len();
        pump(&mut host, &mut seen, 1, |s| s.footers.len() > count).await;
        let row = &seen.footers.last().unwrap()[1];
        assert_eq!(strip(row), expected);
        assert!(!row.contains("\u{1b}[31m"));
    }
    seen.responded = false;
    host.request(2, "event", start("two")).await;
    pump(&mut host, &mut seen, 2, |s| s.responded).await;
    assert_eq!(seen.footers.last(), Some(&initial));
    assert_eq!(seen.activity_syncs, [json!("one"), json!("two")]);
    assert_eq!(seen.activity_subscriptions, 1);
    let count = seen.footers.len();
    for data in [
        update("one", "daemon", json!("stale")),
        update("two", "bad id", json!("bad")),
        update("two", "daemon", json!(["bad"])),
        update("two", "background-tasks", json!("bg: 2 running")),
    ] {
        host.notify("events.message", data).await;
    }
    pump(&mut host, &mut seen, 2, |s| s.footers.len() > count).await;
    assert_eq!(strip(&seen.footers.last().unwrap()[1]), "bg: 2 running");
    host.notify(
        "events.message",
        update("two", "background-tasks", Value::Null),
    )
    .await;
    pump(&mut host, &mut seen, 2, |s| {
        s.footers.last() == Some(&initial)
    })
    .await;
    host.finish().await.unwrap();
}
