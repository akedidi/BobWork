//! Private local transport used by the bundled skill on Bob Shell. Grants
//! are per session, never written to disk, and enforce mode/permission scope.
use crate::services::bob::BobRunOptions;
use crate::services::watchers::WatcherService;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};

struct Grant {
    session: String,
    conversation: String,
    read: bool,
    write: bool,
    until: Instant,
}
pub struct WatcherBridge {
    url: OnceLock<String>,
    socket: OnceLock<std::path::PathBuf>,
    directory: Mutex<Option<tempfile::TempDir>>,
    grants: Mutex<HashMap<String, Grant>>,
}
impl Default for WatcherBridge {
    fn default() -> Self {
        Self {
            url: OnceLock::new(),
            socket: OnceLock::new(),
            directory: Mutex::new(None),
            grants: Mutex::new(HashMap::new()),
        }
    }
}
impl WatcherBridge {
    pub fn env(
        &self,
        session: &str,
        conversation: &str,
        mode: &str,
        options: &BobRunOptions,
    ) -> HashMap<String, String> {
        let Some(url) = self.url.get() else {
            return HashMap::new();
        };
        let allowed = |group: &str| {
            !options.enforce_composer_permissions
                || (options.task_approval.auto_approval_enabled
                    && options
                        .task_approval
                        .allowed_permissions
                        .iter()
                        .any(|p| p == group))
        };
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let mut grants = self.grants.lock().unwrap();
        grants.retain(|_, g| g.until > Instant::now());
        grants.insert(
            token.clone(),
            Grant {
                session: session.into(),
                conversation: conversation.into(),
                read: allowed("read"),
                write: allowed("edit")
                    && crate::services::bob::mode_allows_execution(mode)
                    && !conversation.starts_with("watcher-"),
                until: Instant::now() + Duration::from_secs(86400),
            },
        );
        let mut environment = HashMap::from([
            ("BOB_WORK_WATCHERS_URL".into(), url.clone()),
            ("BOB_WORK_WATCHERS_TOKEN".into(), token),
        ]);
        if conversation.starts_with("moves-chat-") {
            environment.insert(
                "BOB_WORK_MOVES_URL".into(),
                url.trim_end_matches("/watchers").to_string() + "/moves",
            );
        }
        if let Some(socket) = self.socket.get() {
            environment.insert(
                "BOB_WORK_WATCHERS_SOCKET".into(),
                socket.to_string_lossy().into_owned(),
            );
        }
        environment
    }
    pub fn socket_path(&self) -> Option<std::path::PathBuf> {
        self.socket.get().cloned()
    }
    pub fn revoke(&self, session: &str) {
        self.grants
            .lock()
            .unwrap()
            .retain(|_, g| g.session != session);
    }
    fn access(&self, token: &str) -> Option<(bool, bool)> {
        self.grants
            .lock()
            .unwrap()
            .get(token)
            .filter(|g| g.until > Instant::now())
            .map(|g| (g.read, g.write))
    }
}
pub fn start(app: tauri::AppHandle) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        // A private Unix socket is remounted by the existing terminal sandbox;
        // localhost TCP stays blocked and session grants still scope every call.
        let directory = tempfile::Builder::new()
            .prefix("bob-watchers-")
            .tempdir_in("/tmp")?;
        let socket = directory.path().canonicalize()?.join("service.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket)?;
        listener.set_nonblocking(true)?;
        let bridge = app.state::<WatcherBridge>();
        let _ = bridge.socket.set(socket);
        let _ = bridge.url.set("http://127.0.0.1/watchers".into());
        *bridge.directory.lock().unwrap() = Some(directory);
        drop(bridge);
        tauri::async_runtime::spawn(async move {
            match tokio::net::UnixListener::from_std(listener) {
                Ok(listener) => {
                    if let Err(e) = axum::serve(listener, router(app)).await {
                        tracing::error!("Watcher bridge: {e}");
                    }
                }
                Err(e) => tracing::error!("Watcher bridge: {e}"),
            }
        });
    }
    #[cfg(not(unix))]
    {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let _ = app.state::<WatcherBridge>().url.set(format!(
            "http://127.0.0.1:{}/watchers",
            listener.local_addr()?.port()
        ));
        tauri::async_runtime::spawn(async move {
            match tokio::net::TcpListener::from_std(listener) {
                Ok(listener) => {
                    if let Err(e) = axum::serve(listener, router(app)).await {
                        tracing::error!("Watcher bridge: {e}");
                    }
                }
                Err(e) => tracing::error!("Watcher bridge: {e}"),
            }
        });
    }
    Ok(())
}
fn router(app: tauri::AppHandle) -> Router {
    Router::new()
        .route("/watchers", post(call))
        .route("/moves", post(call_moves))
        .layer(tower_http::limit::RequestBodyLimitLayer::new(65536))
        .with_state(app)
}
async fn call(
    State(app): State<tauri::AppHandle>,
    headers: HeaderMap,
    Json(args): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let token = headers
        .get("authorization")
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("");
    let (read, write) = app.state::<WatcherBridge>().access(token).ok_or((
        StatusCode::UNAUTHORIZED,
        Json(json!({"error":"Session watcher indisponible ou expirée"})),
    ))?;
    if !read {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Permission Read requise"})),
        ));
    }
    let result = WatcherService::manage(&app.state::<crate::db::Database>(), &args, write)
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":e.to_string()})),
            )
        })?;
    let _ = app.emit("watchers-updated", ());
    Ok(Json(result))
}
async fn call_moves(
    State(app): State<tauri::AppHandle>,
    headers: HeaderMap,
    Json(args): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("");
    let (conversation, can_read) = app
        .state::<WatcherBridge>()
        .grants
        .lock()
        .unwrap()
        .get(token)
        .filter(|g| g.until > Instant::now())
        .map(|g| (g.conversation.clone(), g.read))
        .ok_or((
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Expired Bot session"})),
        ))?;
    if !can_read && args.get("action").and_then(Value::as_str) == Some("watch_file") {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Read permission is required to watch a source"})),
        ));
    }
    let value = crate::services::moves::chat::manage(
        &app.state::<crate::db::Database>(),
        &conversation,
        &args,
    )
    .map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":e.to_string()})),
        )
    })?;
    if value.get("created").and_then(Value::as_bool)==Some(true) {
        if let Some(cid)=value.pointer("/agent/conversationId").and_then(Value::as_str) {
            let _=app.emit("conversation-updated",cid);
        }
    }
    let _ = app.emit("moves-context-changed", ());
    let _ = app.emit("moves-updated", ());
    Ok(Json(value))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grants_enforce_modes_permissions_and_revoke() {
        let bridge = WatcherBridge::default();
        bridge
            .url
            .set("http://127.0.0.1:1/watchers".into())
            .unwrap();
        let mut options = BobRunOptions::default();
        options.enforce_composer_permissions = true;
        options.task_approval.auto_approval_enabled = true;
        options.task_approval.allowed_permissions = vec!["read".into(), "edit".into()];
        for mode in ["ask", "plan", "orchestrator"] {
            let env = bridge.env(mode, "chat", mode, &options);
            let token = &env["BOB_WORK_WATCHERS_TOKEN"];
            assert_eq!(bridge.access(token), Some((true, mode == "orchestrator")));
            bridge.revoke(mode);
            assert!(bridge.access(token).is_none());
        }
        let env = bridge.env("automatic", "watcher-run", "orchestrator", &options);
        assert_eq!(
            bridge.access(&env["BOB_WORK_WATCHERS_TOKEN"]),
            Some((true, false))
        );
    }
}
