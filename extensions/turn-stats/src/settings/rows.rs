//! The rows of the settings tab: what each one shows, offers, and writes.

use pi_ext_sdk::serde_json::json;

use super::{Changes, EVERY, every_label};
use crate::config::{
    CLOCKS, Choices, Config, ICONS, Icons, MEASURE, Measure, PLACEMENTS, Placement, STYLES, Show,
    Style,
};

const PER_RUN: &str = "once per run";
const OFF: &str = "off";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Show,
    Placement,
    Style,
    Icons,
    Timestamps,
    Clock,
    Done,
    Restore,
    Measure,
}

pub const ROWS: [Row; 9] = [
    Row::Show,
    Row::Placement,
    Row::Style,
    Row::Icons,
    Row::Timestamps,
    Row::Clock,
    Row::Done,
    Row::Restore,
    Row::Measure,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    Toggle(bool),
    Choice { names: Vec<String>, at: usize },
}

fn choice<T: Copy + PartialEq, const N: usize>(choices: &Choices<T, N>, value: T) -> Control {
    let current = choices.iter().position(|(choice, _, _)| *choice == value);
    Control::Choice {
        names: choices.iter().map(|(_, name, _)| (*name).into()).collect(),
        at: current.unwrap_or(0),
    }
}

/// The offered turn counts, with `every` when the file has another one.
fn counts(every: u32) -> Vec<u32> {
    let mut counts = EVERY.to_vec();
    if let Err(at) = counts.binary_search(&every) {
        counts.insert(at, every);
    }
    counts
}

impl Row {
    pub fn label(self) -> &'static str {
        match self {
            Row::Show => "Show",
            Row::Placement => "Placement",
            Row::Style => "Style",
            Row::Icons => "Icons",
            Row::Timestamps => "Date and time",
            Row::Clock => "Clock",
            Row::Done => "Done notice",
            Row::Restore => "Restore",
            Row::Measure => "Stream timing",
        }
    }

    /// The config keys that the row writes.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Row::Show => &["show", "every"],
            Row::Placement => &["placement"],
            Row::Style => &["style"],
            Row::Icons => &["icons"],
            Row::Timestamps => &["timestamps"],
            Row::Clock => &["clock"],
            Row::Done => &["done"],
            Row::Restore => &["restore"],
            Row::Measure => &["measure"],
        }
    }

    pub fn control(self, config: &Config) -> Control {
        let view = &config.tui;
        match self {
            Row::Show => {
                let counts = counts(view.every);
                let at = match view.show {
                    Show::Turns => counts.iter().position(|n| *n == view.every).unwrap_or(0),
                    Show::Idle => counts.len(),
                    Show::Off => counts.len() + 1,
                };
                let mut names: Vec<String> = counts.into_iter().map(every_label).collect();
                names.extend([PER_RUN.into(), OFF.into()]);
                Control::Choice { names, at }
            }
            Row::Placement => choice(&PLACEMENTS, view.placement),
            Row::Style => choice(&STYLES, view.style),
            Row::Icons => choice(&ICONS, view.icons),
            Row::Timestamps => Control::Toggle(view.timestamps),
            Row::Clock => choice(&CLOCKS, view.clock),
            Row::Done => Control::Toggle(view.done),
            Row::Restore => Control::Toggle(view.restore),
            Row::Measure => choice(&MEASURE, config.measure),
        }
    }

    /// What to write for the next value, or for the previous one.
    pub fn step(self, config: &Config, forward: bool) -> Changes {
        let (names, at) = match self.control(config) {
            Control::Toggle(on) => return vec![(self.keys()[0], json!(!on))],
            Control::Choice { names, at } => (names, at),
        };
        let step = if forward { 1 } else { names.len() - 1 };
        let next = (at + step) % names.len();
        if self != Row::Show {
            return vec![(self.keys()[0], json!(names[next]))];
        }
        match counts(config.tui.every).get(next) {
            Some(every) => vec![("show", json!("turns")), ("every", json!(every))],
            None if names[next] == PER_RUN => vec![("show", json!("idle"))],
            None => vec![("show", json!("off"))],
        }
    }

    /// What the label and the preview do not say about the current value.
    pub fn help(self, config: &Config) -> String {
        let view = &config.tui;
        match self {
            Row::Show if view.show == Show::Turns && view.every > 1 => {
                format!("Each banner adds up {} turns", view.every)
            }
            Row::Show if view.show == Show::Idle => "One banner with the totals of the run".into(),
            Row::Placement => match view.placement {
                Placement::Chat => "In the conversation".into(),
                Placement::Popup => {
                    format!("Above the editor for {} seconds", config.popup.as_secs())
                }
                Placement::Status => "In the status line until the next banner".into(),
            },
            Row::Icons if view.style == Style::Ascii => "The ascii style has no icons".into(),
            Row::Icons
                if matches!(
                    view.icons,
                    Icons::Nerd | Icons::NerdOutline | Icons::NerdCode
                ) =>
            {
                "Needs a Nerd Font".into()
            }
            Row::Clock if !view.timestamps && !view.done => {
                "Shows with date and time or the done notice".into()
            }
            Row::Done => "Adds done and the time when a run completes".into(),
            Row::Restore => "Shows the last stats after a resume or /tree".into(),
            Row::Measure => match config.measure {
                Measure::Models => "Models only".into(),
                Measure::All => "Models and ACP agents".into(),
                Measure::Off => "No speed, first token, or stalls".into(),
            },
            _ => String::new(),
        }
    }
}
