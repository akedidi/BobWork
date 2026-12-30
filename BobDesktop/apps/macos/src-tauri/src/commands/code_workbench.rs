use crate::{
    db::Database,
    error::{AppError, AppResult},
    services::{
        bob::BobService,
        checkpoints::{RestorePreview, RestoreResult, Store},
        code_review::{self, CodeReview, ReviewOptions},
    },
};
use tauri::{AppHandle, Emitter, Manager, State};

fn data(app: &AppHandle) -> AppResult<std::path::PathBuf> {
    app.path()
        .app_data_dir()
        .map_err(|e| AppError::Io(e.to_string()))
}
fn root(app: &AppHandle, db: &Database, cid: &str) -> AppResult<std::path::PathBuf> {
    code_review::workspace(&data(app)?, db, cid)?
        .canonicalize()
        .map_err(Into::into)
}
fn idle(bob: &BobService, cid: &str) -> AppResult<()> {
    if bob
        .sessions
        .lock()
        .unwrap()
        .values()
        .any(|s| s.conversation_id == cid)
    {
        return Err(AppError::PermissionDenied(
            "Arrêtez l’échange en cours avant de restaurer.".into(),
        ));
    }
    Ok(())
}
fn check_scope(
    db: &Database,
    cid: &str,
    message: &str,
    workspace: &std::path::Path,
) -> AppResult<()> {
    let saved:String=db.connection().query_row("SELECT workspace FROM bob_checkpoints WHERE conversation_id=?1 AND message_id=?2 AND active=1 ORDER BY seq LIMIT 1",rusqlite::params![cid,message],|r|r.get(0))?;
    if std::path::Path::new(&saved).canonicalize()? != workspace {
        return Err(AppError::PermissionDenied(
            "Le projet associé à la conversation a changé. Restauration arrêtée.".into(),
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn get_code_review_options(
    conversation_id: String,
    app: AppHandle,
    db: State<'_, Database>,
) -> AppResult<ReviewOptions> {
    let root = root(&app, &db, &conversation_id)?;
    tokio::task::spawn_blocking(move || code_review::options(&root))
        .await
        .map_err(|e| AppError::Unknown(e.to_string()))?
}
#[tauri::command]
pub async fn run_code_review(
    conversation_id: String,
    reference: String,
    include_uncommitted: bool,
    request_id: String,
    app: AppHandle,
    db: State<'_, Database>,
    bob: State<'_, BobService>,
) -> AppResult<CodeReview> {
    if request_id.is_empty() || request_id.len() > 100 {
        return Err(AppError::ValidationFailed(
            "Identifiant de revue invalide.".into(),
        ));
    }
    let root = root(&app, &db, &conversation_id)?;
    let prepared = tokio::task::spawn_blocking(move || {
        let _lease = crate::services::bob_protections::WorkspacePolicyLease::acquire(&root)?;
        code_review::prepare(&root, &reference, include_uncommitted)
    })
    .await
    .map_err(|e| AppError::Unknown(e.to_string()))??;
    let review = if prepared.review.files.is_empty() {
        prepared.review
    } else {
        let response = bob
            .review_code_prompt(&request_id, &prepared.prompt)
            .await?;
        code_review::finish(prepared.review, &response)?
    };
    db.connection().execute("INSERT INTO bob_code_reviews(id,conversation_id,data_json,created_at) VALUES (?1,?2,?3,?4)",rusqlite::params![review.id,conversation_id,serde_json::to_string(&review)?,chrono::Utc::now().to_rfc3339()])?;
    Ok(review)
}
#[tauri::command]
pub async fn get_restore_targets(
    conversation_id: String,
    app: AppHandle,
    db: State<'_, Database>,
) -> AppResult<Vec<String>> {
    Store::new(&data(&app)?, &conversation_id)?.targets(&db, &conversation_id)
}
#[tauri::command]
pub async fn preview_conversation_restore(
    conversation_id: String,
    message_id: String,
    app: AppHandle,
    db: State<'_, Database>,
    bob: State<'_, BobService>,
) -> AppResult<RestorePreview> {
    idle(&bob, &conversation_id)?;
    let root = root(&app, &db, &conversation_id)?;
    let _lease = crate::services::bob_protections::WorkspacePolicyLease::acquire(&root)?;
    check_scope(&db, &conversation_id, &message_id, &root)?;
    Store::new(&data(&app)?, &conversation_id)?.preview(&db, &conversation_id, &message_id)
}
#[tauri::command]
pub async fn apply_conversation_restore(
    conversation_id: String,
    plan_id: String,
    app: AppHandle,
    db: State<'_, Database>,
    bob: State<'_, BobService>,
) -> AppResult<RestoreResult> {
    idle(&bob, &conversation_id)?;
    let root = root(&app, &db, &conversation_id)?;
    let _lease = crate::services::bob_protections::WorkspacePolicyLease::acquire(&root)?;
    let store = Store::new(&data(&app)?, &conversation_id)?;
    let plan = store.prepare_apply(&db, &conversation_id, &plan_id)?;
    check_scope(&db, &conversation_id, &plan.preview.message_id, &root)?;
    let approvals = {
        let connection = db.connection();
        let mut s=connection.prepare("SELECT a.id FROM approvals a JOIN tasks t ON t.id=a.task_id WHERE t.conversation_id=?1 AND a.decision='pending'")?;
        let ids = s
            .query_map([&conversation_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        ids
    };
    let result = store.apply_prepared(&db, &conversation_id, &plan_id)?;
    bob.discard_restored_conversation(&conversation_id, &db);
    for id in approvals {
        let _ = app.emit(
            "approval-resolved",
            serde_json::json!({"id":id,"decision":"denied"}),
        );
    }
    let _ = app.emit("conversation-messages-changed", &conversation_id);
    let _ = app.emit("conversation-updated", &conversation_id);
    Ok(result)
}
