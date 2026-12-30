use crate::db::Database;
use crate::error::AppError;
use crate::services::ica::{self, IcaPredictionResult, IcaStatus, IcaUsageSnapshot};
use crate::services::settings::SettingsService;
use tauri::State;

#[tauri::command]
pub async fn get_ica_status(
    kind: Option<String>,
    db: State<'_, Database>,
) -> Result<IcaStatus, AppError> {
    let settings = SettingsService::new().get(&db)?;
    let selected =
        ica::normalize_endpoint_kind(kind.as_deref().unwrap_or(&settings.ica_endpoint_kind));
    let profile = settings.inference_profile(&selected);
    let api_url = if profile.api_url.trim().is_empty() {
        String::new()
    } else {
        ica::normalize_base_url(&profile.api_url)
    };
    let key_present = !api_url.is_empty() && ica::credentials_available(&api_url);
    Ok(IcaStatus {
        ready: !api_url.is_empty() && ica::is_ready(key_present, &api_url, &profile.verified_url),
        key_present,
        api_url,
        default_model: profile.default_model,
        reasoning_effort: ica::normalize_reasoning_effort(&profile.reasoning_effort).to_string(),
        models: profile.known_models,
        verified_url: profile.verified_url,
        model_windows: ica::load_model_windows(&db),
    })
}

#[tauri::command]
pub async fn get_ica_usage(db: State<'_, Database>) -> Result<IcaUsageSnapshot, AppError> {
    Ok(ica::load_usage(&db))
}

#[tauri::command]
pub async fn list_ica_models(db: State<'_, Database>) -> Result<Vec<String>, AppError> {
    let settings = SettingsService::new().get(&db)?;
    let credentials = ica::resolve_credentials(&settings.ica_api_url)?;
    ica::refresh_model_catalog(&db, &credentials).await
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestIcaPredictionInput {
    pub api_url: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
}

#[tauri::command]
pub async fn test_ica_prediction(
    input: Option<TestIcaPredictionInput>,
    db: State<'_, Database>,
) -> Result<IcaPredictionResult, AppError> {
    let settings = SettingsService::new().get(&db)?;
    let input = input.unwrap_or(TestIcaPredictionInput {
        api_url: None,
        api_key: None,
        model: None,
    });
    let api_url = input
        .api_url
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&settings.ica_api_url)
        .to_string();
    let preferred_model = input
        .model
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&settings.ica_default_model)
        .to_string();
    let result = ica::run_prediction(&api_url, input.api_key.as_deref(), &preferred_model).await?;

    let mut next = settings;
    next.ica_api_url = ica::validate_inference_url(&api_url)?;
    next.ica_endpoint_kind = ica::infer_endpoint_kind(&next.ica_api_url);
    next.ica_verified_url = result.verified_url.clone();
    next.ica_known_models = result.models.clone();
    if let Some(model) = result.default_model.clone() {
        // The prediction probe may resolve an ambiguous bare alias to the
        // provider-qualified model accepted by the gateway.
        next.ica_default_model = model;
    }
    next.ica_profiles.insert(
        next.ica_endpoint_kind.clone(),
        next.active_inference_profile(),
    );
    SettingsService::new().update_all(&db, &next)?;
    if !result.model_windows.is_empty() {
        let mut windows = ica::load_model_windows(&db);
        windows.extend(result.model_windows.clone());
        ica::save_model_windows(&db, &windows);
    }
    if let (Some(model), Some(delta)) = (result.default_model.as_deref(), result.usage.as_ref()) {
        ica::record_usage(&db, model, delta);
    }
    Ok(result)
}
