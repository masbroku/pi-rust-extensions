use crate::command::{ACTIONS, PRESETS};
use pi_ext_sdk::prelude::*;

pub fn description() -> Description {
    let mut usage = Usage::new().panel();
    for (name, title) in [
        ("appearance", "Appearance"),
        ("editor", "Editor"),
        ("user-messages", "User messages"),
        ("thinking", "Thinking"),
        ("working-line", "Working line"),
        ("tool-display", "Tool display"),
        ("footer", "Footer"),
        ("segments", "Footer segments"),
        ("git", "Git"),
        ("extensions", "Extension statuses"),
    ] {
        let mut section = Usage::new().panel();
        if matches!(name, "editor" | "user-messages" | "footer") {
            section = section
                .arg(Arg::choice("action", ACTIONS).optional())
                .changes();
        }
        usage = usage.sub(name, title, section);
    }
    let usage = usage
        .sub(
            "viewport-indicators",
            "Editor viewport indicators",
            Usage::new().arg(Arg::choice("action", ACTIONS)).changes(),
        )
        .sub(
            "preset",
            "Apply a preset",
            Usage::new().arg(Arg::choice("name", PRESETS)).changes(),
        )
        .sub(
            "format",
            "Set the wide footer template or clear it",
            Usage::new().arg(Arg::text("template")).changes(),
        )
        .sub(
            "migrate",
            "Save all component settings",
            Usage::new().changes(),
        );
    // The native settings schema allows only ext/*.json. Zentui uses <agentDir>/zentui.json.
    Description::new().usage("zentui", usage)
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
