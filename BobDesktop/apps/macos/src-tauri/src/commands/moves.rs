use crate::{
    db::Database,
    error::AppError,
    services::moves::{self, MoveGoal, MoveGoalInput, MovesService, MovesSettings, MovesSnapshot},
};
use tauri::{Emitter, State};

#[tauri::command]
pub async fn get_moves(db: State<'_, Database>) -> Result<MovesSnapshot, AppError> {
    MovesService::snapshot(&db)
}

#[tauri::command]
pub async fn save_moves_settings(
    input: MovesSettings,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<MovesSettings, AppError> {
    let value = MovesService::save_settings(&db, input)?;
    let _ = app.emit("moves-updated", ());
    let _ = app.emit("moves-context-changed", ());
    Ok(value)
}

#[tauri::command]
pub async fn save_move_goal(
    id: Option<String>,
    input: MoveGoalInput,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<MoveGoal, AppError> {
    let value = MovesService::save_goal(&db, id, input)?;
    let _ = app.emit("moves-updated", ());
    let _ = app.emit("moves-context-changed", ());
    Ok(value)
}

#[tauri::command]
pub async fn delete_move_goal(
    id: String,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<(), AppError> {
    MovesService::delete_goal(&db, &id)?;
    let _ = app.emit("moves-updated", ());
    Ok(())
}

#[tauri::command]
pub async fn review_move(
    id: String,
    action: String,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<(), AppError> {
    MovesService::review(&db, &id, &action)?;
    let _ = app.emit("moves-updated", ());
    let _ = app.emit("moves-context-changed", ());
    Ok(())
}

#[tauri::command]
pub async fn scan_moves(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    moves::scan(&app, true).await
}

#[tauri::command]
pub async fn start_move(id: String, app: tauri::AppHandle) -> Result<String, AppError> {
    moves::execute_move(&app, &id, false).await
}

#[tauri::command]
pub async fn ensure_moves_chat(db: State<'_, Database>) -> Result<moves::chat::Agent, AppError> {
    moves::chat::ensure_primary(&db)
}
