//! IBM Consulting Advantage (ICA) OpenAI-compatible inference client.

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::services::keychain::KeychainService;
use crate::services::settings::SettingsService;
use chrono::Utc;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

pub const DEFAULT_ICA_API_URL: &str = "https://api.servicesessentials.ibm.com/v1";
pub const LEGACY_ICA_API_URL: &str = "https://api.nextgen-beta.ica.ibm.com/ica/v1";
pub const DEFAULT_OPENAI_API_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_ANTHROPIC_API_URL: &str = "https://api.anthropic.com/v1";
pub const DEFAULT_ICA_REASONING_EFFORT: &str = "medium";
pub const SECRET_ICA_API: &str = "ica_api_key";
pub const SECRET_OPENAI_API: &str = "openai_api_key";
pub const SECRET_ANTHROPIC_API: &str = "anthropic_api_key";
pub const SECRET_CUSTOM_LLM_API: &str = "custom_llm_api_key";

const MODELS_TIMEOUT: Duration = Duration::from_secs(20);
const PREDICTION_TIMEOUT: Duration = Duration::from_secs(45);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(180);
const TITLE_TIMEOUT: Duration = Duration::from_secs(12);
const SETTING_ICA_USAGE: &str = "ica_token_usage";
const SETTING_ICA_WINDOWS: &str = "ica_model_windows";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IcaStatus {
    pub ready: bool,
    pub key_present: bool,
    pub api_url: String,
    pub default_model: String,
    pub reasoning_effort: String,
    pub models: Vec<String>,
    #[serde(default)]
    pub verified_url: String,
    #[serde(default)]
    pub model_windows: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IcaTokenDelta {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IcaModelUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub requests: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IcaUsageSnapshot {
    pub available: bool,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub requests: u64,
    #[serde(default)]
    pub by_model: BTreeMap<String, IcaModelUsage>,
    #[serde(default)]
    pub captured_at: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub remaining_tokens: Option<u64>,
    #[serde(default)]
    pub total_quota: Option<u64>,
    #[serde(default)]
    pub unit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IcaPredictionResult {
    pub ok: bool,
    pub message: String,
    pub models: Vec<String>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub sample: Option<String>,
    #[serde(default)]
    pub verified_url: String,
    #[serde(default)]
    pub model_windows: BTreeMap<String, u64>,
    #[serde(default)]
    pub usage: Option<IcaTokenDelta>,
}

#[derive(Debug, Clone)]
pub struct IcaCredentials {
    pub api_url: String,
    pub api_key: String,
}

pub fn normalize_base_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return DEFAULT_ICA_API_URL.to_string();
    }
    let mut value = trimmed.trim_end_matches('/').to_string();
    for suffix in ["/chat/completions", "/models"] {
        if let Some(stripped) = value.strip_suffix(suffix) {
            value = stripped.trim_end_matches('/').to_string();
        }
    }
    if value == LEGACY_ICA_API_URL {
        DEFAULT_ICA_API_URL.to_string()
    } else if value.is_empty() {
        DEFAULT_ICA_API_URL.to_string()
    } else {
        value
    }
}

/// Upgrade the retired ICA gateway and recover the profile that older builds
/// incorrectly stored in the generic Custom slot.
pub fn migrate_legacy_ica_configuration(db: &Database) -> AppResult<()> {
    let settings_service = SettingsService::new();
    let raw_profiles = settings_service
        .get_raw(db, "ica_profiles")?
        .and_then(|value| {
            serde_json::from_str::<BTreeMap<String, crate::models::settings::InferenceProfile>>(
                &value,
            )
            .ok()
        })
        .unwrap_or_default();
    let custom_ica_profile = raw_profiles
        .get("custom")
        .filter(|profile| normalize_base_url(&profile.api_url) == DEFAULT_ICA_API_URL)
        .cloned();
    let raw_url = settings_service
        .get_raw(db, "ica_api_url")?
        .and_then(|value| serde_json::from_str::<String>(&value).ok().or(Some(value)))
        .unwrap_or_default();
    let needs_gateway_upgrade = normalize_base_url(&raw_url) == DEFAULT_ICA_API_URL
        && (raw_url.trim_end_matches('/') == LEGACY_ICA_API_URL || custom_ica_profile.is_some());
    if !needs_gateway_upgrade {
        return Ok(());
    }

    let mut settings = settings_service.get(db)?;
    if let Some(mut profile) = custom_ica_profile {
        profile.api_url = DEFAULT_ICA_API_URL.into();
        if !profile.verified_url.trim().is_empty() {
            profile.verified_url = DEFAULT_ICA_API_URL.into();
        }
        settings.ica_api_url = profile.api_url;
        settings.ica_default_model = profile.default_model;
        settings.ica_reasoning_effort = profile.reasoning_effort;
        settings.ica_known_models = profile.known_models;
        settings.ica_verified_url = profile.verified_url;

        // The new IBM gateway used the Custom vault slot in affected builds.
        // Its successfully tested key is newer than the key for the retired gateway.
        let vault = KeychainService::new();
        if let Some(secret) = vault.get(SECRET_CUSTOM_LLM_API)? {
            if !secret.trim().is_empty() {
                vault.set(SECRET_ICA_API, secret.trim())?;
                vault.delete(SECRET_CUSTOM_LLM_API)?;
            }
        }
        settings.ica_profiles.remove("custom");
    } else {
        settings.ica_api_url = DEFAULT_ICA_API_URL.into();
        if !settings.ica_verified_url.trim().is_empty() {
            settings.ica_verified_url.clear();
        }
    }
    settings.ica_endpoint_kind = "ica".into();
    settings
        .ica_profiles
        .insert("ica".into(), settings.active_inference_profile());
    settings_service.update_all(db, &settings)
}

pub fn normalize_endpoint_kind(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "ollama" => "ollama",
        "custom" => "custom",
        _ => "ica",
    }
    .into()
}

pub fn infer_endpoint_kind(url: &str) -> String {
    if is_local_ollama_url(&normalize_base_url(url)) {
        "ollama".into()
    } else if normalize_base_url(url) == normalize_base_url(DEFAULT_ICA_API_URL) {
        "ica".into()
    } else {
        "custom".into()
    }
}

