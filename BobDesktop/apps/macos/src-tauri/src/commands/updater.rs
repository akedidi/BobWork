use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::error::AppError;
use crate::services::bob::BobService;

/// Default updater manifest published by Bob Work releases on GitHub Enterprise.
#[cfg(test)]
pub const DEFAULT_UPDATER_ENDPOINT: &str =
    "https://github.ibm.com/AKedidi/BobWork/releases/latest/download/latest.json";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub available: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateDownloadProgress {
    downloaded: u64,
    total: Option<u64>,
}

fn updater_error(error: impl std::fmt::Display) -> AppError {
    AppError::Unknown(format!("Mise à jour indisponible : {error}"))
}

fn append_smoke_event(path: &std::path::Path, value: serde_json::Value) {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{value}");
    }
}

fn env_token(names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        std::env::var(name)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    })
}

fn gh_enterprise_token() -> Option<String> {
    let output = Command::new("gh")
        .args(["auth", "token", "--hostname", "github.ibm.com"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Resolve a token that can read private GHES release assets for BobWork.
fn resolve_updater_token(app: &AppHandle) -> Option<String> {
    if let Some(token) = env_token(&["BOBWORK_UPDATER_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"]) {
        return Some(token);
    }
    if let Some(bob) = app.try_state::<BobService>() {
        if let Some(token) = bob.integration_access_token("github") {
            let value = token.trim().to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    gh_enterprise_token()
}

fn build_updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, AppError> {
    let mut builder = app.updater_builder();
    let endpoints = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|config| config.get("endpoints"))
        .and_then(serde_json::Value::as_array);
    let token = endpoints
        .filter(|urls| {
            !urls.is_empty()
                && urls.iter().all(|url| {
                    url.as_str()
                        .and_then(|value| url::Url::parse(value).ok())
                        .is_some_and(|parsed| {
                            parsed.scheme() == "https"
                                && parsed.host_str() == Some("github.ibm.com")
                                && parsed.port().is_none()
                        })
                })
        })
        .and_then(|_| resolve_updater_token(app));
    if let Some(token) = token {
        // Only private GitHub IBM requests need credentials.
        builder = builder
            .header("Authorization", format!("Bearer {token}"))
            .map_err(updater_error)?
            .header("Accept", "application/octet-stream")
            .map_err(updater_error)?;
    }
    // Keep request timeouts bounded so Settings does not hang on GHES outages.
    builder = builder.timeout(Duration::from_secs(30));
    builder.build().map_err(updater_error)
}

/// Release-only smoke hook used by the macOS updater certification workflow.
/// It remains inert unless both explicit environment variables are present.
pub fn start_updater_smoke_if_requested(app: AppHandle) {
    if std::env::var("BOB_WORK_UPDATER_SMOKE").as_deref() != Ok("1") {
        return;
    }
    let Some(marker_path) =
        std::env::var_os("BOB_WORK_UPDATER_SMOKE_FILE").map(std::path::PathBuf::from)
    else {
        return;
    };
    let expected = std::env::var("BOB_WORK_UPDATER_EXPECTED_VERSION").ok();
    tauri::async_runtime::spawn(async move {
        let current = app.package_info().version.to_string();
        let result = async {
            let updater = build_updater(&app)?;
            let Some(update) = updater.check().await.map_err(updater_error)? else {
                append_smoke_event(
                    &marker_path,
                    serde_json::json!({ "status": "current", "version": current }),
                );
                return Ok::<bool, AppError>(false);
            };
            if expected
                .as_deref()
                .is_some_and(|version| version != update.version)
            {
                return Err(AppError::ValidationFailed(format!(
                    "Expected updater version {}, received {}",
                    expected.as_deref().unwrap_or_default(),
                    update.version
                )));
            }
            let target = update.version.clone();
            append_smoke_event(
                &marker_path,
                serde_json::json!({ "status": "detected", "from": current, "to": target }),
            );
            update
                .download_and_install(|_, _| {}, || {})
                .await
                .map_err(updater_error)?;
            append_smoke_event(
                &marker_path,
                serde_json::json!({ "status": "installed", "version": target }),
            );
            Ok(true)
        }
        .await;

        match result {
            Ok(true) => app.restart(),
            Ok(false) => {}
            Err(error) => append_smoke_event(
                &marker_path,
                serde_json::json!({ "status": "error", "message": error.to_string() }),
            ),
        }
    });
}

#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<UpdateCheckResult, AppError> {
    let current_version = app.package_info().version.to_string();
    let updater = build_updater(&app)?;
    let update = updater.check().await.map_err(updater_error)?;

    Ok(match update {
        Some(update) => UpdateCheckResult {
            current_version,
            available: true,
            version: Some(update.version),
            notes: update.body,
            published_at: update.date.map(|date| date.to_string()),
        },
        None => UpdateCheckResult {
            current_version,
            available: false,
            version: None,
            notes: None,
            published_at: None,
        },
    })
}

#[tauri::command]
pub async fn install_available_update(app: AppHandle) -> Result<(), AppError> {
    let updater = build_updater(&app)?;
    let Some(update) = updater.check().await.map_err(updater_error)? else {
        return Err(AppError::ValidationFailed(
            "Aucune mise à jour n’est disponible.".into(),
        ));
    };

    let mut downloaded = 0_u64;
    let progress_app = app.clone();
    let finished_app = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                downloaded = downloaded.saturating_add(chunk as u64);
                let _ = progress_app.emit(
                    "app-update-progress",
                    UpdateDownloadProgress { downloaded, total },
                );
            },
            move || {
                let _ = finished_app.emit("app-update-downloaded", ());
            },
        )
        .await
        .map_err(updater_error)?;

    app.restart()
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_UPDATER_ENDPOINT;

    #[test]
    fn default_endpoint_targets_bobwork_ghes_releases() {
        assert!(DEFAULT_UPDATER_ENDPOINT.starts_with("https://github.ibm.com/"));
        assert!(DEFAULT_UPDATER_ENDPOINT.ends_with("/BobWork/releases/latest/download/latest.json"));
    }
}
