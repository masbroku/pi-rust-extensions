//! `--describe`: `ext/turn-stats.json`, `/turn-stats`, and `/turn-export` usage.

use pi_ext_sdk::prelude::*;

use crate::config::{
    CLOCKS, Choices, DEFAULT_FIELDS, DEFAULT_POPUP_SECONDS, DEFAULT_STALL_MS, FIELDS, ICONS,
    MEASURE, MIN_STALL_MS, PLACEMENTS, REMOTE, SHOW, STYLES, View, name_of,
};
use crate::{COMMAND, SETTINGS, SETTINGS_HELP, export};

pub const FILE: &str = "ext/turn-stats.json";

fn choice<T: Copy, const N: usize>(choices: &Choices<T, N>) -> Schema {
    Schema::choice_described(&choices.map(|(_, name, help)| (name, help)))
}

fn flag(title: &str, help: &str, default: bool) -> Schema {
    Schema::boolean()
        .title(title)
        .describe(help)
        .default(default)
}

/// The keys of a [`View`]; `remote` sets the defaults of the `remote` object.
fn view(schema: Schema, remote: bool) -> Schema {
    let defaults = View::default();
    let fields = DEFAULT_FIELDS.map(|field| name_of(&FIELDS, field));
    schema
        .prop(
            "show",
            choice(&SHOW)
                .title("Show")
                .describe("When to display stats.")
                .default(if remote { "idle" } else { "turns" }),
        )
        .prop(
            "every",
            Schema::integer()
                .min(1)
                .max(1_000)
                .title("Every N turns")
                .describe("Combine this many turns into one banner.")
                .default(defaults.every),
        )
        .prop(
            "style",
            choice(&STYLES)
                .title("Style")
                .describe("Banner format.")
                .default("line"),
        )
        .prop(
            "icons",
            choice(&ICONS)
                .title("Icons")
                .describe("Replace labels with icons. ASCII ignores this setting.")
                .default("none"),
        )
        .prop(
            "fields",
            Schema::array(choice(&FIELDS))
                .min_items(1)
                .unique()
                .title("Fields")
                .describe("Fields in display order. The banner skips missing values.")
                .default(json!(fields)),
        )
        .prop(
            "placement",
            choice(&PLACEMENTS)
                .title("Placement")
                .describe("Where to display stats.")
                .default("chat"),
        )
        .prop(
            "done",
            flag(
                "Done notice",
                "Append 'done' and the local time to completed runs.",
                defaults.done,
            ),
        )
        .prop(
            "timestamps",
            flag(
                "Date and time",
                "Start each banner with the date and time.",
                defaults.timestamps,
            ),
        )
        .prop(
            "clock",
            choice(&CLOCKS)
                .title("Clock")
                .describe("12-hour or 24-hour time.")
                .default("24h"),
        )
        .prop(
            "restore",
            flag(
                "Restore last stats",
                "Show the last turn's stats on resume or after /tree.",
                !remote,
            ),
        )
}

pub fn schema() -> Schema {
    view(Schema::object(), false)
        .prop(
            "popupSeconds",
            Schema::integer()
                .min(1)
                .max(3_600)
                .title("Popup duration")
                .describe("How long the popup stays visible, in seconds.")
                .default(DEFAULT_POPUP_SECONDS),
        )
        .prop(
            "stallMs",
            Schema::integer()
                .min(MIN_STALL_MS)
                .title("Stall threshold")
                .describe("Minimum pause in milliseconds to count as a stall.")
                .default(DEFAULT_STALL_MS),
        )
        .prop(
            "measure",
            choice(&MEASURE)
                .title("Measure")
                .describe("Track speed, time to first token, and stalls.")
                .default("models"),
        )
        .prop(
            REMOTE,
            view(Schema::object(), true)
                .title("RPC and ACP clients")
                .describe("Overrides for RPC and ACP clients. Defaults to one banner per run, no icons, and no restore."),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    let settings = Settings::file("settings", FILE, schema())
        .title("turn-stats.json")
        .describe("Project settings override global settings. Changes apply on the next prompt.")
        .project();
    let show = Usage::new().sub(SETTINGS, SETTINGS_HELP, Usage::new().panel().changes());
    let export = Usage::new()
        .arg(
            Arg::string("type")
                .describe("Filter by entry type, such as tps")
                .optional(),
        )
        .opt(Opt::flag(export::FULL, export::FULL_HELP));
    Description::new()
        .usage(COMMAND, show)
        .usage(export::COMMAND, export)
        .settings(settings)
}

#[cfg(test)]
#[path = "describe_tests.rs"]
mod tests;
