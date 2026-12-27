use pi_ext_sdk::test_util::TestHost;
use serde_json::{Value, json};

async fn request(host: &mut TestHost, method: &str, mut params: Value) -> (Value, Vec<String>) {
    params["ctx"] = json!({"cwd":"/work", "hasUI":true, "sessionId":"test"});
    let mut notes = Vec::new();
    let reply = host
        .drive(1, method, params, |method, params| match method {
            "ui.select" => {
                assert_eq!(params["title"], "RTK settings");
                params["options"][0].clone()
            }
            "ui.notify" => {
                notes.push(params["message"].as_str().unwrap().to_owned());
                Value::Null
            }
            "ui.confirm" => json!(true),
            _ => panic!("unexpected {method}: {params}"),
        })
        .await;
    assert!(reply.get("error").is_none(), "{reply}");
    (reply["result"].clone(), notes)
}

async fn command(host: &mut TestHost, args: &str) -> String {
    let (_, notes) = request(host, "command.run", json!({"name":"rtk","args":args})).await;
    notes.join("\n")
}

async fn output(host: &mut TestHost) -> Value {
    request(
        host,
        "event",
        json!({"name":"tool_result","event":{
            "type":"tool_result", "toolName":"bash", "input":{"command":"echo ok"},
            "content":[{"type":"text", "text":"\u{1b}[31mok\u{1b}[0m"}]
        }}),
    )
    .await
    .0
}

#[tokio::test]
async fn menu_reload_reset_and_stats_use_session_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut host =
        TestHost::start(pi_ext_rtk::extension()).agent_dir(dir.path().display().to_string());
    let init = host.initialize().await;
    assert_eq!(
        init["events"],
        json!(["session_start", "tool_call", "tool_result"])
    );
    assert_eq!(init["commands"][0]["name"], "rtk");
    let start = json!({"name":"session_start","event":{"type":"session_start"}});
    request(&mut host, "event", start.clone()).await;
    assert_eq!(output(&mut host).await["patch"]["content"][0]["text"], "ok");
    assert!(
        command(&mut host, "stats")
            .await
            .contains("9 characters saved")
    );
    command(&mut host, "").await;
    assert_eq!(output(&mut host).await, json!({}));
    let file = dir.path().join("ext/rtk.json");
    assert!(std::fs::read_to_string(&file).unwrap().contains("false"));
    std::fs::write(&file, r#"{"enabled":true,"mode":"suggest"}"#).unwrap();
    command(&mut host, "reload").await;
    assert!(command(&mut host, "show").await.contains("suggest"));
    assert!(output(&mut host).await["patch"].is_object());
    assert!(
        command(&mut host, "stats")
            .await
            .contains("18 characters saved")
    );
    command(&mut host, "clear-stats").await;
    assert!(
        !command(&mut host, "stats")
            .await
            .contains("characters saved")
    );
    command(&mut host, "reset").await;
    assert!(command(&mut host, "show").await.contains("rewrite"));
    std::fs::write(&file, "{").unwrap();
    let (_, errors) = request(&mut host, "event", start).await;
    assert!(errors[0].contains("disabled"));
    assert_eq!(output(&mut host).await, json!({}));
    host.finish().await.unwrap();
}
