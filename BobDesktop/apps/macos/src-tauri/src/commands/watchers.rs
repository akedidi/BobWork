use crate::{
    db::Database,
    error::AppError,
    services::watchers::{Watcher, WatcherInput, WatcherRun, WatcherService, WatcherStatus},
};
use tauri::{Emitter, State};
#[tauri::command]
pub async fn get_watchers(db: State<'_, Database>) -> Result<Vec<Watcher>, AppError> {
    WatcherService::list(&db)
}
#[tauri::command]
pub async fn get_watcher_status() -> WatcherStatus {
    WatcherService::status()
}
#[tauri::command]
pub async fn create_watcher(
    input: WatcherInput,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<Watcher, AppError> {
    let w = WatcherService::create(&db, input)?;
    let _ = app.emit("watchers-updated", &w.id);
    Ok(w)
}
#[tauri::command]
pub async fn duplicate_watcher(
    id: String,
    name: String,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<Watcher, AppError> {
    let w = WatcherService::duplicate(&db, &id, name)?;
    let _ = app.emit("watchers-updated", &w.id);
    Ok(w)
}
#[tauri::command]
pub async fn update_watcher(
    id: String,
    input: WatcherInput,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<Watcher, AppError> {
    let w = WatcherService::update(&db, &id, input)?;
    let _ = app.emit("watchers-updated", &id);
    Ok(w)
}
#[tauri::command]
pub async fn set_watcher_state(
    id: String,
    state: String,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<Watcher, AppError> {
    let w = WatcherService::set_state(&db, &id, &state)?;
    let _ = app.emit("watchers-updated", &id);
    Ok(w)
}
#[tauri::command]
pub async fn delete_watcher(
    id: String,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<(), AppError> {
    WatcherService::delete(&db, &id)?;
    let _ = app.emit("watchers-updated", &id);
    Ok(())
}
#[tauri::command]
pub async fn get_watcher_runs(
    id: String,
    db: State<'_, Database>,
) -> Result<Vec<WatcherRun>, AppError> {
    WatcherService::reconcile(&db, false)?;
    WatcherService::runs(&db, &id)
}
#[tauri::command]
pub async fn test_watcher(
    id: String,
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<String, AppError> {
    let run = WatcherService::test(&db, &id)?;
    let _ = app.emit("watchers-updated", &id);
    Ok(run)
}
