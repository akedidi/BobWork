use crate::db::Database;
use crate::error::AppError;
use crate::models::settings::AppSettings;
use crate::services::bob::BobService;
use crate::services::chrome_mcp::ChromeMcpService;
use crate::services::computer_use_mcp::ComputerUseMcpService;
use crate::services::map_mcp::MapMcpService;
use crate::services::remote_control::RemoteControlService;
use crate::services::settings::SettingsService;
use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt;

#[tauri::command]
pub async fn get_settings(db: State<'_, Database>) -> Result<AppSettings, AppError> {
    let mut settings = SettingsService::new().get(&db)?;
    settings.ica_profiles.insert(
        settings.ica_endpoint_kind.clone(),
        settings.active_inference_profile(),
    );
    Ok(settings)
}

#[tauri::command]
pub async fn update_settings(
    mut settings: AppSettings,
    db: State<'_, Database>,
    app_handle: AppHandle,
    bob: State<'_, BobService>,
    remote_control: State<'_, RemoteControlService>,
) -> Result<(), AppError> {
    settings.ica_endpoint_kind =
        crate::services::ica::normalize_endpoint_kind(&settings.ica_endpoint_kind);
    if settings.ica_endpoint_kind == "ollama" {
        settings.ica_api_url = "http://127.0.0.1:11434/v1".into();
    } else if !settings.ica_api_url.trim().is_empty() {
        // Empty URL is valid while editing Custom → Other. Do not treat
        // normalize_base_url("") (which falls back to ICA) as a kind switch.
        if let Ok(normalized) = crate::services::ica::validate_inference_url(&settings.ica_api_url)
        {
            settings.ica_api_url = normalized;
            let inferred = crate::services::ica::infer_endpoint_kind(&settings.ica_api_url);
            // Keep an explicit Custom selection even when the URL matches a
            // known host later classified as custom anyway.
            if settings.ica_endpoint_kind != "custom" || inferred == "custom" {
                settings.ica_endpoint_kind = inferred;
            }
        }
    }
    let previous = SettingsService::new().get(&db)?;
    // Keep independently verified ICA / Ollama / Custom profiles. A partial
    // client save must not wipe the other sources from the composer menu.
    let mut profiles = previous.ica_profiles.clone();
    if previous.ica_endpoint_kind != settings.ica_endpoint_kind {
        profiles.insert(
            previous.ica_endpoint_kind.clone(),
            previous.active_inference_profile(),
        );
    }
    for (kind, profile) in std::mem::take(&mut settings.ica_profiles) {
        profiles.insert(kind, profile);
    }
    profiles.insert(
        settings.ica_endpoint_kind.clone(),
        settings.active_inference_profile(),
    );
    // Drop accidental custom:openai / custom:anthropic / custom:other keys —
    // Custom is a single exclusive slot (OpenAI XOR Anthropic XOR Other).
    profiles.retain(|key, _| !key.starts_with("custom:"));
    settings.ica_profiles = profiles;
    if previous.launch_at_login != settings.launch_at_login {
        let autostart = app_handle.autolaunch();
        let result = if settings.launch_at_login {
            autostart.enable()
        } else {
            autostart.disable()
        };
        result.map_err(|error| {
            AppError::Io(format!(
                "Impossible de modifier le lancement automatique : {}",
                error
            ))
        })?;
    }
    if previous.menu_bar_enabled != settings.menu_bar_enabled {
        if let Some(tray) = app_handle.tray_by_id("main") {
            tray.set_visible(settings.menu_bar_enabled)
                .map_err(|error| {
                    AppError::Io(format!(
                        "Impossible de modifier l’icône de barre des menus : {}",
                        error
                    ))
                })?;
        }
    }
    SettingsService::new().update_all(&db, &settings)?;
    MapMcpService.sync_location(
        settings.location_enabled,
        settings.current_latitude,
        settings.current_longitude,
        settings.current_location_updated_at.as_deref(),
    )?;
    let previous_remote_runtime = previous.remote_control_enabled || previous.mcp_gateway_enabled;
    let next_remote_runtime = settings.remote_control_enabled || settings.mcp_gateway_enabled;
    if previous_remote_runtime != next_remote_runtime {
        if next_remote_runtime {
            remote_control.start(app_handle.clone()).await?;
        } else {
            remote_control.stop(&app_handle);
        }
    }
    if previous.chrome_control_enabled != settings.chrome_control_enabled {
        if let Some(bob_path) = bob.get_binary_path() {
            ChromeMcpService::new().sync(&bob_path, settings.chrome_control_enabled)?;
        }
        // Do not prompt Automation here — status stays silent until the user
        // clicks « Demander Automatisation » in Access & permissions.
    }
    if previous.computer_use_enabled != settings.computer_use_enabled {
        if let Some(bob_path) = bob.get_binary_path() {
            ComputerUseMcpService::new().sync(&bob_path, settings.computer_use_enabled)?;
        }
        // Do not prompt Accessibility here — request only via explicit UI buttons.
    }
    let _ = app_handle.emit(
        "settings-updated",
        json!({
            "agentProvider": settings.agent_provider,
            "icaEndpointKind": settings.ica_endpoint_kind,
            "icaDefaultModel": settings.ica_default_model,
            "icaReasoningEffort": settings.ica_reasoning_effort,
        }),
    );
    Ok(())
}
