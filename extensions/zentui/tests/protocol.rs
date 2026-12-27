//! Exercise pi-ext-sdk's actual JSON-RPC server, not isolated formatter functions.
use pi_ext_sdk::{style, test_util::TestHost};
use pi_ext_zentui::extension_at;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "protocol/live.rs"]
mod live;

static ORACLE: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("oracle.json")).unwrap());

struct Fixture {
    dir: PathBuf,
    host: TestHost,
    ctx: Value,
    init: Value,
    calls: Vec<(String, Value)>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

impl Fixture {
    async fn new(config: Value) -> Self {
        Self::start(config, false).await
    }
    async fn start(config: Value, rail: bool) -> Self {
        Self::initialize(config, rail, true).await
    }
    async fn initialize(config: Value, rail: bool, ui: bool) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pi-zentui-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("zentui.json"), config.to_string()).unwrap();
        let mut host = TestHost::start(extension_at(&dir));
        let mut init_request = json!({
            "protocolVersion":1, "piVersion":"0.13.9", "cwd":"/work/pi", "agentDir":dir,
            "extensionPath":"native:test/zentui", "platform":"linux", "mode":if ui {"tui"} else {"print"}, "hasUI":ui,
            "flags":{}, "features":["toolRenderers","ui.chatStyle","ui.working","theme_changed","footer_changed"]
        });
        if rail {
            init_request["features"]
                .as_array_mut()
                .unwrap()
                .push(json!("ui.promptRail"));
        }
        host.request(0, "initialize", init_request).await;
        let init = host.expect_response(0).await["result"].clone();
        assert_eq!(init["commands"][0]["name"], "zentui");
        host.notify("initialized", json!({})).await;
        let ctx = json!({
            "cwd":"/work/pi", "mode":"tui", "hasUI":true, "terminalWidth":125,
            "model":{"id":"gpt-5","name":"GPT-5","provider":"openai","contextWindow":128000},
            "thinkingLevel":"high", "sessionName":"Review",
            "footer":{"gitBranch":"main","sessionStats":{
                "input":1500,"output":192,"cacheRead":200,"cacheWrite":10,"cacheHitRate":37.5,
                "cost":0.1234,"contextPercent":72.5,"contextWindow":128000,"autoCompact":true,"subscription":true
            }}
        });
        Self {
            dir,
            host,
            ctx,
            init,
            calls: vec![],
        }
    }
    async fn send(&mut self, method: &str, params: Value) -> Value {
        let response = self
            .host
            .drive(1, method, params, |name, p| {
                self.calls.push((name.to_string(), p.clone()));
                Value::Null
            })
            .await;
        assert!(response.get("error").is_none(), "{method}: {response}");
        response["result"].clone()
    }
    async fn event(&mut self, name: &str, event: Value) {
        self.send("event", json!({"name":name,"event":event,"ctx":self.ctx}))
            .await;
    }
    async fn command(&mut self, args: &str) {
        self.send(
            "command.run",
            json!({"name":"zentui","args":args,"ctx":self.ctx}),
        )
        .await;
    }
    fn last(&self, name: &str) -> &Value {
        &self
            .calls
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .unwrap_or_else(|| panic!("No {name} in {:?}", self.calls))
            .1
    }
    fn config(&self) -> Value {
        serde_json::from_slice(&fs::read(self.dir.join("zentui.json")).unwrap()).unwrap()
    }
}

fn stripped(rows: &Value) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|s| style::strip(s.as_str().unwrap()))
        .collect()
}

#[tokio::test]
async fn npm_footer_templates_at_five_widths() {
    for case in ORACLE["footer"].as_array().unwrap() {
        let mut f=Fixture::new(json!({"icons":{"mode":"ascii"},"components":{"footer":{"styles":{"starship":case["star"]}}}})).await;
        assert!(f.init.get("toolRenderers").is_none() || f.init["toolRenderers"] == json!([]));
        for (width, expected) in case["sizes"].as_object().unwrap() {
            f.ctx["terminalWidth"] = json!(width.parse::<usize>().unwrap());
            f.event("session_start", json!({})).await;
            let actual = &f.last("ui.setFooter")["lines"];
            assert_eq!(
                json!(stripped(actual)),
                *expected,
                "{} at {width}",
                case["star"]
            );
            if width == "125" && case["star"] == json!({}) {
                assert_eq!(actual, &ORACLE["ansi"]);
            }
        }
    }
}

#[tokio::test]
async fn npm_preset_writes_are_selection_only() {
    for (id, expected) in ORACLE["presets"].as_object().unwrap() {
        let mut f=Fixture::new(json!({"futureField":true,"components":{"editor":{"styles":{"polished":{"copyFriendly":true}}},"footer":{"enabled":false},"userMessages":{"style":"future","styles":{"framed":{"copyFriendly":true}}}}})).await;
        f.ctx["hasUI"] = json!(false);
        f.command(&format!("preset {id}")).await;
        assert_eq!(f.config(), *expected, "{id}");
        f.command("preset rail extra").await;
        assert_eq!(f.config(), *expected);
        assert!(f.calls.is_empty());
    }
}

