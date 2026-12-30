use crate::{
    error::{AppError, AppResult},
    services::{
        bob::BobService,
        bob_auth::{self, ConnectionStatus},
    },
};
use tauri::{AppHandle, Emitter, State};
fn binary(bob: &BobService) -> AppResult<std::path::PathBuf> {
    bob.get_binary_path()
        .or_else(|| bob.detect().path)
        .map(Into::into)
        .ok_or_else(|| AppError::BobNotFound("Installez Bob Shell avant de connecter IBM.".into()))
}
fn idle(bob: &BobService) -> AppResult<()> {
    if !bob.sessions.lock().unwrap().is_empty() {
        return Err(AppError::PermissionDenied(
            "Arrêtez les échanges Bob en cours avant de changer la connexion IBM.".into(),
        ));
    }
    Ok(())
}
#[tauri::command]
pub async fn get_bob_connection_status(
    force: Option<bool>,
    bob: State<'_, BobService>,
) -> AppResult<ConnectionStatus> {
    bob_auth::connection_status(&binary(&bob)?, force.unwrap_or(false)).await
}
#[tauri::command]
pub async fn connect_bob_native(
    bob: State<'_, BobService>,
    app: AppHandle,
) -> AppResult<ConnectionStatus> {
    idle(&bob)?;
    let result = bob_auth::login(&binary(&bob)?).await;
    let _ = app.emit("bob-auth-changed", ());
    result
}
#[tauri::command]
pub async fn cancel_bob_native_login() {
    bob_auth::cancel();
}
#[tauri::command]
pub async fn disconnect_bob_native(
    bob: State<'_, BobService>,
    app: AppHandle,
) -> AppResult<String> {
    idle(&bob)?;
    let opened = bob_auth::open_logout(&binary(&bob)?).await?;
    let _ = app.emit("bob-auth-changed", ());
    Ok(if opened {
        "native_terminal_opened"
    } else {
        "native_session_inactive"
    }
    .into())
}
