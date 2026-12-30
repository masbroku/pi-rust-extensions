//! Ollama for pi-rust: discovers local models, registers provider `ollama` (OpenAI-compatible
//! API at `<host>/v1`), and manages models with `/ollama`.

pub mod client;
#[cfg(test)]
mod describe;
pub mod discovery;
pub mod panel;
pub mod state;
pub mod view;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{CompletionItem, complete_words};

use client::Client;
use discovery::{ModelInfo, discover, provider_config};
use state::{Ollama, PROVIDER, global_host, resolve_host};

const SUBCOMMANDS: [&str; 6] = ["list", "refresh", "pull", "delete", "show", "host"];

/// Builds the extension. `initial` is a discovery result from before `initialize`, which
/// pi then knows at startup, so `--model ollama/<id>` resolves.
pub fn extension(env_host: Option<String>, initial: Option<(String, Vec<ModelInfo>)>) -> Extension {
    let declared = initial
        .as_ref()
        .filter(|(_, models)| models.iter().any(ModelInfo::can_chat))
        .map(|(host, models)| provider_config(host, models));
    let ollama = Arc::new(Ollama::new(env_host, initial));
    let mut ext = Extension::new("ollama");
    if let Some(config) = declared {
        ext = ext.provider(PROVIDER, config);
    }
    let (start, listed) = (ollama.clone(), ollama.clone());
    ext.on("session_start", move |ev: EventCtx| {
        let ollama = start.clone();
        async move {
            let host = ev.host().clone();
            tokio::spawn(async move {
                if let Err(error) = ollama.refresh(&host).await {
                    pi_ext_sdk::info!("ollama: discovery failed: {error}");
                }
            });
            Ok(())
        }
    })
    .command(
        "ollama",
        "Manage local Ollama models: list, pull, delete, refresh, host",
        move |args, ctx: CommandCtx| panel::run(ollama.clone(), args, ctx),
    )
    .completions("ollama", move |prefix: String, _host: Host| {
        let items = completions(&listed.models(), &prefix);
        async move { Ok(items) }
    })
}

fn completions(models: &[ModelInfo], prefix: &str) -> Option<Vec<CompletionItem>> {
    let mut items: Vec<CompletionItem> = SUBCOMMANDS
        .iter()
        .map(|sub| match *sub {
            "pull" | "delete" | "show" | "host" => CompletionItem::new(format!("{sub} ")),
            _ => CompletionItem::new(*sub),
        })
        .collect();
    for action in ["delete", "show"] {
        items.extend(
            models
                .iter()
                .map(|model| CompletionItem::new(format!("{action} {}", model.tag.name))),
        );
    }
    complete_words(prefix, items)
}

/// Discovery against the global host, bounded so pi does not wait on a stopped Ollama.
fn startup_discovery(env_host: Option<String>) -> Option<(String, Vec<ModelInfo>)> {
    let agent_dir = pi_ext_sdk::paths::agent_dir();
    let base = resolve_host(None, global_host(&agent_dir), env_host);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(async {
        let client = Client::new(&base);
        let models = tokio::time::timeout(Duration::from_millis(1500), discover(&client))
            .await
            .ok()?
            .ok()?;
        Some((base, models))
    })
}

pub fn main() -> ExitCode {
    let env_host = std::env::var("OLLAMA_HOST").ok();
    let initial = startup_discovery(env_host.clone());
    extension(env_host, initial).run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use client::Tag;

    #[test]
    fn completes_the_installed_models() {
        let tag = Tag {
            name: "qwen3:8b".into(),
            ..Tag::default()
        };
        let models = [ModelInfo::new(tag, None)];
        let values = |prefix: &str| -> Vec<String> {
            let items = completions(&models, prefix).unwrap_or_default();
            items.into_iter().map(|item| item.value).collect()
        };
        assert_eq!(values("de"), ["delete "]);
        assert_eq!(values("delete "), ["delete qwen3:8b"]);
        assert_eq!(values("show q"), ["show qwen3:8b"]);
        assert_eq!(values("pull "), Vec::<String>::new());
    }
}