#[tokio::test]
async fn profile_commands_update_live_surfaces_without_editing_drafts() {
    let mut f=Fixture::new(json!({"icons":{"mode":"ascii"},"footerFormat":"$cwd","compactFooterFormat":"$model","components":{"footer":{"styles":{"starship":{"format":"$model"}}}}})).await;
    f.event("session_start", json!({})).await;
    assert_eq!(f.last("ui.setChatStyle")["promptLayout"], "caret");
    assert_eq!(f.last("ui.setChatStyle")["userMessageStyle"], "framed");
    assert_eq!(
        stripped(&f.last("ui.setWidget")["lines"]),
        ["  gpt-5  OpenAI  high"]
    );
    assert_eq!(
        stripped(&f.last("ui.setFooter")["lines"])[0].trim(),
        "gpt-5"
    );
    f.command("format \"$cwd( on $branch)\"").await;
    assert_eq!(
        stripped(&f.last("ui.setFooter")["lines"])[0].trim(),
        "pi on * main"
    );
    f.command("format clear").await;
    let config = f.config();
    assert_eq!(
        config["components"]["footer"]["styles"]["starship"]["compactFormat"],
        "$model"
    );
    f.command("status line disable").await;
    assert_eq!(f.last("ui.setFooter")["lines"], Value::Null);
    f.command("preset rail").await;
    assert_eq!(f.last("ui.setChatStyle")["userMessageStyle"], "compact");
    assert_eq!(f.last("ui.setWidget")["lines"], Value::Null);
    f.command("user-messages toggle").await;
    assert!(f.last("ui.setChatStyle").get("userMessageStyle").is_none());
    f.command("preset minimalist").await;
    assert_eq!(f.last("ui.setFooter")["lines"], json!([]));
    assert!(!f.calls.iter().any(|(name, _)| matches!(
        name.as_str(),
        "ui.setEditorText" | "ui.setStatus" | "usage.get"
    )));
}

#[tokio::test]
async fn invalid_settings_are_not_overwritten() {
    let mut f = Fixture::new(json!({})).await;
    let path = f.dir.join("zentui.json");
    fs::write(&path, "{").unwrap();
    f.command("preset rail").await;
    assert_eq!(fs::read_to_string(path).unwrap(), "{");
    assert_eq!(f.last("ui.notify")["type"], "error");
}

#[tokio::test]
async fn npm_working_row_and_version_five_summary() {
    let mut f =
        Fixture::new(json!({"components":{"workingLine":{"messages":{"custom":false}}}})).await;
    f.event("session_start", json!({})).await;
    f.event("agent_start", json!({})).await;
    f.event("turn_start", json!({})).await;
    f.event(
        "tool_execution_start",
        json!({"toolCallId":"a","toolName":"read"}),
    )
    .await;
    assert_eq!(f.last("ui.setWorkingMessage")["message"], ORACLE["working"]);
    f.event("tool_execution_end", json!({"toolCallId":"a"}))
        .await;
    for _ in 0..2 {
        f.event("message_end",json!({"message":{"role":"assistant","responseId":"id","usage":{"input":20,"output":5,"cacheRead":60}}})).await;
    }
    f.event("agent_end", json!({})).await;
    assert!(f.last("ui.setWorkingIndicator").get("frames").is_none());
    f.event("agent_settled", json!({})).await;
    let append = f.last("session.appendEntry");
    assert_eq!(append["customType"], "zentui-turn-summary");
    assert_eq!(append["data"]["version"], 5);
    assert_eq!(append["data"]["cacheHitRate"], 75.0);
    assert_eq!(append["data"]["output"], 5);
    let mut data = ORACLE["summary"]["metrics"].clone();
    data["version"] = json!(5);
    data["format"] = ORACLE["summary"]["format"].clone();
    data["stylePrefix"] = json!("\u{1b}[1;36m");
    let reply = f
        .send(
            "render.entry",
            json!({"customType":"zentui-turn-summary","entry":{"data":data},"width":120}),
        )
        .await;
    assert_eq!(stripped(&reply["lines"])[0], ORACLE["summary"]["rendered"]);
}

#[tokio::test]
async fn npm_builtin_tool_renderers() {
    for (preset, examples) in ORACLE["tools"].as_object().unwrap() {
        let mut f =
            Fixture::new(json!({"components":{"toolDisplay":{"enabled":true,"style":preset}}}))
                .await;
        assert_eq!(f.init["toolRenderers"].as_array().unwrap().len(), 7);
        assert!(f.init.get("tools").is_none());
        for (name, case) in examples.as_object().unwrap() {
            for slot in ["call", "body", "expanded"] {
                let expanded = slot == "expanded";
                let method = if slot == "call" {
                    "render.toolCall"
                } else {
                    "render.toolResult"
                };
                let details = if name == "edit" {
                    json!({"diff":"-1 one\n+1 two"})
                } else {
                    json!({})
                };
                let req = json!({"toolName":name,"args":case["args"],"context":{"args":case["args"],"expanded":expanded,"argsComplete":true,"executionStarted":true},"options":{"expanded":expanded},"result":{"content":[{"type":"text","text":"one\ntwo\n"}],"details":details},"width":90});
                let reply = f.send(method, req).await;
                assert_eq!(
                    json!(stripped(&reply["lines"])),
                    case[slot],
                    "{preset}: {name}: {slot}"
                );
            }
        }
    }
}
