use super::{Fixture, stripped};
use pi_ext_sdk::style;
use serde_json::{Value, json};
use std::fs;
use std::process::Command;

impl Fixture {
    async fn next(&mut self, target: &str) -> Value {
        loop {
            let message = self.host.recv().await;
            let method = message["method"]
                .as_str()
                .expect("unexpected command response");
            let params = &message["params"];
            self.calls.push((method.to_owned(), params.clone()));
            if method != "ui.custom" && message.get("id").is_some() {
                self.host.answer(&message["id"], Value::Null).await;
            }
            if method == target {
                return message;
            }
        }
    }
    async fn key(&mut self, surface: &Value, data: &str) {
        self.host
            .notify("ui.key", json!({"surface":surface,"data":data}))
            .await;
    }
    async fn footer_after(&mut self, method: &str, params: Value) -> String {
        self.host.notify(method, params).await;
        let msg = self.next("ui.setFooter").await;
        stripped(&msg["params"]["lines"]).join("\n")
    }
}

#[tokio::test]
async fn disabled_live_fields_skip_streaming_until_enabled() {
    let mut f = Fixture::new(json!({"components":{"workingLine":{"enabled":false}}})).await;
    f.event("session_start", json!({})).await;
    let events = f.last("register.events")["events"].as_array().unwrap();
    assert!(events.contains(&json!("message_end")));
    assert!(!events.contains(&json!("message_update")));
    f.command("format $token_rate").await;
    assert_eq!(
        f.last("register.events")["events"],
        json!(["message_update"])
    );
}

#[tokio::test]
async fn native_footer_uses_current_prompt_width() {
    let mut f = Fixture::start(json!({}), true).await;
    f.event("session_start", json!({})).await;
    f.footer_after("ui.resize", json!({"surface":"footer","width":12}))
        .await;
    f.command("footer disable").await;
    f.event("model_select", json!({})).await;
    let chat = f.last("ui.setChatStyle");
    assert_eq!(
        style::strip(chat["promptMetadata"].as_str().unwrap()),
        "gpt-5  OpenAI  high"
    );
}

#[tokio::test]
async fn prompt_rail_owns_the_metadata_row() {
    let mut f = Fixture::start(json!({}), true).await;
    f.event("session_start", json!({})).await;
    for (preset, layout, message) in [
        ("opencode", "spaced-rail", "framed"),
        ("opencode-copy-friendly", "spaced", "framed-copy-friendly"),
        ("rail", "rail", "compact"),
    ] {
        f.command(&format!("preset {preset}")).await;
        let chat = f.last("ui.setChatStyle");
        assert_eq!(chat["promptLayout"], layout);
        assert_eq!(chat["userMessageStyle"], message);
        if layout == "rail" {
            assert!(chat.get("promptMetadata").is_none());
        } else {
            assert_eq!(
                style::strip(chat["promptMetadata"].as_str().unwrap()),
                "gpt-5  OpenAI  high"
            );
        }
        assert!(!f.calls.iter().any(|(name, _)| name == "ui.setWidget"));
    }
    f.command("preset minimalist").await;
    assert_eq!(f.last("ui.setChatStyle")["promptLayout"], "frame");
    assert!(f.last("ui.setWidget")["lines"].is_array());
}

#[tokio::test]
async fn hidden_statuses_resize_and_change_without_republishing() {
    let mut f=Fixture::new(json!({"components":{
        "editor":{"enabled":false},"footer":{"style":"hidden"},
        "extensionStatuses":{"visibility":{"secret":"hide"},"hidden":{"placements":{"ci":"right","job":"middle"}}}
    }})).await;
    f.ctx["terminalWidth"] = json!(23);
    f.ctx["footer"]["extensionStatuses"] = json!({"aaa":"A","ci":"pass","job":"run","secret":"x"});
    f.event("session_start", json!({})).await;
    let initial = stripped(&f.last("ui.setFooter")["lines"]);
    assert_eq!(initial, ["A         run      pass"]);
    let shrunk = f
        .footer_after("ui.resize", json!({"surface":"footer","width":9}))
        .await;
    assert_eq!(style::visible_width(&shrunk), 9);
    let changed = f
        .footer_after(
            "footer.changed",
            json!({"footer":{"extensionStatuses":{"aaa":"new\u{1b}[2J","ci":"ok"}}}),
        )
        .await;
    assert_eq!(changed, "new    ok");
    assert!(!f.calls.iter().any(|(m, _)| m == "ui.setStatus"));
}

