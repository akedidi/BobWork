use crate::error::AppError;
use crate::services::remote_control::{RemoteControlService, RemoteControlStatus};
use tauri::State;

#[tauri::command]
pub async fn get_remote_control_status(
    service: State<'_, RemoteControlService>,
) -> Result<RemoteControlStatus, AppError> {
    Ok(service.status())
}

#[tauri::command]
pub async fn restart_remote_control(
    app_handle: tauri::AppHandle,
    service: State<'_, RemoteControlService>,
) -> Result<RemoteControlStatus, AppError> {
    service.restart(app_handle).await?;
    Ok(service
        .wait_until_link_or_error(std::time::Duration::from_secs(45))
        .await)
}

#[tauri::command]
pub async fn get_telegram_remote_status(
    app: tauri::AppHandle,
    service: State<'_, crate::services::telegram::TelegramService>,
) -> Result<crate::services::telegram::TelegramStatus, AppError> {
    service.status(&app)
}
#[tauri::command]
pub async fn save_telegram_remote_token(
    app: tauri::AppHandle,
    service: State<'_, crate::services::telegram::TelegramService>,
    token: String,
) -> Result<crate::services::telegram::TelegramStatus, AppError> {
    service.save_token(&app, token).await
}
#[tauri::command]
pub async fn set_telegram_remote_enabled(
    app: tauri::AppHandle,
    service: State<'_, crate::services::telegram::TelegramService>,
    enabled: bool,
) -> Result<crate::services::telegram::TelegramStatus, AppError> {
    service.set_enabled(&app, enabled).await
}
#[tauri::command]
pub async fn create_telegram_remote_pairing(
    app: tauri::AppHandle,
    service: State<'_, crate::services::telegram::TelegramService>,
) -> Result<serde_json::Value, AppError> {
    service.create_pairing(&app)
}
#[tauri::command]
pub async fn disconnect_telegram_remote(
    app: tauri::AppHandle,
    service: State<'_, crate::services::telegram::TelegramService>,
) -> Result<crate::services::telegram::TelegramStatus, AppError> {
    service.disconnect(&app)
}
#[tauri::command]
pub async fn set_telegram_remote_logo(
    app: tauri::AppHandle,
    service: State<'_, crate::services::telegram::TelegramService>,
) -> Result<(), AppError> {
    service.set_logo(&app).await
}