/// An OpenAI-compatible endpoint may be remote over HTTPS or the local Ollama
/// service. Reject URL credentials, fragments and query strings so a saved
/// IBM key can never be embedded in (or leaked to) an unexpected URL.
pub fn validate_inference_url(url: &str) -> AppResult<String> {
    let normalized = normalize_base_url(url);
    let parsed = url::Url::parse(&normalized)
        .map_err(|_| AppError::ValidationFailed("URL d’inférence invalide".into()))?;
    if parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(AppError::ValidationFailed(
            "URL d’inférence : hôte requis, sans identifiants, requête ou fragment".into(),
        ));
    }
    if parsed.scheme() != "https" && !is_loopback_inference_url(&normalized) {
        return Err(AppError::ValidationFailed(
            "L’inférence distante exige HTTPS ; HTTP est réservé aux serveurs locaux sur une adresse de boucle, un port explicite et le chemin /v1."
                .into(),
        ));
    }
    Ok(normalized)
}

/// Custom local servers (oMLX, LM Studio, vLLM) may require their own key.
/// This affects URL validation only: only Ollama gets dummy credentials, and
/// custom endpoints never inherit an IBM or OpenAI credential.
fn is_loopback_inference_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else { return false; };
    let loopback = match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    url.scheme() == "http" && loopback && url.port().is_some_and(|port| port > 0)
        && url.path().trim_end_matches('/') == "/v1"
        && url.username().is_empty() && url.password().is_none()
        && url.query().is_none() && url.fragment().is_none()
}

pub fn is_local_ollama_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "http"
        && matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "::1"))
        && parsed.port_or_known_default() == Some(11434)
        && parsed.path().trim_end_matches('/') == "/v1"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.query().is_none()
        && parsed.fragment().is_none()
}

pub fn normalize_reasoning_effort(value: &str) -> &'static str {
    match value.trim().to_ascii_lowercase().as_str() {
        "low" => "low",
        "high" => "high",
        _ => "medium",
    }
}

/// Token budget scaled by the composer / settings effort pill.
pub fn max_tokens_for_effort(effort: &str) -> u32 {
    match normalize_reasoning_effort(effort) {
        "low" => 4096,
        "high" => 16384,
        _ => 8192,
    }
}

/// Cap the requested completion against the model context window. The model
/// catalog does not consistently expose a separate output limit, so keep at
/// least three quarters of the window available for instructions, history and
/// tool results. This also prevents a 16k "high" budget from being sent to an
/// 8k local model.
pub fn completion_token_budget(model: &str, effort: &str, context_window: u64) -> u32 {
    let id = unqualified_model_id(model);
    // Gemini's OpenAI compatibility layer counts hidden thinking and visible
    // output in the same completion cap. At high effort the documented
    // thinking budget alone can reach 24,576 tokens, so reserve another 8k for
    // the actual answer and tool calls.
    let requested = if id.contains("gemini") {
        match normalize_reasoning_effort(effort) {
            "low" => 4_096,
            "high" => 32_768,
            _ => 12_288,
        }
    } else {
        u64::from(max_tokens_for_effort(effort))
    };
    let context_cap = (context_window.max(1) / 4).max(256);
    requested.min(context_cap).min(u64::from(u32::MAX)) as u32
}

fn unqualified_model_id(model: &str) -> String {
    model
        .rsplit('/')
        .next()
        .unwrap_or(model)
        .trim()
        .to_ascii_lowercase()
}

/// OpenAI reasoning models reject the legacy `max_tokens` field. Other
/// OpenAI-compatible gateways are more broadly compatible with it.
pub fn completion_token_parameter(model: &str) -> &'static str {
    let id = unqualified_model_id(model);
    if id.starts_with("gpt-5")
        || id.starts_with("o1")
        || id.starts_with("o3")
        || id.starts_with("o4")
    {
        "max_completion_tokens"
    } else {
        "max_tokens"
    }
}

/// Return an OpenAI-style reasoning value only for model families that define
/// that field. Claude, Gemini, Ollama and unknown custom aliases either use a
/// provider-specific thinking control or reject the field entirely.
pub fn reasoning_effort_for_model<'a>(
    model: &str,
    api_url: &str,
    effort: &'a str,
) -> Option<&'a str> {
    if is_local_ollama_url(api_url) {
        return None;
    }
    let id = unqualified_model_id(model);
    (completion_token_parameter(model) == "max_completion_tokens" || id.contains("gemini"))
        .then(|| normalize_reasoning_effort(effort))
}

fn attach_reasoning_effort(body: &mut Value, effort: &str) {
    // Prefer the OpenAI-style top-level field only. Nested `reasoning: { effort }`
    // is rejected by several ICA model groups (gpt-4o, Claude, gpt-5.x).
    if let Some(object) = body.as_object_mut() {
        object.insert(
            "reasoning_effort".into(),
            Value::String(normalize_reasoning_effort(effort).to_string()),
        );
    }
}

fn strip_reasoning_fields(body: &mut Value) {
    if let Some(object) = body.as_object_mut() {
        object.remove("reasoning_effort");
        object.remove("reasoning");
    }
}

fn attach_completion_limit(body: &mut Value, model: &str, max_tokens: u32) {
    if let Some(object) = body.as_object_mut() {
        object.remove("max_tokens");
        object.remove("max_completion_tokens");
        object.insert(
            completion_token_parameter(model).into(),
            Value::from(max_tokens),
        );
    }
}

fn swap_completion_limit(body: &mut Value) {
    if let Some(object) = body.as_object_mut() {
        if let Some(value) = object.remove("max_completion_tokens") {
            object.insert("max_tokens".into(), value);
        } else if let Some(value) = object.remove("max_tokens") {
            object.insert("max_completion_tokens".into(), value);
        }
    }
}

fn is_reasoning_unsupported_error(error: &AppError) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("reasoning")
        || text.contains("unrecognized request argument")
        || text.contains("unknown parameter")
}

fn is_completion_limit_unsupported_error(error: &AppError) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    (text.contains("max_tokens") || text.contains("max_completion_tokens"))
        && (text.contains("unsupported")
            || text.contains("unrecognized")
            || text.contains("unknown parameter")
            || text.contains("not permitted"))
}

/// oMLX can unload a model mid-stream (session race) and return
/// `'NoneType' object has no attribute 'config'`. One short retry usually works
/// after the pool settles; this is a Bob-side mitigation, not an oMLX patch.
pub fn is_omlx_session_race_error(error: &AppError) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("nonetype") && text.contains("config")
}

