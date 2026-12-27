//! Estimates a price for models that pi has no price for, such as the models of an ACP agent:
//! the vendor is read from the model name, and the closest name in pi's catalog gives the price.

use pi_ext_sdk::Host;
use pi_ext_sdk::serde_json::{Value, json};

use crate::stats::{Cost, Source, Tokens};

/// USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
}

impl Price {
    fn read(cost: &Value) -> Option<Self> {
        let rate = |key: &str| cost.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let price = Self {
            input: rate("input"),
            output: rate("output"),
            cache_read: rate("cacheRead"),
            cache_write: rate("cacheWrite"),
        };
        (price.input > 0.0 || price.output > 0.0).then_some(price)
    }

    pub fn cost(&self, tokens: &Tokens) -> Cost {
        let usd = |count: u64, rate: f64| count as f64 * rate / 1_000_000.0;
        let parts = [
            usd(tokens.input, self.input),
            usd(tokens.output, self.output),
            usd(tokens.cache_read, self.cache_read),
            usd(tokens.cache_write, self.cache_write),
        ];
        Cost {
            parts,
            total: parts.iter().sum(),
            source: Source::Estimate,
            tokens: tokens.total(),
        }
    }
}

/// A word that starts a model name, and the catalog provider with the vendor's list prices.
const VENDORS: [(&str, &str); 25] = [
    ("claude", "anthropic"),
    ("opus", "anthropic"),
    ("sonnet", "anthropic"),
    ("haiku", "anthropic"),
    ("fable", "anthropic"),
    ("gpt", "openai"),
    ("chatgpt", "openai"),
    ("codex", "openai"),
    ("o1", "openai"),
    ("o3", "openai"),
    ("o4", "openai"),
    ("gemini", "google"),
    ("grok", "xai"),
    ("deepseek", "deepseek"),
    ("kimi", "moonshotai"),
    ("glm", "zai"),
    ("mistral", "mistral"),
    ("ministral", "mistral"),
    ("magistral", "mistral"),
    ("devstral", "mistral"),
    ("codestral", "mistral"),
    ("minimax", "minimax"),
    ("qwen", OPENROUTER),
    ("qwen3", OPENROUTER),
    ("llama", OPENROUTER),
];
/// Lists the models of every vendor, so it is asked when the vendor's own list has no match.
const OPENROUTER: &str = "openrouter";

/// Names that stand for a model family without the vendor's name.
const FAMILIES: [&str; 7] = ["opus", "sonnet", "haiku", "fable", "o1", "o3", "o4"];

/// Words that say nothing about the price.
const NOISE: [&str; 2] = ["latest", "preview"];

/// Words that change the price; a match must have the same ones.
const TIERS: [&str; 12] = [
    "mini", "nano", "lite", "flash", "pro", "small", "large", "air", "turbo", "spark", "codex",
    "coder",
];

/// The parts of a model name, without a vendor prefix, a `:variant`, or a date.
fn words(name: &str) -> Vec<String> {
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = name.split(':').next().unwrap_or(name).to_ascii_lowercase();
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty() && !NOISE.contains(word))
        .filter(|word| word.len() < 6 || !is_number(word))
        .map(str::to_owned)
        .collect()
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit())
}

fn numbers(words: &[String]) -> Vec<u32> {
    words
        .iter()
        .filter(|w| is_number(w))
        .filter_map(|w| w.parse().ok())
        .collect()
}

fn vendor(words: &[String]) -> Option<&'static str> {
    let find = |word: &String| VENDORS.iter().find(|(name, _)| name == word);
    words.iter().find_map(find).map(|(_, provider)| *provider)
}

/// The price of the catalog model whose name is closest to `wanted`: all of its words are in
/// `wanted`, and the version and tier are the same. A name without a version, such as `opus`,
/// takes the newest model of that family.
fn closest(wanted: &[String], models: &[Value]) -> Option<Price> {
    let version = numbers(wanted);
    let mut sorted_version = version.clone();
    sorted_version.sort_unstable();
    let has = |words: &[String], word: &str| words.iter().any(|w| w == word);
    let candidates = models.iter().filter_map(|model| {
        let price = Price::read(model.get("cost")?)?;
        let words = words(model.get("id")?.as_str()?);
        if TIERS
            .iter()
            .any(|tier| has(wanted, tier) != has(&words, tier))
        {
            return None;
        }
        let its_version = numbers(&words);
        let (shared, extra): (Vec<_>, Vec<_>) = words
            .iter()
            .filter(|word| !is_number(word))
            .partition(|word| has(wanted, word));
        let fits = if version.is_empty() {
            shared.len() > 1 || shared.iter().any(|word| FAMILIES.contains(&word.as_str()))
        } else {
            let mut sorted = its_version.clone();
            sorted.sort_unstable();
            sorted == sorted_version && extra.is_empty()
        };
        let rank = (shared.len(), std::cmp::Reverse(extra.len()), its_version);
        fits.then_some((rank, price))
    });
    candidates
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, price)| price)
}

