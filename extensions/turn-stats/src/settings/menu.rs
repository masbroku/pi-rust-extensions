//! The settings menus of RPC and ACP clients, which draw only `ui.select`. They change the
//! `remote` keys.

use pi_ext_sdk::prelude::*;

use super::{Changes, EVERY, apply, every_label, sample, toggle};
use crate::app::App;
use crate::config::{
    CLOCKS, Choices, Config, FIELDS, Field, ICONS, MEASURE, PLACEMENTS, Placement, STYLES, Show,
    Style, View, name_of,
};
use crate::format::{Extras, banner};

const TITLE: &str = "Turn stats";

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

fn show_label(view: &View) -> String {
    match view.show {
        Show::Turns => every_label(view.every),
        Show::Idle => "once per run".into(),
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
        line("Fields", &fields.join(", "), Item::Fields),
        line(
            "Placement",
            name_of(&PLACEMENTS, view.placement),
            Item::Placement,
        ),
        line("Done notice", on_off(view.done), Item::Done),
        line("Date and time", on_off(view.timestamps), Item::Timestamps),
        line("Clock", name_of(&CLOCKS, view.clock), Item::Clock),
        line("Restore last stats", on_off(view.restore), Item::Restore),
        line("Measure", name_of(&MEASURE, config.measure), Item::Measure),
    ]
}

pub async fn run(app: &App, host: &Host) -> Result<()> {
    loop {
        let config = app.reload(host);
        let view = &config.remote;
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
            Item::Style => pick_style(host, view).await?,
            Item::Icons => pick_icons(host, view).await?,
            Item::Fields => pick_field(host, view).await?,
            Item::Placement => {
                let offered = |place| place != Placement::Popup;
                pick(host, "Banner placement", &PLACEMENTS, offered)
                    .await?
                    .map(|name| vec![("placement", name)])
            }
            Item::Clock => pick(host, "Clock", &CLOCKS, |_| true)
                .await?
                .map(|name| vec![("clock", name)]),
            Item::Done => Some(vec![("done", json!(!view.done))]),
            Item::Timestamps => Some(vec![("timestamps", json!(!view.timestamps))]),
            Item::Restore => Some(vec![("restore", json!(!view.restore))]),
            Item::Measure => pick(host, "Stream timing", &MEASURE, |_| true)
                .await?
                .map(|name| vec![("measure", name)]),
        };
        let Some(changes) = changes else { continue };
        if let Err(err) = apply(app, host, true, changes)? {
            return host.notify_error(err).await;
        }
    }
}

async fn pick_show(host: &Host) -> Result<Option<Changes>> {
    let idle = "Once per run";
    let mut options: Vec<String> = EVERY.iter().map(|n| every_label(*n)).collect();
    options.extend([idle.to_owned(), "Off".to_owned()]);
    let Some(answer) = host.select("Banner frequency", &options).await? else {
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

async fn pick_icons(host: &Host, view: &View) -> Result<Option<Changes>> {
    let options = ICONS.map(|(icons, name, _)| {
        let view = View {
            icons,
            ..view.clone()
        };
        format!("{name}: {}", preview(view))
    });
    let title = match view.style {
        Style::Ascii => "Icons (disabled in ASCII)",
        _ => "Icons (nerd sets require a Nerd Font)",
    };
    let answer = host.select(title, &options).await?;
    Ok(answer.and_then(|answer| Some(vec![("icons", json!(answer.split_once(':')?.0))])))
}

async fn pick_style(host: &Host, view: &View) -> Result<Option<Changes>> {
    let options: Vec<String> = STYLES
        .iter()
        .filter(|(style, _, _)| *style != Style::Color)
        .map(|(style, name, _)| {
            let view = View {
                style: *style,
                ..view.clone()
            };
            format!("{name}: {}", preview(view))
        })
        .collect();
    let answer = host.select("Style", &options).await?;
    Ok(answer.and_then(|answer| Some(vec![("style", json!(answer.split_once(':')?.0))])))
}

async fn pick_field(host: &Host, view: &View) -> Result<Option<Changes>> {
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
    let Some(answer) = host.select("Show or hide fields", &options).await? else {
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