pub fn is_ica_provider(provider: &str) -> bool {
    provider.trim().eq_ignore_ascii_case("ica")
}

/// Historical IPC name `agent_provider=ica` means “Agno agent runtime”, not
/// “IBM ICA URL only”. Ollama and custom OpenAI-compatible endpoints also use
/// Agno when this returns true; the Model Router is `ica_endpoint_kind`.
pub fn uses_agno_agent_runtime(provider: &str) -> bool {
    is_ica_provider(provider)
}

/// ICA is usable in the composer only after a key is stored and the current URL
/// has passed a live prediction test.
pub fn is_ready(key_present: bool, api_url: &str, verified_url: &str) -> bool {
    if !key_present {
        return false;
    }
    let verified = verified_url.trim();
    if verified.is_empty() {
        return false;
    }
    normalize_base_url(api_url) == normalize_base_url(verified)
}

fn credential_source(api_url: &str) -> (&'static str, &'static str) {
    let normalized = normalize_base_url(api_url);
    if is_local_ollama_url(&normalized) || normalized == normalize_base_url(DEFAULT_ICA_API_URL) {
        (SECRET_ICA_API, "ICA_API_KEY")
    } else if normalized == normalize_base_url(DEFAULT_OPENAI_API_URL) {
        (SECRET_OPENAI_API, "OPENAI_API_KEY")
    } else if normalized == normalize_base_url(DEFAULT_ANTHROPIC_API_URL) {
        (SECRET_ANTHROPIC_API, "ANTHROPIC_API_KEY")
    } else {
        // Other custom HTTPS endpoints share one vault slot.
        (SECRET_CUSTOM_LLM_API, "CUSTOM_LLM_API_KEY")
    }
}

pub fn api_key_present(api_url: &str) -> bool {
    let (secret_account, environment_name) = credential_source(api_url);
    KeychainService::new().exists(secret_account)
        || std::env::var(environment_name)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .is_some()
}

pub fn credentials_available(api_url: &str) -> bool {
    is_local_ollama_url(&normalize_base_url(api_url)) || api_key_present(api_url)
}

pub fn resolve_credentials(api_url: &str) -> AppResult<IcaCredentials> {
    let api_url = validate_inference_url(api_url)?;
    if is_local_ollama_url(&api_url) {
        // Agno's OpenAI client expects a non-empty API key, even though Ollama
        // ignores it. Never forward the real ICA credential to a local service.
        return Ok(IcaCredentials {
            api_url,
            api_key: "ollama-local".into(),
        });
    }
    let (secret_account, environment_name) = credential_source(&api_url);
    let api_key = KeychainService::new()
        .get(secret_account)
        .ok()
        .flatten()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var(environment_name)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .ok_or_else(|| {
            AppError::BobAuthFailed(
                "Aucune clé API ICA. Enregistrez-la dans Réglages → ICA.".into(),
            )
        })?;
    Ok(IcaCredentials { api_url, api_key })
}

pub fn preferred_default_model(models: &[String], current: &str) -> Option<String> {
    let current = current.trim();
    if !current.is_empty() && models.iter().any(|item| item == current) {
        return Some(current.to_string());
    }
    const PREFERRED: &[&str] = &[
        "gpt-4o",
        "claude-sonnet-4-5",
        "claude-sonnet-4-6",
        "claude-sonnet-5",
        "gpt-5.5-gus",
        "gemini-3.5-flash",
    ];
    for candidate in PREFERRED {
        if models.iter().any(|item| item == candidate) {
            return Some((*candidate).to_string());
        }
    }
    models.first().cloned()
}

fn prediction_model(
    models: &[String],
    requested: &str,
    api_url: &str,
) -> AppResult<(String, bool)> {
    let requested = requested.trim();
    if requested.len() > 200 || requested.chars().any(char::is_control) {
        return Err(AppError::ValidationFailed(
            "Identifiant de modèle invalide".into(),
        ));
    }
    let qualified = qualified_model_variants(models, requested);
    let custom_alias = infer_endpoint_kind(api_url) == "custom"
        && !requested.is_empty()
        && !models.iter().any(|item| item == requested);
    let model = if qualified.len() > 1 {
        // OmniRoute-style gateways may expose a convenient bare alias together
        // with several provider-qualified ids, while /chat/completions rejects
        // that alias as ambiguous. Pick a stable qualified id and persist it.
        qualified.first().cloned()
    } else if custom_alias {
        Some(requested.to_string())
    } else {
        preferred_default_model(models, requested)
    }
    .ok_or_else(|| AppError::BobExecutionFailed("Aucun modèle disponible pour le test.".into()))?;
    Ok((model, custom_alias))
}

fn qualified_model_variants(models: &[String], requested: &str) -> Vec<String> {
    let requested = requested.trim();
    if requested.is_empty() || requested.contains('/') {
        return Vec::new();
    }
    let suffix = format!("/{requested}");
    let mut variants = models
        .iter()
        .filter(|model| model.ends_with(&suffix))
        .cloned()
        .collect::<Vec<_>>();
    variants.sort();
    variants.dedup();
    variants
}

