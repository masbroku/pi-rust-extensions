use crate::config::{Config, text};
use crate::metadata::Data;
use crate::paint::paint;
use crate::working::Run;
use crate::{editor, footer};
use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{ChatStyle, PromptLayout};
use std::time::Instant;

const WIDGET: &str = "zentui-metadata";

// The host redraws on every write, including identical lines.
#[derive(Default)]
struct Shown {
    footer: Option<Vec<String>>,
    metadata: Vec<String>,
    chat: ChatStyle,
    thinking: Option<String>,
    indicator: Option<(Vec<String>, u64)>,
    message: Option<String>,
}

pub struct View {
    pub config: Config,
    pub data: Data,
    pub run: Run,
    pub enabled: bool,
    pub generation: u64,
    pub width: Option<usize>,
    pub last: Instant,
    shown: Shown,
}

impl View {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            data: Data::default(),
            run: Run::default(),
            shown: Shown::default(),
            enabled: false,
            generation: 0,
            width: None,
            last: Instant::now(),
        }
    }

    pub fn start(&mut self, snapshot: &Snapshot, config: Config) {
        let theme = std::mem::take(&mut self.data.theme);
        self.data = Data {
            snapshot: snapshot.clone(),
            theme,
            ..Default::default()
        };
        self.config = config;
        self.run = Run::default();
        self.generation += 1;
        self.width = None;
        self.enabled = true;
    }

    pub fn observe(&mut self, ev: &EventCtx) -> Option<Value> {
        if ev.name() != "message_update" {
            let previous = self.data.snapshot.footer.take();
            self.data.snapshot = ev.snapshot().clone();
            if self.data.snapshot.footer.is_none() {
                self.data.snapshot.footer = previous;
            }
        }
        if ev.name() == "model_select" {
            self.data.quota.clear();
        }
        self.run.observe(
            ev.name(),
            ev.event(),
            self.config.working(),
            &self.data.theme,
            Instant::now(),
        )
    }

    pub fn closed(&mut self, surface: &str) {
        if surface == "footer" {
            self.shown.footer = None;
        }
        if surface == "widget:zentui-metadata" {
            self.shown.metadata.clear();
        }
    }

    pub async fn draw(&mut self, host: &Host) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        self.last = Instant::now();
        self.data.active = self.run.time();
        self.data.token_rate = self.run.rate();
        let feature = |key| host.init().is_some_and(|i| i.has_feature(key));
        let c = &self.config;
        let theme = &self.data.theme;
        if c.footer_style() == "native" && self.shown.metadata.is_empty() {
            // Neither surface can report a resize once metadata moves into the prompt.
            self.width = None;
        }
        let width = self
            .width
            .unwrap_or(self.data.snapshot.terminal_width.unwrap_or(80) as usize)
            .clamp(1, 8192);
        let mut lines = editor::metadata(c, &self.data, width);
        let mut chat = editor::chat(c, theme);
        let editor = &c.components["editor"];
        if editor["enabled"] == true && feature("ui.chatStyle") && feature("ui.promptRail") {
            match text(&editor["style"]) {
                "accent-rail" => chat.prompt_layout = Some(PromptLayout::Rail),
                "opencode" | "opencode-copy-friendly" => {
                    chat.prompt_layout = Some(if editor["style"] == "opencode" {
                        PromptLayout::SpacedRail
                    } else {
                        PromptLayout::Spaced
                    });
                    chat.prompt_metadata = lines.first().map(|s| s.trim_start().to_owned());
                    lines.clear();
                }
                _ => {}
            }
        }
        if feature("ui.chatStyle") && chat != self.shown.chat {
            host.set_chat_style(&chat).await?;
            self.shown.chat = chat;
        }
        let rows = footer::render(c, &self.data, width);
        if rows != self.shown.footer {
            match &rows {
                Some(lines) => host.set_footer(lines.clone()).await?,
                None => host.clear_footer().await?,
            }
            self.shown.footer = rows;
        }
        if lines != self.shown.metadata {
            if lines.is_empty() {
                host.clear_widget(WIDGET).await?;
            } else {
                host.set_widget(WIDGET, lines.clone(), Placement::BelowEditor)
                    .await?;
            }
            self.shown.metadata = lines;
        }
        if feature("ui.working") {
            let label = self.shown.chat.collapse_thinking.then(|| {
                if c.components["thinkingSteps"]["mode"] == "rail" {
                    "│ Thinking".into()
                } else {
                    "╰─ Thinking".into()
                }
            });
            if self.shown.thinking != label {
                host.set_hidden_thinking_label(label.as_deref()).await?;
                self.shown.thinking = label;
            }
            let config = c.working();
            let active = self.run.active() && config["enabled"] == true;
            let frames = active.then(|| indicator(config, theme));
            if self.shown.indicator != frames {
                if let Some((lines, speed)) = &frames {
                    host.set_working_indicator(Some(lines), Some(*speed))
                        .await?;
                } else {
                    host.set_working_indicator::<&str>(None, None).await?;
                }
                self.shown.indicator = frames;
            }
            let message = active.then(|| {
                let w = width
                    .min(80)
                    .saturating_sub(if config["spinner"] == "pulse" { 7 } else { 5 });
                self.run.row(config, w)
            });
            if message != self.shown.message {
                host.set_working_message(message.as_deref()).await?;
                self.shown.message = message;
            }
        }
        Ok(())
    }
}

fn indicator(config: &Value, theme: &Theme) -> (Vec<String>, u64) {
    // Pulse: Funky UI and pi-cc-tools. See NOTICE.
    let frames: &[&str] = match text(&config["spinner"]) {
        "braille" => &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
        "pinwheel" => &["-", "\\", "|", "/"],
        "claude-inspired" => &["·", "✢", "✳", "✶", "✻", "✽"],
        "pulse" => &["⠀⠶⠀", "⠰⣿⠆", "⢾⣉⡷", "⣏⠀⣹", "⡁⠀⢈"],
        _ => &["·", "✦", "✧", "✶", "✧", "✦"],
    };
    let reduced = std::env::var("PI_REDUCED_MOTION").is_ok_and(|s| !s.is_empty() && s != "0");
    let themed = config["colorSource"] == "theme";
    let speed = config["spinnerIntervalMs"]
        .as_u64()
        .filter(|n| (30..=1000).contains(n))
        .unwrap_or(100);
    let animated = config["animateSpinnerColor"] == true;
    let lines = frames
        .iter()
        .take(if reduced { 1 } else { frames.len() })
        .enumerate()
        .map(|(i, frame)| {
            let low = animated && (i == 0 || i + 1 == frames.len());
            let color = config["colors"][if low { "low" } else { "high" }]
                .as_str()
                .unwrap_or(match (themed, low) {
                    (true, true) => "muted",
                    (true, false) => "accent",
                    (false, true) => "cyan",
                    (false, false) => "bold cyan",
                });
            paint(theme, themed, color, frame)
        })
        .collect();
    (lines, speed)
}
