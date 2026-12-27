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
                .describe("When a banner shows.")
                .default(if remote { "idle" } else { "turns" }),
        )
        .prop(
            "every",
            Schema::integer()
                .min(1)
                .max(1_000)
                .title("Every N turns")
                .describe("With show set to turns: one banner for this many turns.")
                .default(defaults.every),
        )
        .prop(
            "style",
            choice(&STYLES)
                .title("Style")
                .describe("How a banner looks.")
                .default("line"),
        )
        .prop(
            "icons",
            choice(&ICONS)
                .title("Icons")
                .describe("Icons in place of the labels. The ascii style shows none.")
                .default("none"),
        )
        .prop(
            "fields",
            Schema::array(choice(&FIELDS))
                .min_items(1)
                .unique()
                .title("Numbers")
                .describe("The numbers of a banner, in this order. Unknown values are left out.")
                .default(json!(fields)),
        )
        .prop(
            "placement",
            choice(&PLACEMENTS)
                .title("Place")
                .describe("Where a banner shows.")
                .default("chat"),
        )
        .prop(
            "done",
            flag(
                "Done notice",
                "Add done and the time when the agent has finished.",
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
                .describe("How times look.")
                .default("24h"),
        )
        .prop(
            "restore",
            flag(
                "Show again after a resume",
                "Show the last stats after a resume and after /tree.",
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
                .title("Popup time")
                .describe("Seconds a popup stays above the editor.")
                .default(DEFAULT_POPUP_SECONDS),
        )
        .prop(
            "stallMs",
            Schema::integer()
                .min(MIN_STALL_MS)
                .title("Stall time")
                .describe("A pause of at least this many milliseconds is a stall.")
                .default(DEFAULT_STALL_MS),
        )
        .prop(
            "measure",
            choice(&MEASURE)
                .title("Measure")
                .describe("Which responses are timed chunk by chunk.")
                .default("models"),
        )
        .prop(
            REMOTE,
            view(Schema::object(), true)
                .title("RPC and ACP clients")
                .describe("Keys that differ in clients such as Paseo and Zed. Without a key, the value above applies, except for show, icons, and restore."),
        )
}

/// The `--describe` additions: command usages and settings documents.
pub fn description() -> Description {
    let settings = Settings::file("settings", FILE, schema())
        .title("turn-stats.json")
        .describe("Project keys win. A change applies from the next prompt on.")
        .project();
    let show = Usage::new().sub(SETTINGS, SETTINGS_HELP, Usage::new().panel().changes());
    let export = Usage::new()
        .arg(
            Arg::string("type")
                .describe("Only entries of this type, such as tps")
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