/// Local models cost nothing, and `:free` models say so.
pub fn is_free(id: &str, base_url: Option<&str>) -> bool {
    let host = base_url
        .and_then(|url| url.split_once("://"))
        .map(|(_, rest)| rest.split(['/', '?']).next().unwrap_or(rest))
        .map(|host| host.rsplit('@').next().unwrap_or(host));
    let local = host.is_some_and(|host| {
        let private = ["localhost", "127.", "10.", "192.168.", "0.0.0.0", "[::1]"];
        let name = host.split(':').next().unwrap_or(host);
        private.iter().any(|prefix| host.starts_with(prefix)) || name.ends_with(".local")
    });
    local || id.ends_with(":free")
}

/// Asks pi's catalog for the price of the first of `names` that has a match.
pub async fn estimate(host: &Host, names: &[&str]) -> Option<Price> {
    for name in names {
        let wanted = words(name);
        let Some(provider) = vendor(&wanted) else {
            continue;
        };
        let providers = [provider, OPENROUTER];
        let count = if provider == OPENROUTER { 1 } else { 2 };
        for provider in &providers[..count] {
            let args = vec![json!("chat"), json!(provider)];
            let models = host
                .pi_call("ctx.modelRegistry", "getModelsOfType", args)
                .await;
            let models = models.unwrap_or_default();
            if let Some(price) = models.as_array().and_then(|list| closest(&wanted, list)) {
                return Some(price);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<Value> {
        [
            ("claude-opus-4-5", 25.0),
            ("claude-opus-4-5-20251101", 25.0),
            ("claude-opus-4-6", 26.0),
            ("claude-opus-5", 27.0),
            ("claude-sonnet-4-6", 15.0),
            ("claude-haiku-4-5", 5.0),
            ("anthropic/claude-3.5-haiku", 4.0),
            ("gpt-5", 10.0),
            ("gpt-5-mini", 2.0),
            ("gpt-5.3-codex", 14.0),
            ("gpt-5.3-codex-spark", 1.0),
            ("gemini-3-pro-preview", 12.0),
            ("gemini-3-flash", 3.0),
            ("free-model-1", 0.0),
        ]
        .map(|(id, output)| json!({ "id": id, "cost": { "input": 0.0, "output": output } }))
        .to_vec()
    }

    fn price(name: &str) -> Option<f64> {
        closest(&words(name), &catalog()).map(|price| price.output)
    }

    #[test]
    fn matches_the_same_version_and_tier() {
        for (name, expected) in [
            ("claude-opus-4.6", Some(26.0)),
            ("us.anthropic.claude-opus-4-6-v1:0", Some(26.0)),
            ("claude-4.6-opus-high-thinking", Some(26.0)),
            ("anthropic/claude-opus-4.5", Some(25.0)),
            ("claude-opus-4-6[1m]", Some(26.0)),
            ("Claude Sonnet 4.6", Some(15.0)),
            ("claude-3.5-haiku", Some(4.0)),
            ("gpt-5", Some(10.0)),
            ("gpt-5-mini-high", Some(2.0)),
            ("gpt-5.3-codex-high", Some(14.0)),
            ("gemini-3-pro-high", Some(12.0)),
            ("gpt-4o-2024-08-06", None),
            ("claude-opus-4.9", None),
            ("claude-opus-4-1", None),
            ("gpt-5-pro", None),
            ("gpt-5.9", None),
        ] {
            assert_eq!(price(name), expected, "{name}");
        }
    }

    #[test]
    fn a_family_name_takes_its_newest_model() {
        assert_eq!(price("opus"), Some(27.0));
        assert_eq!(price("sonnet"), Some(15.0));
        assert_eq!(price("claude"), None);
        assert_eq!(price("gpt-auto"), None);
        assert_eq!(price("default"), None);
    }

    #[test]
    fn vendors_come_from_the_name() {
        let vendor = |name: &str| super::vendor(&words(name));
        assert_eq!(vendor("claude-opus-4.6"), Some("anthropic"));
        assert_eq!(vendor("Opus 4.6"), Some("anthropic"));
        assert_eq!(vendor("openai/gpt-5.3-codex"), Some("openai"));
        assert_eq!(vendor("kimi-k2.6"), Some("moonshotai"));
        assert_eq!(vendor("qwen3-coder"), Some(OPENROUTER));
        assert_eq!(vendor("auto"), None);
    }

    #[test]
    fn local_and_free_models_get_no_estimate() {
        assert!(is_free("qwen3:8b", Some("http://localhost:11434/v1")));
        assert!(is_free("glm-5", Some("http://192.168.1.20:8080")));
        assert!(is_free("glm-5", Some("http://user@studio.local:80/v1")));
        assert!(is_free("deepseek/deepseek-v3:free", None));
        assert!(!is_free("gpt-5", Some("https://api.openai.com/v1")));
        assert!(!is_free("claude-opus-4.6", Some("acp://kiro")));
    }

    #[test]
    fn prices_every_kind_of_token() {
        let price = Price {
            input: 5.0,
            output: 25.0,
            cache_read: 0.5,
            cache_write: 6.25,
        };
        let tokens = Tokens {
            input: 1_000_000,
            output: 100_000,
            cache_read: 2_000_000,
            cache_write: 0,
            reasoning: 0,
        };
        let cost = price.cost(&tokens);
        assert_eq!(cost.parts, [5.0, 2.5, 1.0, 0.0]);
        assert_eq!((cost.total, cost.source), (8.5, Source::Estimate));
    }
}
