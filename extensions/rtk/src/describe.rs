use pi_ext_sdk::prelude::*;
use pi_ext_sdk::schema::{sample, validate};

use crate::commands::COMMANDS;
use crate::config::{Config, FILE};

fn flag(title: &str, default: bool) -> Schema {
    Schema::boolean().title(title).default(default)
}

fn schema() -> Schema {
    let output = Schema::object()
        .prop("enabled", flag("Compact results", true))
        .prop("stripAnsi", flag("Strip ANSI", true))
        .prop("aggregateTestOutput", flag("Summarize tests", true))
        .prop("filterBuildOutput", flag("Filter builds", true))
        .prop("compactGitOutput", flag("Compact git status", true))
        .prop("aggregateLinterOutput", flag("Group lint output", true))
        .prop("groupSearchOutput", flag("Group search results", true))
        .prop("trackSavings", flag("Track savings", true))
        .prop(
            "truncate",
            Schema::object()
                .prop("enabled", flag("Limit characters", true))
                .prop(
                    "maxChars",
                    Schema::integer()
                        .min(1000)
                        .max(200_000)
                        .default(Config::default().output_compaction.truncate.max_chars),
                ),
        )
        .prop(
            "readCompaction",
            Schema::object().prop("enabled", flag("Compact reads", false)),
        )
        .prop("preserveExactSkillReads", flag("Keep skills exact", true))
        .prop("sourceCodeFilteringEnabled", flag("Filter source", false))
        .prop(
            "sourceCodeFiltering",
            Schema::choice(&["none", "minimal", "aggressive"]).default("none"),
        )
        .prop(
            "smartTruncate",
            Schema::object()
                .prop("enabled", flag("Limit read lines", false))
                .prop("maxLines", Schema::integer().min(40).max(4000).default(220)),
        );
    Schema::object()
        .prop("enabled", flag("Enabled", true))
        .prop(
            "mode",
            Schema::choice(&["rewrite", "suggest"]).default("rewrite"),
        )
        .prop("guardWhenRtkMissing", flag("Missing RTK guard", true))
        .prop("showRewriteNotifications", flag("Rewrite notices", true))
        .prop("outputCompaction", output)
}

fn description() -> Description {
    let mut usage = Usage::new().panel();
    for &(name, help) in COMMANDS {
        let sub = match name {
            "preview" => Usage::new().arg(Arg::text("command")),
            "reset" => Usage::new().changes(),
            _ => Usage::new(),
        };
        usage = usage.sub(name, help, sub);
    }
    Description::new().usage("rtk", usage).settings(
        Settings::file("settings", FILE, schema())
            .title("RTK")
            .reload("/rtk reload"),
    )
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}

#[test]
fn describes_the_actual_settings() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let schema = schema().into_value();
    let value = sample(&schema).unwrap();
    assert_eq!(value, json!(Config::default()));
    assert!(validate(&schema, &value).is_empty());
    assert!(
        !validate(
            &schema,
            &json!({"outputCompaction":{"truncate":{"maxChars":50}}})
        )
        .is_empty()
    );
}
