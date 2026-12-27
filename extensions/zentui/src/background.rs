use crate::config::{Config, text};
use crate::{App, project};
use pi_ext_sdk::prelude::*;
use std::sync::Arc;
use std::time::Duration;

impl App {
    pub(super) async fn start(self: Arc<Self>, host: Host) -> Result<()> {
        if !host.snapshot().as_deref().is_some_and(crate::interactive) {
            return Ok(());
        }
        let app = self.clone();
        let h = host.clone();
        tokio::spawn(async move {
            app.watch(h).await;
        });
        if host.init().is_some_and(|i| i.has_feature("ui.getTheme")) {
            let theme = host.theme().await?;
            let mut view = self.view.lock().await;
            view.data.theme = theme;
            view.draw(&host).await?;
        }
        for (channel, working) in [
            ("zentui:variable", false),
            ("zentui:working-line-segment", true),
        ] {
            let mut updates = host.subscribe(channel).await?;
            let app = self.clone();
            let h = host.clone();
            tokio::spawn(async move {
                while let Some(update) = updates.recv().await {
                    let mut view = app.view.lock().await;
                    if !view.enabled {
                        continue;
                    }
                    let key = text(&update["key"]);
                    let value = text(&update["text"]);
                    if key.is_empty()
                        || key.encode_utf16().count() > 64
                        || value.encode_utf16().count() > 256
                        || update.get("text").is_some_and(|s| !s.is_string())
                    {
                        continue;
                    }
                    let map = if working {
                        &mut view.run.published
                    } else {
                        &mut view.data.custom
                    };
                    if value.is_empty() {
                        map.remove(key);
                    } else if map.contains_key(key) || map.len() < 16 {
                        map.insert(key.to_owned(), value.to_owned());
                    }
                    if let Err(e) = view.draw(&h).await {
                        pi_ext_sdk::warn!("zentui: {e}");
                    }
                }
            });
        }
        let mut clock = tokio::time::interval(Duration::from_secs(1));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            clock.tick().await;
            let mut view = self.view.lock().await;
            if view.enabled
                && (view.run.active()
                    || view.config.star()["segments"]["sessionDuration"] == true
                    || view.config.star()["segments"]["time"] == true
                    || !text(&view.config.star()["format"]).is_empty())
            {
                view.draw(&host).await?;
            }
        }
    }

    async fn watch(&self, host: Host) {
        loop {
            let interval = self.view.lock().await.config.refresh_ms;
            tokio::select! {
                _=self.refresh.notified()=>{},
                _=tokio::time::sleep(Duration::from_millis(interval)), if interval>0=>{},
            }
            let (generation, config, snapshot) = {
                let view = self.view.lock().await;
                if !view.enabled {
                    continue;
                }
                (
                    view.generation,
                    view.config.clone(),
                    view.data.snapshot.clone(),
                )
            };
            let project = if snapshot.is_project_trusted {
                project::Project::discover(&snapshot.cwd_path(), &config).await
            } else {
                project::Project::default()
            };
            let quota = match quota(&host, &snapshot, &config).await {
                Ok(quota) => quota,
                Err(error) => {
                    pi_ext_sdk::warn!("zentui: quota: {error}");
                    String::new()
                }
            };
            let mut view = self.view.lock().await;
            if view.generation != generation
                || snapshot.model != view.data.snapshot.model
                || snapshot.cwd != view.data.snapshot.cwd
            {
                continue;
            }
            view.data.project = project;
            view.data.quota = quota;
            if let Err(e) = view.draw(&host).await {
                pi_ext_sdk::warn!("zentui: {e}");
            }
        }
    }
}

async fn quota(host: &Host, snapshot: &Snapshot, c: &Config) -> Result<String> {
    let enabled = (c.footer_style() == "starship" && c.components["footer"]["codexQuota"] == true)
        || (c.components["editor"]["enabled"] == true
            && c.components["editor"]["codexQuota"] == true);
    let Some(model) = snapshot
        .model
        .as_ref()
        .filter(|m| enabled && matches!(m.provider.as_str(), "openai-codex" | "openai"))
    else {
        return Ok(String::new());
    };
    let provider = snapshot
        .footer
        .as_ref()
        .and_then(|f| f["sessionStats"]["authProvider"].as_str())
        .unwrap_or(&model.provider);
    let usage = host.usage(Some(provider)).await?;
    let Some(user) = usage
        .iter()
        .find(|u| u.provider == provider && u.error.is_none())
    else {
        return Ok(String::new());
    };
    let remaining = |minutes| {
        user.windows
            .iter()
            .find(|w| w.window_minutes == Some(minutes))
            .map_or("--".into(), |w| {
                format!("{}%", (100. - w.used_percent).clamp(0., 100.).round())
            })
    };
    let (five, week) = (remaining(300), remaining(10080));
    if five == "--" && week == "--" {
        Ok(String::new())
    } else {
        Ok(format!("5h {five} | week {week}"))
    }
}
