//! `/turn-stats settings` writes `<agentDir>/ext/turn-stats.json`: a panel in the TUI, menus in
//! Paseo and other clients.

mod menu;
mod panel;
mod render;
mod rows;

use pi_ext_sdk::prelude::*;

use crate::app::{App, in_tui};
use crate::config::{self, Config, FIELDS, Field};
use crate::meter::Speed;
use crate::stats::{Cost, Source, Stats, Tokens};

/// The turns per banner that the settings offer.
const EVERY: [u32; 6] = [1, 2, 3, 5, 10, 25];

/// Keys of the config file with their new values.
type Changes = Vec<(&'static str, Value)>;

pub async fn run(app: &App, host: &Host) -> Result<()> {
    if !host.has_ui() {
        let path = config::global_path(&host.agent_dir());
        return host
            .notify_info(format!("The settings are in {}.", path.display()))
            .await;
    }
    if host.snapshot().is_some_and(|s| in_tui(&s)) {
        panel::run(app, host).await
    } else {
        menu::run(app, host).await
    }
}

/// Saves `changes` and returns the config that applies now. `Ok(Err(_))` is a file that could not
/// be written.
fn apply(
    app: &App,
    host: &Host,
    remote: bool,
    changes: Changes,
) -> Result<std::result::Result<Config, String>> {
    let moved = changes.iter().any(|(key, _)| *key == "placement");
    for (key, value) in changes {
        // `measure` applies to every client.
        let remote = remote && key != "measure";
        if let Err(err) = config::save(&host.agent_dir(), remote, key, value) {
            return Ok(Err(format!("Could not save the settings: {err}")));
        }
    }
    if moved {
        app.clear(host)?;
    }
    Ok(Ok(app.reload(host)))
}

fn every_label(every: u32) -> String {
    match every {
        1 => "after every turn".into(),
        n => format!("after every {n} turns"),
    }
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
