//! `/turn-stats settings`: menus that write `<agentDir>/ext/turn-stats.json`. They use only
//! `ui.select`, which the TUI, Paseo, and ACP clients all show. Outside the TUI they change the
//! `remote` keys.

use pi_ext_sdk::prelude::*;

use crate::app::{App, in_tui};
use crate::config::{
    self, CLOCKS, Choices, Config, FIELDS, Field, ICONS, MEASURE, PLACEMENTS, Placement, STYLES,
    Show, Style, View, name_of,
};
use crate::format::{Extras, banner};
use crate::meter::Speed;
use crate::stats::{Cost, Source, Stats, Tokens};

const TITLE: &str = "Turn stats";
const EVERY: [u32; 6] = [1, 2, 3, 5, 10, 25];

#[derive(Clone, Copy)]
enum Item {
    Show,
    Style,
    Icons,
    Fields,
    Placement,
    Done,
    Timestamps,
    Clock,
    Restore,
    Measure,
}

fn on_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

fn every_label(every: u32) -> String {
    match every {
        1 => "after every turn".into(),
        n => format!("after every {n} turns"),
    }
}

fn show_label(view: &View) -> String {
    match view.show {
        Show::Turns => every_label(view.every),
        Show::Idle => "once, when the agent is done".into(),
        Show::Off => "off".into(),
    }
}

fn items(config: &Config, view: &View) -> Vec<(String, Item)> {
    let fields: Vec<&str> = view.fields.iter().map(|f| name_of(&FIELDS, *f)).collect();
    let line = |label: &str, value: &str, item| (format!("{label}: {value}"), item);
    vec![
        line("Show", &show_label(view), Item::Show),
        line("Style", name_of(&STYLES, view.style), Item::Style),
        line("Icons", name_of(&ICONS, view.icons), Item::Icons),
        line("Numbers", &fields.join(", "), Item::Fields),
        line(
            "Place",
            name_of(&PLACEMENTS, view.placement),
            Item::Placement,
        ),
        line("Done notice", on_off(view.done), Item::Done),
        line(
            "Date and time on each banner",
            on_off(view.timestamps),
            Item::Timestamps,
        ),
        line("Clock", name_of(&CLOCKS, view.clock), Item::Clock),
        line(
            "Show again after a resume",
            on_off(view.restore),
            Item::Restore,
        ),
        line("Measure", name_of(&MEASURE, config.measure), Item::Measure),
    ]
}

/// The turn of the style previews.
fn sample() -> Stats {
    let tokens = Tokens {
        input: 567,
        output: 1_234,
        ..Tokens::default()
    };
    Stats {
        tokens,
        speed: Some(Speed {
            tokens: 42.5,
            ms: 1_000.0,
        }),
        ttft_ms: Some(1_200.0),
        total_ms: 29_700.0,
        turns: 1,
        cost: Some(Cost::total_only(0.0065, Source::List, tokens.total())),
        ..Stats::default()
    }
}

pub async fn run(app: &App, host: &Host) -> Result<()> {
    if !host.has_ui() {
        let path = config::global_path(&host.agent_dir());
        return host
            .notify_info(format!("The settings are in {}.", path.display()))
            .await;
    }
    let tui = host.snapshot().is_some_and(|s| in_tui(&s));
    loop {
        let config = app.reload(host);
        let view = config.view(tui);
        let items = items(&config, view);
        let mut options: Vec<&str> = items.iter().map(|(label, _)| label.as_str()).collect();
        options.push("Close");
        let answer = host.select(TITLE, &options).await?;
        let item = items
            .iter()
            .find(|(label, _)| Some(label) == answer.as_ref());
        let Some((_, item)) = item else {
            return Ok(());
        };
        let changes = match item {
            Item::Show => pick_show(host).await?,
            Item::Style => pick_style(host, view, tui).await?,
            Item::Icons => pick_icons(host, view).await?,
            Item::Fields => pick_field(host, view).await?,
            Item::Placement => {
                let picked = pick(host, "Where do banners show?", &PLACEMENTS, |place| {
                    tui || place != Placement::Popup
                });
                let picked = picked.await?;
                if picked.is_some() {
                    app.clear(host)?;
                }
                picked.map(|name| vec![("placement", name)])
            }
            Item::Clock => pick(host, "Clock", &CLOCKS, |_| true)
                .await?
                .map(|name| vec![("clock", name)]),
            Item::Done => Some(vec![("done", json!(!view.done))]),
            Item::Timestamps => Some(vec![("timestamps", json!(!view.timestamps))]),
            Item::Restore => Some(vec![("restore", json!(!view.restore))]),
            Item::Measure => pick(host, "What is timed?", &MEASURE, |_| true)
                .await?
                .map(|name| vec![("measure", name)]),
        };
        for (key, value) in changes.into_iter().flatten() {
            let remote = !tui && key != "measure";
            if let Err(err) = config::save(&host.agent_dir(), remote, key, value) {
                host.notify_error(format!("Could not save the settings: {err}"))
                    .await?;
                return Ok(());
            }
        }
    }
}

