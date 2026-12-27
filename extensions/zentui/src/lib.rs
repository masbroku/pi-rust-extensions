//! Native Pi presentation components from pi-zentui 0.36.0.

mod background;
mod command;
mod config;
#[cfg(test)]
mod describe;
mod diff;
mod editor;
mod footer;
mod layout;
mod menu;
mod menu_rows;
mod metadata;
mod paint;
mod project;
mod project_values;
mod runtime;
mod summary;
mod template;
mod tools;
mod view;
mod working;

use config::Config;
use pi_ext_sdk::EntryRender;
use pi_ext_sdk::prelude::*;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify};
use view::View;

const EVENTS: &[&str] = &[
    "session_tree",
    "session_compact",
    "session_shutdown",
    "session_info_changed",
    "model_select",
    "thinking_level_select",
    "agent_start",
    "turn_start",
    "message_update",
    "message_end",
    "tool_execution_start",
    "tool_execution_end",
    "agent_end",
    "agent_settled",
];

fn interactive(snapshot: &Snapshot) -> bool {
    snapshot.has_ui && snapshot.mode.as_deref().is_none_or(|mode| mode == "tui")
}

fn streams(config: &Config) -> bool {
    let working = config.working();
    let editor = &config.components["editor"];
    let star = config.star();
    let rate = |value: &Value| config::text(value).contains("token_rate");
    (working["enabled"] == true
        && (["tokens", "tokenRate", "thought"]
            .iter()
            .any(|key| working["segments"][*key] == true)
            || (working["turnSummary"] == true
                && config::text(&working["turnSummaryFormat"]).contains("thought_duration"))))
        || (config.footer_style() == "starship"
            && (rate(&star["format"])
                || (star["responsive"] == true && rate(&star["compactFormat"]))))
        || (editor["enabled"] == true
            && rate(&editor["styles"][config::text(&editor["style"])]["metadataFormat"]))
}

struct App {
    view: Mutex<View>,
    refresh: Notify,
}

impl App {
    async fn config(&self) -> Config {
        self.view.lock().await.config.clone()
    }
    async fn status_keys(&self) -> Vec<String> {
        footer::statuses(&self.view.lock().await.data)
            .into_keys()
            .collect()
    }

    async fn change(&self, host: &Host, change: command::Change) -> Result<()> {
        let mut view = self.view.lock().await;
        view.config = command::persist(host, change)?;
        if view.enabled && streams(&view.config) {
            host.subscribe_events(&["message_update"]).await?;
        }
        view.generation += 1;
        self.refresh.notify_one();
        view.draw(host).await
    }

    async fn event(&self, ev: EventCtx) -> Result<()> {
        let host = ev.host();
        let mut view = self.view.lock().await;
        if ev.name() == "session_start" {
            if !interactive(ev.snapshot()) {
                view.enabled = false;
                return Ok(());
            }
            view.start(ev.snapshot(), config::load(&host.agent_dir()));
            let live = streams(&view.config);
            let events: Vec<_> = EVENTS
                .iter()
                .copied()
                .filter(|name| live || *name != "message_update")
                .collect();
            host.subscribe_events(&events).await?;
        }
        if ev.name() == "session_shutdown" {
            view.enabled = false;
            view.generation += 1;
            return Ok(());
        }
        if !view.enabled || (ev.name() == "message_update" && !streams(&view.config)) {
            return Ok(());
        }
        let entry = view.observe(&ev);
        if matches!(
            ev.name(),
            "session_start" | "session_tree" | "session_compact" | "model_select" | "agent_end"
        ) {
            self.refresh.notify_one();
        }
        if ev.name() == "message_update" && view.last.elapsed() < Duration::from_millis(125) {
            return Ok(());
        }
        view.draw(host).await?;
        drop(view);
        if let Some(entry) = entry {
            host.append_entry(summary::KIND, &entry).await?;
        }
        Ok(())
    }
}

pub fn extension() -> Extension {
    extension_at(&pi_ext_sdk::paths::agent_dir())
}

/// Renderer slots are part of the initialize response. Other settings reload
/// from the host's profile at session_start.
pub fn extension_at(agent_dir: &std::path::Path) -> Extension {
    let config = if pi_ext_sdk::describe::requested() {
        Config::new(&Value::Null)
    } else {
        config::load(agent_dir)
    };
    let slots = config.tools().clone();
    let app = Arc::new(App {
        view: Mutex::new(View::new(config)),
        refresh: Notify::new(),
    });
    let ext = Extension::new("zentui").description(include_str!("../describe.json"));
    let mut ext = tools::register(ext, &app, &slots);
    for name in std::iter::once("session_start").chain(EVENTS.iter().copied()) {
        let a = app.clone();
        let handler = move |ev: EventCtx| {
            let a = a.clone();
            async move { a.event(ev).await }
        };
        ext = if name == "session_start" {
            ext.on(name, handler)
        } else {
            ext.on_later(name, handler)
        };
    }
    let (start, theme, footer, surface) = (app.clone(), app.clone(), app.clone(), app.clone());
    ext.on_start(move |host: Host| start.clone().start(host))
        .on_theme_change(move |theme_data: Theme, host: Host| {
            let app = theme.clone();
            async move {
                let mut view = app.view.lock().await;
                view.data.theme = theme_data;
                view.draw(&host).await
            }
        })
        .on_footer_change(move |data: Value, host: Host| {
            let app = footer.clone();
            async move {
                let mut view = app.view.lock().await;
                view.data.snapshot.footer = Some(data);
                view.draw(&host).await
            }
        })
        .on_surface(move |event: SurfaceEvent, host: Host| {
            let app = surface.clone();
            async move {
                let mut view = app.view.lock().await;
                match event {
                    SurfaceEvent::Resize { surface, width }
                        if surface == "footer" || surface == "widget:zentui-metadata" =>
                    {
                        view.width = Some(width);
                        view.draw(&host).await?;
                    }
                    SurfaceEvent::Closed { surface } => view.closed(&surface),
                    _ => {}
                }
                Ok(())
            }
        })
        .entry_renderer(summary::KIND, |req: EntryRender, _| async move {
            Ok(summary::render(&req))
        })
        .command(
            "zentui",
            "Configure Zentui",
            move |args, ctx: CommandCtx| {
                let app = app.clone();
                async move {
                    if let Err(error) = command::run(&app, &args, &ctx).await {
                        if !ctx.snapshot().has_ui {
                            return Err(error);
                        }
                        pi_ext_sdk::warn!("zentui: {error}");
                        ctx.host()
                            .notify_error("Could not update Zentui settings. Check zentui.json.")
                            .await?;
                    }
                    Ok(())
                }
            },
        )
        .completions("zentui", |prefix: String, _| async move {
            Ok(command::completions(&prefix))
        })
}

pub fn main() -> std::process::ExitCode {
    extension().run()
}