#[tokio::test]
async fn variable_publisher_updates_and_removes_a_field() {
    let mut f = Fixture::initialize(
        json!({"components":{"footer":{"styles":{"starship":{
            "format":"$cwd$join_sep($issue)","variables":{"issue":"example:issue"}
        }}}}}),
        false,
        false,
    )
    .await;
    f.event("session_start", json!({})).await;
    while f
        .calls
        .iter()
        .filter(|(m, _)| m == "events.subscribe")
        .count()
        < 2
    {
        f.next("events.subscribe").await;
    }
    let update = |text: &str| json!({"channel":"zentui:variable","data":{"key":"example:issue","text":text}});
    let row = f.footer_after("events.message", update("#12 $cwd")).await;
    assert_eq!(row.trim(), "pi | #12 $cwd");
    assert_eq!(
        f.footer_after("events.message", update("")).await.trim(),
        "pi"
    );
}

#[tokio::test]
async fn keyboard_panel_navigates_and_saves() {
    let mut f = Fixture::new(json!({"components":{"footer":{"style":"hidden"}}})).await;
    f.event("session_start", json!({})).await;
    f.host
        .request(
            7,
            "command.run",
            json!({"name":"zentui","args":"git","ctx":f.ctx}),
        )
        .await;
    let panel = f.next("ui.custom").await;
    let surface = &panel["params"]["surface"];
    let lines = stripped(&panel["params"]["lines"]);
    assert!(lines.iter().any(|s| s.contains("require Starship")));
    assert_eq!(
        f.config(),
        json!({"components":{"footer":{"style":"hidden"}}})
    );
    f.key(surface, "\r").await;
    f.next("ui.update").await;
    assert_eq!(f.config()["components"]["footer"]["style"], "native");
    f.key(surface, "\t").await;
    let updated = f.next("ui.update").await;
    assert!(stripped(&updated["params"]["lines"])[0].contains("Extension statuses"));
    f.key(surface, "\x1b").await;
    f.next("ui.close").await;
    f.host.answer(&panel["id"], json!({"result":null})).await;
    assert_eq!(f.host.expect_response(7).await["result"], Value::Null);
}

#[tokio::test]
async fn trusted_project_reports_package_and_local_git_state() {
    let mut f = Fixture::new(
        json!({"icons":{"mode":"ascii"},"components":{"footer":{"styles":{"starship":{
            "format":"$branch$join_sep$status$join_sep$package_version", "responsive":false
        }}}}}),
    )
    .await;
    let repo = f.dir.join("repo");
    fs::create_dir(&repo).unwrap();
    let output = Command::new("git")
        .current_dir(&repo)
        .args(["init", "--initial-branch=fixture", "--quiet"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::write(repo.join("package.json"), r#"{"version":"1.2.3"}"#).unwrap();
    f.ctx["cwd"] = json!(repo);
    f.ctx["footer"]["gitBranch"] = Value::Null;
    f.ctx["isProjectTrusted"] = json!(true);
    f.event("session_start", json!({})).await;
    if !stripped(&f.last("ui.setFooter")["lines"])[0].contains("fixture") {
        f.next("ui.setFooter").await;
    }
    assert_eq!(
        stripped(&f.last("ui.setFooter")["lines"])[0].trim(),
        "* fixture | [?] | 1.2.3"
    );
}