type Changes = Option<Vec<(&'static str, Value)>>;

async fn pick_show(host: &Host) -> Result<Changes> {
    let idle = "Once, when the agent is done";
    let mut options: Vec<String> = EVERY.iter().map(|n| every_label(*n)).collect();
    options.extend([idle.to_owned(), "Off".to_owned()]);
    let Some(answer) = host.select("When do banners show?", &options).await? else {
        return Ok(None);
    };
    Ok(Some(
        match EVERY.iter().find(|n| every_label(**n) == answer) {
            Some(every) => vec![("show", json!("turns")), ("every", json!(every))],
            None if answer == idle => vec![("show", json!("idle"))],
            None => vec![("show", json!("off"))],
        },
    ))
}

/// The name of the picked value, which starts its option.
async fn pick<T: Copy, const N: usize>(
    host: &Host,
    title: &str,
    choices: &Choices<T, N>,
    offered: impl Fn(T) -> bool,
) -> Result<Option<Value>> {
    let choices = choices.iter().filter(|(value, _, _)| offered(*value));
    let options: Vec<String> = choices
        .map(|(_, name, help)| format!("{name}: {help}"))
        .collect();
    let answer = host.select(title, &options).await?;
    Ok(answer.and_then(|answer| Some(json!(answer.split_once(':')?.0))))
}

fn preview(view: View) -> String {
    let view = View {
        timestamps: false,
        ..view
    };
    banner(&sample(), &view, Extras::default(), None)
}

async fn pick_icons(host: &Host, view: &View) -> Result<Changes> {
    let options = ICONS.map(|(icons, name, _)| {
        let view = View {
            icons,
            ..view.clone()
        };
        format!("{name}: {}", preview(view))
    });
    let title = match view.style {
        Style::Ascii => "Icons (the ascii style shows none)",
        _ => "Icons (the nerd sets need a Nerd Font)",
    };
    let answer = host.select(title, &options).await?;
    Ok(answer.and_then(|answer| Some(vec![("icons", json!(answer.split_once(':')?.0))])))
}

async fn pick_style(host: &Host, view: &View, tui: bool) -> Result<Changes> {
    let styles = STYLES
        .iter()
        .filter(|(style, _, _)| tui || *style != Style::Color);
    let options: Vec<String> = styles
        .map(|(style, name, _)| match style {
            Style::Color => format!("{name}: line in the colors of the theme"),
            style => {
                let view = View {
                    style: *style,
                    ..view.clone()
                };
                format!("{name}: {}", preview(view))
            }
        })
        .collect();
    let answer = host.select("Style", &options).await?;
    Ok(answer.and_then(|answer| Some(vec![("style", json!(answer.split_once(':')?.0))])))
}

async fn pick_field(host: &Host, view: &View) -> Result<Changes> {
    let label = |field: Field, help: &str| {
        let mark = if view.fields.contains(&field) {
            "✓"
        } else {
            " "
        };
        format!("{mark} {help}")
    };
    let options: Vec<String> = FIELDS
        .iter()
        .map(|(field, _, help)| label(*field, help))
        .collect();
    let Some(answer) = host.select("Show or hide a number", &options).await? else {
        return Ok(None);
    };
    let picked = FIELDS
        .iter()
        .find(|(field, _, help)| label(*field, help) == answer);
    let fields = picked.map(|(field, _, _)| toggle(&view.fields, *field));
    Ok(fields.map(|fields| {
        let names: Vec<&str> = fields.iter().map(|f| name_of(&FIELDS, *f)).collect();
        vec![("fields", json!(names))]
    }))
}

/// Removes `field`, or adds it before the first field that comes later in the default order. The
/// last field stays.
fn toggle(fields: &[Field], field: Field) -> Vec<Field> {
    let mut fields = fields.to_vec();
    match fields.iter().position(|f| *f == field) {
        Some(_) if fields.len() == 1 => {}
        Some(at) => {
            fields.remove(at);
        }
        None => {
            let rank = |field: Field| FIELDS.iter().position(|(f, _, _)| *f == field);
            let at = fields.iter().position(|f| rank(*f) > rank(field));
            fields.insert(at.unwrap_or(fields.len()), field);
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggled_fields_keep_the_users_order() {
        let fields = [Field::Rate, Field::Tps, Field::Out];
        assert_eq!(toggle(&fields, Field::Tps), [Field::Rate, Field::Out]);
        assert_eq!(
            toggle(&[Field::Tps, Field::Out], Field::Ttft),
            [Field::Tps, Field::Ttft, Field::Out]
        );
        assert_eq!(
            toggle(&[Field::Tps], Field::Model),
            [Field::Tps, Field::Model]
        );
        assert_eq!(toggle(&[Field::Tps], Field::Tps), [Field::Tps]);
    }
}
