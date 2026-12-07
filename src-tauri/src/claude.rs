//! Claude API client. The API key lives in the OS keychain (like the Office
//! tokens) and never reaches the webview or JavaScript; every call goes
//! through the Rust core.
//!
//! This module only knows how to talk to the Messages API. What to ask and
//! what to do with the answer lives in `crate::ai`.

use anyhow::{anyhow, Context, Result};
use keyring::Entry;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

const SERVICE: &str = "BE-Mail";
const KEY_NAME: &str = "anthropic-api-key";
const API_URL: &str = "https://api.anthropic.com/v1/messages";

/// Cheap and fast: triage, summaries, task suggestions and style profiles.
pub const MODEL_FAST: &str = "claude-haiku-5-5";
/// Best writing quality; the default for drafts.
pub const MODEL_OPUS: &str = "claude-opus-5-5";
/// Half the price of Opus, still good drafts.
pub const MODEL_SONNET: &str = "claude-sonnet-5-5";

fn entry() -> Result<Entry> {
    Entry::new(SERVICE, KEY_NAME).context("Kon keychain-item niet openen")
}

/// Stores the API key (fits in one credential item; keys are ~110
/// characters, far below the Windows limit of 2560 bytes).
pub fn save_key(key: &str) -> Result<()> {
    entry()?
        .set_password(key)
        .context("Kon de API-sleutel niet opslaan in de keychain")
}

pub fn clear_key() -> Result<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e).context("Kon de API-sleutel niet verwijderen"),
    }
}

pub fn load_key() -> Result<Option<String>> {
    match entry()?.get_password() {
        Ok(k) => Ok(Some(k)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e).context("Kon de API-sleutel niet uit de keychain lezen"),
    }
}

/// One request to Claude. The system prompt is sent as a cached block, so
/// keep it identical between calls (no dates or ids in it): the variable
/// part goes in `user`.
pub struct Request<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub user: String,
    /// JSON schema for a structured answer; `None` = plain text.
    pub schema: Option<Value>,
    /// "low" | "medium" | "high"
    pub effort: &'a str,
    pub max_tokens: u32,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
}

pub struct Reply {
    pub text: String,
    pub usage: Usage,
    /// The model that actually answered (differs after a fallback).
    pub model: String,
}

/// Price in dollars per million tokens (input, output), December 2026.
fn prices(model: &str) -> (f64, f64) {
    if model.contains("haiku") {
        (0.10, 0.50)
    } else if model.contains("sonnet") {
        (2.0, 10.0)
    } else if model.contains("opus-5-5") {
        (4.0, 20.0)
    } else {
        // Older Opus (a fallback may land there): the more expensive rate,
        // so the monthly limit errs on the safe side.
        (5.0, 25.0)
    }
}

/// What a call cost in dollars: cache writes at 1.25x, cache reads at 0.1x
/// the input price.
pub fn cost_usd(model: &str, u: &Usage) -> f64 {
    let (inp, out) = prices(model);
    let input = u.input_tokens as f64
        + u.cache_creation_input_tokens as f64 * 1.25
        + u.cache_read_input_tokens as f64 * 0.1;
    (input * inp + u.output_tokens as f64 * out) / 1_000_000.0
}

#[derive(Deserialize)]
struct ApiResponse {
    #[serde(default)]
    content: Vec<ContentBlock>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    usage: Usage,
    #[serde(default)]
    model: String,
}

#[derive(Deserialize)]
struct ContentBlock {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct ApiError {
    error: ApiErrorBody,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    #[serde(default)]
    message: String,
}

fn http() -> reqwest::Client {
    use std::sync::OnceLock;
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                // A draft with thinking can take a while; triage is quick.
                .timeout(Duration::from_secs(180))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone()
}

/// Sends one request and returns the text (or the JSON string when a schema
/// was given) plus the token usage.
pub async fn complete(req: Request<'_>) -> Result<Reply> {
    let key = load_key()?.ok_or_else(|| {
        anyhow!("Geen Claude API-sleutel ingesteld. Voeg die toe bij Instellingen > AI.")
    })?;

    let mut output_config = json!({ "effort": req.effort });
    if let Some(schema) = &req.schema {
        output_config["format"] = json!({ "type": "json_schema", "schema": schema });
    }
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens,
        "system": [{
            "type": "text",
            "text": req.system,
            "cache_control": { "type": "ephemeral" }
        }],
        "messages": [{ "role": "user", "content": req.user }],
        "output_config": output_config,
    });

    let mut request = http()
        .post(API_URL)
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01");
    // Opus and Sonnet 5.5 can decline a request with a safety classifier; the
    // server-side fallback then reruns it on a model picked by refusal
    // category instead of leaving the user with nothing. Haiku has none.
    if !req.model.contains("haiku") {
        body["fallbacks"] = json!("default");
        request = request.header("anthropic-beta", "server-side-fallback-2026-07-01");
    }

    let resp = request
        .json(&body)
        .send()
        .await
        .context("Kon de Claude API niet bereiken (geen netwerk?)")?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let detail = serde_json::from_str::<ApiError>(&text)
            .map(|e| e.error.message)
            .unwrap_or_else(|_| text.clone());
        return Err(match status.as_u16() {
            401 => anyhow!("De Claude API-sleutel is ongeldig. Controleer de sleutel bij Instellingen > AI."),
            429 => anyhow!("Claude API: aanvraaglimiet bereikt. Probeer het over een minuut opnieuw."),
            500..=599 => anyhow!("De Claude API is tijdelijk niet beschikbaar. Probeer het zo opnieuw."),
            _ => anyhow!("Claude API-fout: {detail}"),
        });
    }

    let parsed: ApiResponse =
        serde_json::from_str(&text).context("Onverwacht antwoord van de Claude API")?;
    // A refusal is a 200 with stop_reason "refusal"; content may be empty.
    if parsed.stop_reason.as_deref() == Some("refusal") {
        return Err(anyhow!("Claude heeft dit verzoek geweigerd."));
    }
    if parsed.stop_reason.as_deref() == Some("max_tokens") && req.schema.is_some() {
        return Err(anyhow!("Claude gaf een onvolledig antwoord. Probeer het opnieuw."));
    }
    let out = parsed
        .content
        .iter()
        .filter(|b| b.kind == "text")
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    if out.is_empty() {
        return Err(anyhow!("Claude gaf een leeg antwoord."));
    }
    let model = if parsed.model.is_empty() {
        req.model.to_string()
    } else {
        parsed.model
    };
    Ok(Reply {
        text: out,
        usage: parsed.usage,
        model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_counts_cache_reads_at_a_tenth() {
        let u = Usage {
            input_tokens: 1_000_000,
            output_tokens: 0,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 1_000_000,
        };
        let c = cost_usd(MODEL_FAST, &u);
        assert!((c - 0.11).abs() < 1e-9, "{c}");
    }

    #[test]
    fn opus_is_priced_above_sonnet() {
        let u = Usage {
            output_tokens: 1000,
            ..Default::default()
        };
        assert!(cost_usd(MODEL_OPUS, &u) > cost_usd(MODEL_SONNET, &u));
    }
}