fn ambiguous_model_suggestions(raw: &Value, requested: &str) -> Vec<String> {
    let detail = raw
        .pointer("/error/message")
        .or_else(|| raw.pointer("/error/detail"))
        .or_else(|| raw.get("message"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !detail.to_ascii_lowercase().contains("ambiguous model") {
        return Vec::new();
    }
    let suffix = format!("/{}", requested.trim());
    let Ok(pattern) = regex::Regex::new(r"[A-Za-z0-9._-]+/[A-Za-z0-9._-]+") else {
        return Vec::new();
    };
    let mut suggestions = pattern
        .find_iter(detail)
        .map(|value| value.as_str().to_string())
        .filter(|value| value.ends_with(&suffix))
        .collect::<Vec<_>>();
    suggestions.sort();
    suggestions.dedup();
    suggestions
}

/// Resolve the model used for one ICA run: request snapshot wins over settings.
pub fn resolve_session_model(request_model: Option<&str>, settings_default: &str) -> String {
    request_model
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(settings_default.trim())
        .to_string()
}

/// Resolve reasoning effort for one ICA run: request snapshot wins over settings.
pub fn resolve_session_effort(request_effort: Option<&str>, settings_default: &str) -> String {
    request_effort
        .map(normalize_reasoning_effort)
        .unwrap_or_else(|| normalize_reasoning_effort(settings_default))
        .to_string()
}

pub fn guess_context_window(model: &str) -> u64 {
    let id = model.to_ascii_lowercase();
    if id.contains("gemini") {
        1_048_576
    } else if id.contains("claude") {
        200_000
    } else if id.contains("gpt-4.1") || id.contains("gpt-5") {
        1_048_576
    } else {
        crate::services::bob_context::DEFAULT_CONTEXT_WINDOW
    }
}

pub fn context_window_for(model: &str, known: &BTreeMap<String, u64>) -> u64 {
    known
        .get(model)
        .copied()
        .filter(|value| *value > 0)
        .unwrap_or_else(|| guess_context_window(model))
}

pub fn parse_model_context_window(item: &Value) -> Option<u64> {
    const KEYS: &[&str] = &[
        "context_window",
        "contextWindow",
        "context_length",
        "contextLength",
        "max_model_len",
        "maxModelLen",
        "max_input_tokens",
        "maxInputTokens",
    ];
    for key in KEYS {
        if let Some(value) = as_u64(item.get(*key).unwrap_or(&Value::Null)).filter(|n| *n >= 1_024)
        {
            return Some(value);
        }
    }
    item.get("meta")
        .and_then(parse_model_context_window)
        .or_else(|| item.get("metadata").and_then(parse_model_context_window))
}

pub fn extract_token_usage(raw: &Value) -> Option<IcaTokenDelta> {
    let usage = raw.get("usage")?;
    let prompt = as_u64(
        usage
            .get("prompt_tokens")
            .or_else(|| usage.get("input_tokens"))
            .unwrap_or(&Value::Null),
    )
    .unwrap_or(0);
    let completion = as_u64(
        usage
            .get("completion_tokens")
            .or_else(|| usage.get("output_tokens"))
            .unwrap_or(&Value::Null),
    )
    .unwrap_or(0);
    let total = as_u64(usage.get("total_tokens").unwrap_or(&Value::Null))
        .unwrap_or(prompt.saturating_add(completion));
    if prompt == 0 && completion == 0 && total == 0 {
        return None;
    }
    Some(IcaTokenDelta {
        prompt_tokens: prompt,
        completion_tokens: completion,
        total_tokens: total.max(prompt.saturating_add(completion)),
    })
}

fn as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|n| u64::try_from(n).ok()))
        .or_else(|| {
            value
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .map(|n| n.round() as u64)
        })
}

pub fn load_model_windows(db: &Database) -> BTreeMap<String, u64> {
    SettingsService::new()
        .get_raw(db, SETTING_ICA_WINDOWS)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_model_windows(db: &Database, windows: &BTreeMap<String, u64>) {
    if let Ok(raw) = serde_json::to_string(windows) {
        let _ = SettingsService::new().update_key(db, SETTING_ICA_WINDOWS, &raw);
    }
}

pub fn load_usage(db: &Database) -> IcaUsageSnapshot {
    let mut snapshot: IcaUsageSnapshot = SettingsService::new()
        .get_raw(db, SETTING_ICA_USAGE)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if snapshot.unit.trim().is_empty() {
        snapshot.unit = "tokens".into();
    }
    snapshot.available = snapshot.requests > 0 || snapshot.total_tokens > 0;
    if snapshot.message.is_empty() {
        snapshot.message = if snapshot.available {
            "Usage ICA mesuré depuis les réponses /chat/completions.".into()
        } else {
            "Aucun usage ICA enregistré pour le moment.".into()
        };
    }
    snapshot
}

pub fn record_usage(db: &Database, model: &str, delta: &IcaTokenDelta) -> IcaUsageSnapshot {
    let mut snapshot = load_usage(db);
    snapshot.prompt_tokens = snapshot.prompt_tokens.saturating_add(delta.prompt_tokens);
    snapshot.completion_tokens = snapshot
        .completion_tokens
        .saturating_add(delta.completion_tokens);
    snapshot.total_tokens = snapshot.total_tokens.saturating_add(delta.total_tokens);
    snapshot.requests = snapshot.requests.saturating_add(1);
    snapshot.captured_at = Utc::now().to_rfc3339();
    snapshot.available = true;
    snapshot.unit = "tokens".into();
    snapshot.message = "Usage ICA mesuré depuis les réponses /chat/completions.".into();
    let entry = snapshot.by_model.entry(model.to_string()).or_default();
    entry.prompt_tokens = entry.prompt_tokens.saturating_add(delta.prompt_tokens);
    entry.completion_tokens = entry
        .completion_tokens
        .saturating_add(delta.completion_tokens);
    entry.total_tokens = entry.total_tokens.saturating_add(delta.total_tokens);
    entry.requests = entry.requests.saturating_add(1);
    if let Ok(raw) = serde_json::to_string(&snapshot) {
        let _ = SettingsService::new().update_key(db, SETTING_ICA_USAGE, &raw);
    }
    snapshot
}

fn http_client(timeout: Duration) -> AppResult<Client> {
    Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|error| AppError::BobExecutionFailed(error.to_string()))
}

fn error_from_body(status: reqwest::StatusCode, raw: &Value) -> AppError {
    let detail = raw
        .get("error")
        .and_then(|value| {
            value
                .get("message")
                .or_else(|| value.get("detail"))
                .or_else(|| value.get("type"))
        })
        .and_then(Value::as_str)
        .or_else(|| raw.get("message").and_then(Value::as_str))
        .unwrap_or_else(|| status.as_str());
    AppError::BobExecutionFailed(format!("ICA HTTP {status}: {detail}"))
}

