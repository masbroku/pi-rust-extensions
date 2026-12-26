use pi_ext_sdk::activity::{CHANNEL, SYNC};
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::test_util::TestHost;

#[tokio::test]
async fn publish_deduplicates_replays_and_clears_only_in_tui() {
    let ext = Extension::new("test").on("input", |ev: EventCtx| async move {
        let text = ev.event()["text"].as_str();
        ev.host().publish_activity("build", text).await;
        ev.host().publish_activity("build", text).await;
        Ok(EventReply::none())
    });
    let mut host = TestHost::start(ext);
    host.initialize().await;
    let event = |mode: &str, text: Value| {
        json!({
            "name":"input","event":{"text":text},"ctx":{"sessionId":"one","mode":mode,"hasUI":true}
        })
    };
    let message = |text: Value| {
        json!({
            "channel": CHANNEL, "data":{"sessionId":"one","id":"build","text":text}
        })
    };
    host.request(1, "event", event("rpc", json!("hidden")))
        .await;
    host.expect_response(1).await;
    host.request(2, "event", event("tui", json!("running")))
        .await;
    let (id, params) = host.expect_request("events.subscribe").await;
    assert_eq!(params["channel"], SYNC);
    host.answer(&id, Value::Null).await;
    let (id, params) = host.expect_request("events.emit").await;
    assert_eq!(params, message(json!("running")));
    host.answer(&id, Value::Null).await;
    host.expect_response(2).await;
    for session in ["other", "one"] {
        host.notify(
            "events.message",
            json!({"channel":SYNC,"data":{"sessionId":session}}),
        )
        .await;
    }
    let (id, params) = host.expect_request("events.emit").await;
    assert_eq!(params, message(json!("running")));
    host.answer(&id, Value::Null).await;
    host.request(3, "event", event("tui", Value::Null)).await;
    let (id, params) = host.expect_request("events.emit").await;
    assert_eq!(params, message(Value::Null));
    host.answer(&id, Value::Null).await;
    host.expect_response(3).await;
    host.finish().await.unwrap();
}
