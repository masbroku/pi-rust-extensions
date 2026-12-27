use pi_ext_sdk::schema::{check, sample, validate};

use super::*;
use crate::config::{Config, from_map};

fn parse(value: &Value) -> Config {
    from_map(value.as_object().unwrap())
}

#[test]
fn the_extension_describes_valid_settings_and_usage() {
    let ext = crate::extension().description(include_str!("../describe.json"));
    pi_ext_sdk::describe::check(&ext).unwrap();
    let doc = ext.describe();
    assert_eq!(
        doc["settings"][0]["location"],
        json!({ "kind": "file", "path": "ext/turn-stats.json" })
    );
    let names: Vec<&str> = doc["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["turn-stats", "turn-export"]);
}

#[test]
fn the_defaults_of_the_schema_are_the_defaults_of_the_parser() {
    let schema = schema().into_value();
    check(&schema).unwrap();
    let value = sample(&schema).unwrap();
    assert!(validate(&schema, &value).is_empty());
    assert_eq!(parse(&value), Config::default());
}

#[test]
fn values_the_parser_ignores_are_invalid() {
    let schema = schema().into_value();
    for bad in [
        json!({ "show": "always" }),
        json!({ "every": 0 }),
        json!({ "style": 3 }),
        json!({ "icons": "nerdfont" }),
        json!({ "fields": [] }),
        json!({ "fields": ["speed"] }),
        json!({ "placement": "top" }),
        json!({ "done": "yes" }),
        json!({ "clock": "am" }),
        json!({ "remote": { "show": "always" } }),
        json!({ "measure": true }),
    ] {
        assert!(!validate(&schema, &bad).is_empty(), "schema accepts {bad}");
        assert_eq!(parse(&bad), Config::default(), "parser reads {bad}");
    }
    let good = json!({ "show": "turns", "every": 3, "fields": ["rate"], "remote": { "style": "ascii" }, "x": 1 });
    assert!(validate(&schema, &good).is_empty());
    assert_ne!(parse(&good), Config::default());
}

#[test]
fn describe_json_is_current() {
    pi_ext_sdk::describe::assert_current(
        &super::description(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/describe.json"),
        include_str!("../describe.json"),
    );
}