pub async fn list_models_with_windows(
    credentials: &IcaCredentials,
) -> AppResult<(Vec<String>, BTreeMap<String, u64>)> {
    let url = format!("{}/models", credentials.api_url);
    let client = http_client(MODELS_TIMEOUT)?;
    let response = client
        .get(&url)
        .bearer_auth(&credentials.api_key)
        .send()
        .await
        .map_err(|error| AppError::BobExecutionFailed(format!("ICA inaccessible : {error}")))?;
    let status = response.status();
    let raw: Value = response.json().await.map_err(|error| {
        AppError::BobExecutionFailed(format!("Liste de modèles ICA invalide : {error}"))
    })?;
    if !status.is_success() {
        return Err(error_from_body(status, &raw));
    }
    let mut models = Vec::new();
    let mut windows = BTreeMap::new();
    if let Some(items) = raw.get("data").and_then(Value::as_array) {
        for item in items {
            let Some(id) = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            models.push(id.to_string());
            if let Some(window) = parse_model_context_window(item) {
                windows.insert(id.to_string(), window);
            }
        }
    }
    models.sort();
    models.dedup();
    if models.is_empty() {
        return Err(AppError::BobExecutionFailed(
            "ICA n’a renvoyé aucun modèle.".into(),
        ));
    }
    Ok((models, windows))
}

pub async fn list_models(credentials: &IcaCredentials) -> AppResult<Vec<String>> {
    let (models, _) = list_models_with_windows(credentials).await?;
    Ok(models)
}

pub async fn refresh_model_catalog(
    db: &Database,
    credentials: &IcaCredentials,
) -> AppResult<Vec<String>> {
    let (models, discovered) = list_models_with_windows(credentials).await?;
    if !discovered.is_empty() {
        let mut windows = load_model_windows(db);
        windows.extend(discovered);
        save_model_windows(db, &windows);
    }
    Ok(models)
}

