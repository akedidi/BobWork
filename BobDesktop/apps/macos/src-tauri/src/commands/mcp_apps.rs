use crate::{db::Database, error::AppError, services::mcp_apps::McpAppsService};
use serde_json::Value;
use tauri::{Manager, State};

#[tauri::command]
pub async fn open_mcp_app(id: String, app: tauri::AppHandle) -> Result<Value, AppError> {
    app.state::<McpAppsService>()
        .open(&app.state::<Database>(), &id)
        .await
}

#[tauri::command]
pub async fn call_mcp_app(
    id: String,
    token: String,
    method: String,
    params: Value,
    approval_id: Option<String>,
    app: tauri::AppHandle,
) -> Result<Value, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<McpAppsService>().call_with_approval(
            &app.state::<Database>(),
            &id,
            &token,
            &method,
            &params,
            approval_id.as_deref(),
        )
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[tauri::command]
pub fn close_mcp_app(token: String, service: State<'_, McpAppsService>) {
    service.close(&token);
}

#[tauri::command]
pub async fn prepare_mcp_app_call(
    id: String,
    token: String,
    method: String,
    params: Value,
    app: tauri::AppHandle,
) -> Result<Value, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<McpAppsService>().prepare(
            &app.state::<Database>(),
            &id,
            &token,
            &method,
            &params,
        )
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))?
}
#[tauri::command]
pub fn cancel_mcp_app_call(approval_id: String, service: State<'_, McpAppsService>) {
    service.cancel_call(&approval_id);
}