pub async fn chat_completion(
    credentials: &IcaCredentials,
    model: &str,
    messages: &[Value],
    tools: Option<&Value>,
    reasoning_effort: &str,
) -> AppResult<Value> {
    let url = format!("{}/chat/completions", credentials.api_url);
    let effort = normalize_reasoning_effort(reasoning_effort);
    let mut body = json!({
        "model": model,
        "messages": messages,
    });
    attach_completion_limit(
        &mut body,
        model,
        completion_token_budget(model, effort, guess_context_window(model)),
    );
    if reasoning_effort_for_model(model, &credentials.api_url, effort).is_some() {
        attach_reasoning_effort(&mut body, effort);
    }
    if let Some(tools) =
        tools.filter(|value| value.as_array().is_some_and(|items| !items.is_empty()))
    {
        body["tools"] = tools.clone();
        body["tool_choice"] = json!("auto");
    }

    let client = http_client(COMPLETION_TIMEOUT)?;
    let send = |payload: Value| {
        let client = client.clone();
        let url = url.clone();
        let key = credentials.api_key.clone();
        async move {
            let response = client
                .post(&url)
                .bearer_auth(key)
                .json(&payload)
                .send()
                .await
                .map_err(|error| {
                    AppError::BobExecutionFailed(format!("Inférence ICA inaccessible : {error}"))
                })?;
            let status = response.status();
            let raw: Value = response.json().await.map_err(|error| {
                AppError::BobExecutionFailed(format!("Réponse ICA invalide : {error}"))
            })?;
            if !status.is_success() {
                return Err(error_from_body(status, &raw));
            }
            Ok(raw)
        }
    };

    let mut stripped_reasoning = false;
    let mut swapped_limit = false;
    loop {
        match send(body.clone()).await {
            Ok(raw) => return Ok(raw),
            Err(error) if !stripped_reasoning && is_reasoning_unsupported_error(&error) => {
                strip_reasoning_fields(&mut body);
                stripped_reasoning = true;
            }
            Err(error) if !swapped_limit && is_completion_limit_unsupported_error(&error) => {
                swap_completion_limit(&mut body);
                swapped_limit = true;
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn assistant_message_text(raw: &Value) -> Option<String> {
    let content = raw.pointer("/choices/0/message/content")?;
    if let Some(text) = content.as_str() {
        let trimmed = text.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    let mut parts = String::new();
    if let Some(items) = content.as_array() {
        for item in items {
            if let Some(text) = item
                .get("text")
                .and_then(Value::as_str)
                .or_else(|| item.as_str())
            {
                parts.push_str(text);
            }
        }
    }
    let trimmed = parts.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Lightweight one-shot completion without tools. Used for conversation titles.
/// Does not send `reasoning_effort`: thinking models (Gemini, etc.) otherwise
/// spend the tiny title budget on hidden reasoning and return empty content.
pub async fn complete_text(
    credentials: &IcaCredentials,
    model: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> AppResult<String> {
    complete_text_with_timeout(credentials, model, system, user, max_tokens, TITLE_TIMEOUT).await
}

pub async fn complete_text_with_timeout(
    credentials: &IcaCredentials,
    model: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    timeout: Duration,
) -> AppResult<String> {
    let model = model.trim();
    if model.is_empty() {
        return Err(AppError::BobExecutionFailed(
            "Aucun modèle ICA sélectionné.".into(),
        ));
    }
    let url = format!("{}/chat/completions", credentials.api_url);
    let mut body = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ],
    });
    attach_completion_limit(&mut body, model, max_tokens.max(64));
    let client = http_client(timeout)?;
    let send = |payload: Value| {
        let client = client.clone();
        let url = url.clone();
        let api_key = credentials.api_key.clone();
        async move {
            let response = client
                .post(&url)
                .bearer_auth(api_key)
                .json(&payload)
                .send()
                .await
                .map_err(|error| {
                    AppError::BobExecutionFailed(format!("Inférence ICA inaccessible : {error}"))
                })?;
            let status = response.status();
            let raw: Value = response.json().await.map_err(|error| {
                AppError::BobExecutionFailed(format!("Réponse ICA invalide : {error}"))
            })?;
            if status.is_success() {
                Ok(raw)
            } else {
                Err(error_from_body(status, &raw))
            }
        }
    };
    let raw = match send(body.clone()).await {
        Ok(raw) => raw,
        Err(error) if is_completion_limit_unsupported_error(&error) => {
            swap_completion_limit(&mut body);
            send(body).await?
        }
        Err(error) if is_omlx_session_race_error(&error) => {
            // Model unload race on local oMLX — wait briefly and retry once.
            tokio::time::sleep(Duration::from_millis(1500)).await;
            send(body).await.map_err(|retry| {
                AppError::BobExecutionFailed(format!(
                    "Le runtime local (oMLX) a interrompu la session (NoneType.config). Réessayez quand le modèle est chargé. Détail : {retry}"
                ))
            })?
        }
        Err(error) => return Err(error),
    };
    assistant_message_text(&raw)
        .ok_or_else(|| AppError::BobExecutionFailed("Réponse ICA vide pour le titre.".into()))
}

pub async fn run_prediction(
    api_url: &str,
    api_key_override: Option<&str>,
    preferred_model: &str,
) -> AppResult<IcaPredictionResult> {
    let checked_url = validate_inference_url(api_url)?;
    let mut credentials = if let Some(override_key) = api_key_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        IcaCredentials {
            api_url: checked_url.clone(),
            api_key: if is_local_ollama_url(&checked_url) {
                "ollama-local".into()
            } else {
                override_key.to_string()
            },
        }
    } else {
        resolve_credentials(api_url)?
    };

    if credentials.api_url != checked_url {
        credentials.api_url = checked_url;
    }

    let (mut models, model_windows) = list_models_with_windows(&credentials).await?;
    let (mut model, custom_alias) =
        prediction_model(&models, preferred_model, &credentials.api_url)?;
    let client = http_client(PREDICTION_TIMEOUT)?;
    let url = format!("{}/chat/completions", credentials.api_url);
    let send_prediction = |selected_model: String| {
        let client = client.clone();
        let url = url.clone();
        let api_key = credentials.api_key.clone();
        let local = is_local_ollama_url(&credentials.api_url);
        async move {
            let body = json!({
                "model": selected_model,
                "max_tokens": 256,
                "reasoning_effort": if local { Some("none") } else { None },
                "messages": [
                    { "role": "user", "content": "Reply with the single word PONG." }
                ]
            });
            let response = client
                .post(&url)
                .bearer_auth(api_key)
                .json(&body)
                .send()
                .await
                .map_err(|error| {
                    AppError::BobExecutionFailed(format!("Prédiction ICA impossible : {error}"))
                })?;
            let status = response.status();
            let raw: Value = response.json().await.map_err(|error| {
                AppError::BobExecutionFailed(format!(
                    "Réponse de prédiction ICA invalide : {error}"
                ))
            })?;
            Ok::<_, AppError>((status, raw))
        }
    };
    let (mut status, mut raw) = send_prediction(model.clone()).await?;
    if !status.is_success() && !model.contains('/') {
        let mut suggestions = qualified_model_variants(&models, &model);
        suggestions.extend(ambiguous_model_suggestions(&raw, &model));
        suggestions.sort();
        suggestions.dedup();
        if let Some(qualified) = suggestions.first().cloned() {
            let retried = send_prediction(qualified.clone()).await?;
            status = retried.0;
            raw = retried.1;
            if status.is_success() {
                model = qualified;
                models.extend(suggestions);
            }
        }
    }
    if !status.is_success() {
        return Err(error_from_body(status, &raw));
    }
    let sample = raw
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if sample.is_none() {
        return Err(AppError::BobExecutionFailed(
            "Le modèle a répondu sans texte assistant ; le test de prédiction n’est pas validé."
                .into(),
        ));
    }
    if custom_alias || !models.iter().any(|item| item == &model) {
        models.push(model.clone());
    }
    models.sort();
    models.dedup();
    Ok(IcaPredictionResult {
        ok: true,
        message: format!(
            "Prédiction réussie avec {model} ({} modèles).",
            models.len()
        ),
        models,
        default_model: Some(model.clone()),
        sample,
        verified_url: credentials.api_url,
        model_windows,
        usage: extract_token_usage(&raw),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_omlx_nonetype_config_session_race() {
        let err = AppError::Unknown(
            "'NoneType' object has no attribute 'config'".into(),
        );
        assert!(is_omlx_session_race_error(&err));
        assert!(!is_omlx_session_race_error(&AppError::Unknown(
            "connection refused".into(),
        )));
    }

    #[test]
    fn normalizes_base_url_and_strips_endpoint_suffixes() {
        assert_eq!(
            normalize_base_url("https://api.nextgen-beta.ica.ibm.com/ica/v1/"),
            DEFAULT_ICA_API_URL
        );
        assert_eq!(
            normalize_base_url("https://api.nextgen-beta.ica.ibm.com/ica/v1/chat/completions"),
            DEFAULT_ICA_API_URL
        );
        assert_eq!(
            normalize_base_url("https://api.servicesessentials.ibm.com/v1/chat/completions"),
            DEFAULT_ICA_API_URL
        );
        assert_eq!(normalize_base_url("   "), DEFAULT_ICA_API_URL);
    }

    #[test]
    fn migrates_services_essentials_profile_models_and_key_from_custom() {
        let root = tempfile::tempdir().expect("vault");
        crate::services::keychain::init_secret_vault(root.path());
        let db = Database::new_in_memory().expect("database");
        db.run_migrations().expect("migrations");
        let settings = SettingsService::new();
        settings
            .update_key(
                &db,
                "ica_api_url",
                &serde_json::to_string(LEGACY_ICA_API_URL).unwrap(),
            )
            .unwrap();
        settings
            .update_key(&db, "ica_endpoint_kind", "\"ica\"")
            .unwrap();
        let profile = crate::models::settings::InferenceProfile {
            api_url: DEFAULT_ICA_API_URL.into(),
            default_model: "claude-sonnet-5".into(),
            reasoning_effort: "high".into(),
            known_models: vec!["claude-sonnet-5".into(), "gpt-5.6-terra".into()],
            verified_url: DEFAULT_ICA_API_URL.into(),
        };
        settings
            .update_key(
                &db,
                "ica_profiles",
                &serde_json::to_string(&BTreeMap::from([("custom", profile)])).unwrap(),
            )
            .unwrap();
        let vault = KeychainService::new();
        vault.set(SECRET_ICA_API, "retired-key").unwrap();
        vault.set(SECRET_CUSTOM_LLM_API, "current-key").unwrap();

        migrate_legacy_ica_configuration(&db).unwrap();

        let migrated = settings.get(&db).unwrap();
        assert_eq!(migrated.ica_endpoint_kind, "ica");
        assert_eq!(migrated.ica_api_url, DEFAULT_ICA_API_URL);
        assert_eq!(migrated.ica_default_model, "claude-sonnet-5");
        assert_eq!(migrated.ica_known_models.len(), 2);
        assert_eq!(migrated.ica_verified_url, DEFAULT_ICA_API_URL);
        assert!(!migrated.ica_profiles.contains_key("custom"));
        assert_eq!(
            vault.get(SECRET_ICA_API).unwrap().as_deref(),
            Some("current-key")
        );
        assert!(!vault.exists(SECRET_CUSTOM_LLM_API));
    }

    #[test]
    fn loopback_http_uses_explicit_ports_and_provider_scoped_credentials() {
        let local = "http://127.0.0.1:11434/v1";
        assert!(is_local_ollama_url(local));
        let credentials = resolve_credentials(local).unwrap();
        assert_eq!(credentials.api_key, "ollama-local");
        assert!(credentials_available(local));
        assert_eq!(infer_endpoint_kind(local), "ollama");
        assert_eq!(infer_endpoint_kind(DEFAULT_ICA_API_URL), "ica");
        assert_eq!(
            infer_endpoint_kind("https://models.example.com/v1"),
            "custom"
        );
        assert_eq!(credential_source(DEFAULT_ICA_API_URL).0, SECRET_ICA_API);
        assert_eq!(
            credential_source(DEFAULT_OPENAI_API_URL).0,
            SECRET_OPENAI_API
        );
        assert_eq!(
            credential_source(DEFAULT_ANTHROPIC_API_URL).0,
            SECRET_ANTHROPIC_API
        );
        assert_eq!(
            credential_source("https://models.example.com/v1").0,
            SECRET_CUSTOM_LLM_API
        );
        for unsafe_url in [
            "http://example.com/v1",
            "http://192.168.1.2:8000/v1",
            "http://localhost.example.com:8000/v1",
            "http://localhost/v1",
            "http://localhost:8000/admin",
            "http://127.0.0.1:11434/v1?x=1",
            "http://user:secret@127.0.0.1:11434/v1",
            "https://user:secret@example.com/v1",
        ] {
            assert!(validate_inference_url(unsafe_url).is_err(), "{unsafe_url}");
        }
        assert_eq!(
            validate_inference_url("https://models.example.com/v1/").unwrap(),
            "https://models.example.com/v1"
        );
        for local in ["http://127.0.0.1:8000/v1", "http://localhost:1234/v1", "http://[::1]:8000/v1"] {
            assert_eq!(validate_inference_url(local).unwrap(), local);
            assert!(!is_local_ollama_url(local));
            assert_eq!(credential_source(local).0, SECRET_CUSTOM_LLM_API);
        }
    }

    #[tokio::test]
    #[ignore = "Requires a running Ollama server with qwen3:0.6b installed"]
    async fn live_ollama_prediction_uses_the_same_agent_endpoint() {
        let result = run_prediction("http://127.0.0.1:11434/v1", None, "qwen3:0.6b")
            .await
            .expect("Ollama /v1/models and /v1/chat/completions should respond");
        assert!(result.ok);
        assert_eq!(result.default_model.as_deref(), Some("qwen3:0.6b"));
        assert!(result.sample.as_ref().is_some_and(|text| !text.is_empty()));
    }

    #[test]
    fn reasoning_effort_stays_in_low_medium_high() {
        assert_eq!(normalize_reasoning_effort("LOW"), "low");
        assert_eq!(normalize_reasoning_effort("high"), "high");
        assert_eq!(normalize_reasoning_effort("whatever"), "medium");
    }

    #[test]
    fn effort_scales_max_tokens_and_strips_nested_reasoning_object() {
        assert_eq!(max_tokens_for_effort("low"), 4096);
        assert_eq!(max_tokens_for_effort("medium"), 8192);
        assert_eq!(max_tokens_for_effort("high"), 16384);
        assert_eq!(max_tokens_for_effort("weird"), 8192);

        let mut body = json!({
            "model": "gpt-4o",
            "messages": [],
            "max_tokens": max_tokens_for_effort("high"),
            "reasoning": { "effort": "high" },
        });
        attach_reasoning_effort(&mut body, "high");
        assert_eq!(body["reasoning_effort"], "high");
        assert_eq!(body["max_tokens"], 16384);
        // Nested object must not be re-added by attach.
        strip_reasoning_fields(&mut body);
        assert!(body.get("reasoning_effort").is_none());
        assert!(body.get("reasoning").is_none());
        assert_eq!(body["max_tokens"], 16384);
    }

    #[test]
    fn completion_budget_respects_small_context_windows() {
        assert_eq!(completion_token_budget("llama3", "high", 8_192), 2_048);
        assert_eq!(completion_token_budget("gpt-4o", "high", 128_000), 16_384);
        assert_eq!(completion_token_budget("gpt-4o", "medium", 16_384), 4_096);
        assert_eq!(
            completion_token_budget("agy/gemini-pro-agent", "high", 1_048_576),
            32_768
        );
    }

    #[test]
    fn model_compatibility_selects_reasoning_and_token_fields() {
        assert_eq!(
            completion_token_parameter("openai/gpt-5.4"),
            "max_completion_tokens"
        );
        assert_eq!(
            completion_token_parameter("o3-mini"),
            "max_completion_tokens"
        );
        assert_eq!(
            completion_token_parameter("agy/gemini-pro-agent"),
            "max_tokens"
        );
        assert_eq!(
            completion_token_parameter("claude-sonnet-4-5"),
            "max_tokens"
        );
        assert_eq!(
            reasoning_effort_for_model("gpt-5.4", "https://api.openai.com/v1", "high"),
            Some("high")
        );
        assert_eq!(
            reasoning_effort_for_model(
                "agy/gemini-pro-agent",
                "https://models.example.com/v1",
                "high"
            ),
            Some("high")
        );
        assert_eq!(
            reasoning_effort_for_model("gpt-5.4", "http://127.0.0.1:11434/v1", "high"),
            None
        );
    }

    #[test]
    fn reasoning_unsupported_errors_are_detected() {
        assert!(is_reasoning_unsupported_error(
            &AppError::BobExecutionFailed(
                "Unrecognized request argument supplied: reasoning_effort".into()
            )
        ));
        assert!(is_reasoning_unsupported_error(
            &AppError::BobExecutionFailed("Unknown parameter: 'reasoning'".into())
        ));
        assert!(!is_reasoning_unsupported_error(
            &AppError::BobExecutionFailed("rate limit exceeded".into())
        ));
    }

    #[test]
    fn prefers_known_chat_models() {
        let models = vec![
            "ibm/granite-4-h-small".into(),
            "gpt-4o".into(),
            "claude-sonnet-4-5".into(),
        ];
        assert_eq!(
            preferred_default_model(&models, "gpt-4o").as_deref(),
            Some("gpt-4o")
        );
        assert_eq!(
            preferred_default_model(&models, "missing").as_deref(),
            Some("gpt-4o")
        );
    }

    #[test]
    fn custom_model_alias_is_tested_even_when_the_gateway_omits_it_from_models() {
        let models = vec!["gpt-5.6-terra".to_string()];
        assert_eq!(
            prediction_model(
                &models,
                "gpt-5.6-terra-cursor",
                "https://cerberus-api.ddns.net/v1"
            )
            .unwrap(),
            ("gpt-5.6-terra-cursor".into(), true)
        );
        assert_eq!(
            prediction_model(&models, "missing", DEFAULT_ICA_API_URL).unwrap(),
            ("gpt-5.6-terra".into(), false)
        );
        assert!(prediction_model(&models, "bad\nmodel", "https://example.com/v1").is_err());
    }

    #[test]
    fn ambiguous_bare_model_prefers_a_provider_qualified_variant() {
        let models = vec![
            "claude-opus-4-6".to_string(),
            "cw/claude-opus-4-6".to_string(),
            "cc/claude-opus-4-6".to_string(),
        ];
        assert_eq!(
            prediction_model(&models, "claude-opus-4-6", "https://router.example.com/v1").unwrap(),
            ("cc/claude-opus-4-6".into(), false)
        );
    }

    #[test]
    fn ambiguous_gateway_error_exposes_safe_qualified_suggestions() {
        let raw = json!({
            "error": {
                "message": "Ambiguous model 'claude-opus-4-6'. Use provider/model prefix (ex: cc/claude-opus-4-6 or cw/claude-opus-4-6)."
            }
        });
        assert_eq!(
            ambiguous_model_suggestions(&raw, "claude-opus-4-6"),
            vec!["cc/claude-opus-4-6", "cw/claude-opus-4-6"]
        );
        assert!(ambiguous_model_suggestions(&raw, "another-model").is_empty());
    }

    #[test]
    fn session_model_prefers_request_over_settings() {
        assert_eq!(
            resolve_session_model(Some("claude-sonnet-4-5"), "gpt-4o"),
            "claude-sonnet-4-5"
        );
        assert_eq!(
            resolve_session_model(Some("agy/gemini-pro-agent"), "dva/gemini-3-1-pro-high"),
            "agy/gemini-pro-agent"
        );
        assert_eq!(resolve_session_model(Some("  "), "gpt-4o"), "gpt-4o");
        assert_eq!(resolve_session_model(None, "gpt-4o"), "gpt-4o");
        assert_eq!(resolve_session_effort(Some("HIGH"), "low"), "high");
        assert_eq!(resolve_session_effort(None, "medium"), "medium");
    }

    #[test]
    fn ica_provider_is_detected_case_insensitively() {
        assert!(is_ica_provider("ICA"));
        assert!(!is_ica_provider("bob"));
    }

    #[test]
    fn agno_runtime_is_selected_for_all_endpoint_kinds_via_agent_provider() {
        // Endpoint kind (ica | ollama | custom) is orthogonal: Agno is chosen
        // solely by agent_provider=ica. Bob Shell stays agent_provider=bob.
        assert!(uses_agno_agent_runtime("ica"));
        assert!(uses_agno_agent_runtime("ICA"));
        assert!(!uses_agno_agent_runtime("bob"));
        assert!(!uses_agno_agent_runtime("ollama"));
        assert!(!uses_agno_agent_runtime("custom"));
    }

    #[test]
    fn ica_is_ready_only_with_saved_key_and_verified_url() {
        let url = DEFAULT_ICA_API_URL;
        assert!(!is_ready(false, url, url));
        assert!(!is_ready(true, url, ""));
        assert!(!is_ready(
            true,
            url,
            "https://api.nextgen-beta.ica.ibm.com/other"
        ));
        assert!(is_ready(
            true,
            "https://api.nextgen-beta.ica.ibm.com/ica/v1/",
            url
        ));
    }

    #[test]
    fn parses_model_context_window_from_openai_compatible_payloads() {
        let item = json!({
            "id": "gpt-4o",
            "context_window": 128000
        });
        assert_eq!(parse_model_context_window(&item), Some(128_000));
        let nested = json!({
            "id": "claude-sonnet-4-5",
            "meta": { "context_length": 200000 }
        });
        assert_eq!(parse_model_context_window(&nested), Some(200_000));
        assert_eq!(guess_context_window("gemini-3.5-flash"), 1_048_576);
        assert_eq!(guess_context_window("claude-sonnet-4-5"), 200_000);
        assert_eq!(guess_context_window("gpt-4o"), 128_000);
    }

    #[test]
    fn extracts_chat_completion_token_usage() {
        let raw = json!({
            "usage": {
                "prompt_tokens": 1200,
                "completion_tokens": 80,
                "total_tokens": 1280
            }
        });
        let usage = extract_token_usage(&raw).expect("usage");
        assert_eq!(usage.prompt_tokens, 1200);
        assert_eq!(usage.completion_tokens, 80);
        assert_eq!(usage.total_tokens, 1280);
        assert!(extract_token_usage(&json!({ "choices": [] })).is_none());
    }

    #[test]
    fn prefers_catalog_context_window_over_guess() {
        let mut known = BTreeMap::new();
        known.insert("gpt-4o".into(), 256_000);
        assert_eq!(context_window_for("gpt-4o", &known), 256_000);
        assert_eq!(context_window_for("claude-sonnet-4-5", &known), 200_000);
    }

    #[test]
    fn extracts_assistant_text_from_string_or_parts() {
        assert_eq!(
            assistant_message_text(&json!({
                "choices": [{ "message": { "content": "  Plan budget  " } }]
            }))
            .as_deref(),
            Some("Plan budget")
        );
        assert_eq!(
            assistant_message_text(&json!({
                "choices": [{ "message": { "content": [
                    { "type": "text", "text": "Revue" },
                    { "type": "text", "text": " architecture" }
                ] } }]
            }))
            .as_deref(),
            Some("Revue architecture")
        );
        assert!(assistant_message_text(&json!({ "choices": [] })).is_none());
    }
}
