mod controls;
mod live;
mod maps;
mod apps;
mod dot;
mod native;
mod parity;
mod presentation;
mod widgets;
use super::{auth, render, viz_raster, Pair, TelegramService};
use crate::{
    db::Database,
    error::{AppError, AppResult},
    services::artifact::ArtifactService,
};
use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use base64::Engine;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use tauri::Manager;
use tower::ServiceExt;

pub(super) struct TelegramApi {
    client: reqwest::Client,
    token: zeroize::Zeroizing<String>,
    #[cfg(test)]
    endpoint: Option<String>,
}
impl TelegramApi {
    pub fn new(token: String) -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(35))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            token: zeroize::Zeroizing::new(token),
            #[cfg(test)]
            endpoint: None,
        }
    }
    fn endpoint(&self, method: &str) -> String {
        #[cfg(test)]
        if let Some(root) = &self.endpoint {
            return format!("{root}/{method}");
        }
        format!(
            "https://api.telegram.org/bot{}/{method}",
            self.token.as_str()
        )
    }
    pub async fn call(&self, method: &str, body: Value) -> AppResult<Value> {
        let r = self
            .client
            .post(self.endpoint(method))
            .json(&body)
            .send()
            .await
            .map_err(|_| {
                AppError::Io("Telegram est inaccessible. Nouvelle tentative automatique.".into())
            })?;
        let status = r.status();
        let value: Value = r
            .json()
            .await
            .map_err(|_| AppError::Io("Réponse Telegram invalide.".into()))?;
        if !status.is_success() || value["ok"] != true {
            let msg=match status.as_u16(){401=>"Le jeton BotFather a été refusé.",409=>"Ce bot utilise déjà un webhook ou une autre connexion Telegram. Utilisez un bot dédié.",429=>"Limite Telegram atteinte. Réessayez dans un instant.",_=>"Telegram a refusé cette opération."};
            return Err(AppError::Io(msg.into()));
        }
        Ok(value["result"].clone())
    }
    async fn say(&self, chat: i64, text: &str, keyboard: Value) -> AppResult<()> {
        self.rich(chat, text, keyboard, vec![]).await
    }
    /// Prefer Telegram rich markdown when available; fall back to HTML chunks.
    async fn rich(
        &self,
        chat: i64,
        text: &str,
        keyboard: Value,
        _media: Vec<Value>,
    ) -> AppResult<()> {
        if text.encode_utf16().count() <= 32_000 {
            let mut body = json!({
                "chat_id": chat,
                "rich_message": { "markdown": text },
            });
            if !keyboard.is_null() {
                body["reply_markup"] = keyboard.clone();
            }
            if self.call("sendRichMessage", body).await.is_ok() {
                return Ok(());
            }
        }
        let chunks = render::rich_chunks(text);
        let last = chunks.len().saturating_sub(1);
        for (i, chunk) in chunks.into_iter().enumerate() {
            let mut body = json!({"chat_id":chat,"text":chunk,"parse_mode":"HTML","link_preview_options":{"is_disabled":true}});
            if i == last && !keyboard.is_null() {
                body["reply_markup"] = keyboard.clone();
            }
            self.call("sendMessage", body).await?;
        }
        Ok(())
    }
    pub(super) async fn set_profile_photo(&self, jpeg: &[u8]) -> AppResult<()> {
        let part = reqwest::multipart::Part::bytes(jpeg.to_vec())
            .file_name("bob-profile.jpg")
            .mime_str("image/jpeg")
            .map_err(|_| AppError::ValidationFailed("Photo de profil invalide.".into()))?;
        let photo = json!({"type":"static","photo":"attach://avatar"}).to_string();
        let form = reqwest::multipart::Form::new()
            .text("photo", photo)
            .part("avatar", part);
        let r = self
            .client
            .post(self.endpoint("setMyProfilePhoto"))
            .multipart(form)
            .send()
            .await
            .map_err(|_| AppError::Io("Telegram est inaccessible. Nouvelle tentative automatique.".into()))?;
        let status = r.status();
        let value: Value = r
            .json()
            .await
            .map_err(|_| AppError::Io("Réponse Telegram invalide.".into()))?;
        if !status.is_success() || value["ok"] != true {
            return Err(AppError::Io(
                "Telegram a refusé la photo de profil du bot.".into(),
            ));
        }
        Ok(())
    }
    async fn attachment(&self, file: &Value) -> AppResult<Value> {
        let id = file["file_id"].as_str().ok_or_else(auth::invalid)?;
        if file["file_size"].as_u64().unwrap_or(0) > 12 * 1024 * 1024 {
            return Err(AppError::ValidationFailed(
                "La pièce jointe dépasse 12 Mo.".into(),
            ));
        }
        let meta = self.call("getFile", json!({"file_id":id})).await?;
        if meta["file_size"].as_u64().unwrap_or(0) > 12 * 1024 * 1024 {
            return Err(AppError::ValidationFailed(
                "La pièce jointe dépasse 12 Mo.".into(),
            ));
        }
        let path = meta["file_path"]
            .as_str()
            .filter(|p| !p.contains("..") && !p.starts_with('/'))
            .ok_or_else(auth::invalid)?;
        let r = self
            .client
            .get(format!(
                "https://api.telegram.org/file/bot{}/{path}",
                self.token.as_str()
            ))
            .send()
            .await
            .map_err(|_| AppError::Io("Téléchargement Telegram impossible.".into()))?;
        if !r.status().is_success() {
            return Err(AppError::Io("Fichier Telegram indisponible.".into()));
        }
        if r.content_length().unwrap_or(0) > 12 * 1024 * 1024 {
            return Err(AppError::ValidationFailed(
                "Fichier trop volumineux.".into(),
            ));
        }
        let mut r = r;
        let mut bytes = Vec::new();
        while let Some(chunk) = r
            .chunk()
            .await
            .map_err(|_| AppError::Io("Lecture Telegram interrompue.".into()))?
        {
            if bytes.len() + chunk.len() > 12 * 1024 * 1024 {
                return Err(AppError::ValidationFailed(
                    "Fichier trop volumineux.".into(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        let name = file["file_name"]
            .as_str()
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or("piece-jointe"));
        let mime = file["mime_type"]
            .as_str()
            .filter(|m| !m.is_empty() && *m != "application/octet-stream")
            .map(str::to_owned)
            .unwrap_or_else(|| mime_from_name(name));
        Ok(json!({
            "name": name,
            "mimeType": mime,
            "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes)
        }))
    }
    async fn document(
        &self,
        chat: i64,
        bytes: Vec<u8>,
        title: &str,
        mime: &str,
        preview: bool,
    ) -> AppResult<()> {
        if bytes.len() > 49 * 1024 * 1024 {
            return Err(AppError::ValidationFailed(
                "Ce fichier dépasse la limite d’envoi Telegram de 49 Mo.".into(),
            ));
        }
        let photo = preview
            && matches!(mime, "image/png" | "image/jpeg" | "image/webp")
            && bytes.len() < 9 * 1024 * 1024;
        let field = if photo { "photo" } else { "document" };
        let method = if photo { "sendPhoto" } else { "sendDocument" };
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(title.to_owned())
            .mime_str(mime)
            .map_err(|_| AppError::ValidationFailed("Type de fichier invalide.".into()))?;
        let form = reqwest::multipart::Form::new()
            .text("chat_id", chat.to_string())
            .part(field, part);
        let r = self
            .client
            .post(self.endpoint(method))
            .multipart(form)
            .send()
            .await
            .map_err(|_| AppError::Io("Envoi du fichier Telegram interrompu.".into()))?;
        if !r.status().is_success() {
            return Err(AppError::Io("Telegram a refusé le fichier.".into()));
        }
        Ok(())
    }
}
#[derive(Clone)]
struct LocalApi {
    router: Router,
    token: String,
}
impl LocalApi {
    async fn raw(&self, method: &str, path: &str, body: Value) -> AppResult<(Vec<u8>, String)> {
        let data = if body.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(&body)?
        };
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .body(Body::from(data))
            .map_err(|_| AppError::ValidationFailed("Commande Remote invalide.".into()))?;
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let mime = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_owned();
        let bytes = to_bytes(response.into_body(), 100 * 1024 * 1024)
            .await
            .map_err(|_| AppError::Io("Réponse Remote trop volumineuse.".into()))?
            .to_vec();
        if !status.is_success() {
            let value = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            return Err(AppError::ValidationFailed(
                value["error"]
                    .as_str()
                    .unwrap_or("Commande Remote refusée.")
                    .into(),
            ));
        }
        Ok((bytes, mime))
    }
    async fn get(&self, path: &str) -> AppResult<Value> {
        self.request("GET", path, Value::Null).await
    }
    async fn request(&self, method: &str, path: &str, body: Value) -> AppResult<Value> {
        Ok(serde_json::from_slice(
            &self.raw(method, path, body).await?.0,
        )?)
    }
}
#[derive(Clone)]
enum Action {
    Menu(String),
    SelectChat(String),
    NewChat,
    SelectProject(Option<String>),
    SetMode(String),
    SetModel(String),
    SetReasoning(String),
    Toggle(String, String, String, String),
    Permissions,
    Permission(String),
    Task(String),
    Artifact(String),
    PreviewArtifact(String),
    Approval(Value),
    Confirm(String, String, Value),
    Execute(String, String, Value),
    View(String, String),
    Form(native::Form),
    Input(String, usize, Value),
    Provider(String),
    History(String, Option<String>),
    DraftRemove(usize),
    QueueMove(String, i32),
    QueueRemove(String),
    Command(String),
    MapPage(String, usize, usize),
    Language(String),
    McpApp(String, String),
    /// Legacy Dot action; answered with desktop-only copy (never executes moves).
    #[allow(dead_code)]
    Bot(String, String),
    /// Read-only « Statut Bob Work » widget (or text fallback). Never starts an agent.
    WidgetStatus,
    /// Read-only pending approvals widget. Never approves.
    WidgetApprovals,
    /// Read-only active work widget. Never starts an agent.
    WidgetActivity,
}
struct Callback {
    action: Action,
    expires: Instant,
    user: i64,
    generation: i64,
}
/// Desktop `DEFAULT_TASK_APPROVAL` parity — Telegram used to start with an
/// empty allow-list, so every tool (read/skill/mcp/…) forced an approval card
/// even when the user expected orchestrator + “all permissions on by default”.
const DEFAULT_COMPOSER_PERMISSIONS: &[&str] = &[
    "read", "edit", "execute", "mcp", "skill", "todo", "subtask", "subagent", "mode",
];

#[derive(Clone)]
struct Composer {
    conversation: Option<String>,
    project: Option<String>,
    mode: String,
    model: Option<String>,
    reasoning: Option<String>,
    provider: Option<String>,
    endpoint: Option<String>,
    plugins: Vec<String>,
    skills: Vec<String>,
    mcps: Vec<String>,
    dbs: Vec<String>,
    permissions: Vec<String>,
    mentions: Vec<String>,
    command: Option<String>,
}
impl Default for Composer {
    fn default() -> Self {
        Self {
            conversation: None,
            project: None,
            // Match Desktop `default_mode` / ICA agent baseline (orchestrator).
            mode: "orchestrator".into(),
            model: None,
            reasoning: None,
            provider: None,
            endpoint: None,
            plugins: vec![],
            skills: vec![],
            mcps: vec![],
            dbs: vec![],
            permissions: DEFAULT_COMPOSER_PERMISSIONS
                .iter()
                .map(|id| (*id).to_string())
                .collect(),
            mentions: vec![],
            command: None,
        }
    }
}
struct Session {
    composer: Composer,
    callbacks: HashMap<String, Callback>,
    generation: i64,
    pending: Option<native::Form>,
    draft: Vec<Value>,
    collecting: bool,
    queue: Vec<parity::QueuedPrompt>,
    language: String,
    preferences: controls::Preferences,
}
impl Session {
    fn new(generation: i64, language: String, preferences: controls::Preferences) -> Self {
        Self {
            composer: Composer::default(),
            callbacks: HashMap::new(),
            generation,
            pending: None,
            draft: vec![],
            collecting: false,
            queue: vec![],
            language,
            preferences,
        }
    }
    fn button(&mut self, pair: &Pair, label: &str, action: Action) -> Value {
        self.callbacks.retain(|_, v| v.expires > Instant::now());
        if self.callbacks.len() > 500 {
            self.callbacks.clear();
        }
        if matches!(&action, Action::Execute(..)) {
            self.invalidate_confirmations();
        }
        let key = auth::random_token();
        self.callbacks.insert(
            key.clone(),
            Callback {
                action,
                expires: Instant::now() + Duration::from_secs(600),
                user: pair.user,
                generation: pair.generation,
            },
        );
        let label = controls::text(&self.language, label);
        json!({"text":presentation::compact(&label,55),"callback_data":key})
    }
    fn invalidate_confirmations(&mut self) {
        self.callbacks
            .retain(|_, callback| !matches!(&callback.action, Action::Execute(..)));
    }
    fn take(&mut self, key: &str, pair: &Pair) -> AppResult<Action> {
        let stale = || {
            AppError::ValidationFailed(
                "Ce bouton a déjà été utilisé ou a expiré. Ouvrez /menu pour continuer.".into(),
            )
        };
        let c = self.callbacks.remove(key).ok_or_else(stale)?;
        if c.expires < Instant::now() || c.user != pair.user || c.generation != pair.generation {
            return Err(stale());
        }
        self.invalidate_confirmations();
        Ok(c.action)
    }
}
fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}
fn items(v: &Value, key: &str) -> Vec<Value> {
    v[key].as_array().cloned().unwrap_or_default()
}
pub(super) fn stoppable_task(
    task: &Value,
    selected: Option<&str>,
    active: &std::collections::HashSet<String>,
) -> bool {
    task["conversationId"].as_str() == selected
        && (task["id"].as_str().is_some_and(|id| active.contains(id))
            || matches!(
                task["state"].as_str(),
                Some("starting" | "running" | "awaiting_info" | "awaiting_approval")
            ))
}
fn label(v: &Value) -> &str {
    v["fileName"]
        .as_str()
        .or(v["title"].as_str())
        .or(v["name"].as_str())
        .or(v["objective"].as_str())
        .unwrap_or("Élément")
}
fn mime_from_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let mime = if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".pdf") {
        "application/pdf"
    } else if lower.ends_with(".html") || lower.ends_with(".htm") {
        "text/html; charset=utf-8"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".txt") || lower.ends_with(".md") {
        "text/plain; charset=utf-8"
    } else if lower.ends_with(".json") {
        "application/json"
    } else if lower.ends_with(".csv") {
        "text/csv; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    mime.into()
}
fn telegram_preview_image(mime: &str, size: u64) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/webp") && size < 9 * 1024 * 1024
}
/// Visualize primary outputs are interactive HTML (or SVG). Telegram cannot host
/// the desktop canvas; we rasterize to PNG for inline `sendPhoto` and still
/// attach the durable file as a secondary document.
fn telegram_viz_document(mime: &str, file_name: &str, size: u64) -> bool {
    if size == 0 || size >= 49 * 1024 * 1024 {
        return false;
    }
    let lower = file_name.to_ascii_lowercase();
    mime.starts_with("text/html")
        || mime == "image/svg+xml"
        || mime == "application/xhtml+xml"
        || lower.ends_with(".html")
        || lower.ends_with(".htm")
        || lower.ends_with(".svg")
}
fn artifact_local_path(app: &tauri::AppHandle, id: &str) -> Option<PathBuf> {
    ArtifactService::new()
        .get_by_id(&app.state::<Database>(), id)
        .ok()
        .flatten()
        .map(|artifact| PathBuf::from(artifact.file_path))
        .filter(|path| path.is_file())
}
/// Screenshot visualize HTML/SVG to PNG and send as an inline Telegram photo.
async fn send_viz_inline_preview(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    pair: &Pair,
    artifact_id: &str,
    file_name: &str,
) -> bool {
    let Some(source) = artifact_local_path(app, artifact_id) else {
        return false;
    };
    let source_for_job = source.clone();
    let raster = tauri::async_runtime::spawn_blocking(move || {
        viz_raster::rasterize_visualize_file(&source_for_job)
    })
    .await;
    let Ok(Ok(png)) = raster else {
        return false;
    };
    let stem = PathBuf::from(file_name)
        .file_stem()
        .and_then(|s| s.to_str().map(str::to_owned))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "visualisation".into());
    let title = format!("{stem}.png");
    api.document(pair.chat, png, &title, "image/png", true)
        .await
        .is_ok()
}
fn artifact_glyph(mime: &str, file_name: &str) -> &'static str {
    if telegram_preview_image(mime, 1) {
        "🖼"
    } else if telegram_viz_document(mime, file_name, 1) {
        "📊"
    } else {
        "📎"
    }
}
fn keyboard(rows: Vec<Vec<Value>>) -> Value {
    json!({"inline_keyboard":rows})
}
async fn sync_commands(api: &TelegramApi, language: &str) -> AppResult<Value> {
    api.call(
        "setMyCommands",
        json!({ "commands": controls::slash_commands(language) }),
    )
    .await
}
fn subscribe(app: &tauri::AppHandle, pair: &Pair, cid: &str) -> AppResult<()> {
    // Dot / Bot chats stay on macOS — never mirror proactive tips to Telegram.
    if dot::is_bot_conversation(&app.state::<Database>(), cid) {
        return Ok(());
    }
    app.state::<Database>().connection().execute("INSERT INTO telegram_conversations(conversation_id,generation,subscribed_at) VALUES(?1,?2,?3) ON CONFLICT(conversation_id) DO UPDATE SET generation=excluded.generation,subscribed_at=CASE WHEN generation!=excluded.generation THEN excluded.subscribed_at ELSE subscribed_at END",rusqlite::params![cid,pair.generation,chrono::Utc::now().to_rfc3339()])?;
    Ok(())
}
async fn menu(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
    page: &str,
) -> AppResult<()> {
    s.pending = None;
    let (base, offset) = page
        .rsplit_once('@')
        .and_then(|(a, b)| b.parse::<usize>().ok().map(|n| (a, n)))
        .unwrap_or((page, 0));
    if base.starts_with("bot") {
        let _ = (app, offset);
        return dot::explain(api, pair, s).await;
    }
    let (text, rows) = native::page(local, pair, s, page).await?;
    api.say(
        pair.chat,
        &controls::chrome(&s.language, &text),
        keyboard(rows),
    )
    .await
}
async fn act(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
    action: Action,
) -> AppResult<()> {
    if !matches!(&action, Action::Input(..) | Action::Form(..)) {
        s.pending = None;
    }
    match action {
        Action::Menu(page) => return menu(app, api, local, pair, s, &page).await,
        Action::View(kind, id) => {
            s.pending = None;
            let (text, rows) = native::view(local, pair, s, &kind, &id).await?;
            return api
                .say(
                    pair.chat,
                    &controls::chrome(&s.language, &text),
                    keyboard(rows),
                )
                .await;
        }
        Action::Form(form) => {
            s.pending = Some(form);
            return native::ask(api, pair, s).await;
        }
        Action::Input(id, index, value) => {
            return native::accept(api, local, pair, s, Some((id, index)), value).await;
        }
        Action::Provider(kind) => {
            let input = if kind == "bob" {
                json!({"agentProvider":"bob"})
            } else {
                json!({"agentProvider":"ica","icaEndpointKind":kind})
            };
            let data = local
                .request("PATCH", "/settings/agent-runtime", input)
                .await?;
            s.composer.model = data["ica"]["defaultModel"].as_str().map(str::to_owned);
            s.composer.provider = Some(if kind == "bob" { "bob" } else { "ica" }.into());
            s.composer.endpoint = (kind != "bob").then_some(kind);
            s.composer.reasoning = data["ica"]["reasoningEffort"].as_str().map(str::to_owned);
            return api
                .say(pair.chat, "Fournisseur sélectionné.", Value::Null)
                .await;
        }
        Action::History(cid, cursor) => {
            let (text, rows) = native::history(local, pair, s, &cid, cursor.as_deref()).await?;
            return api.say(pair.chat, &text, keyboard(rows)).await;
        }
        Action::NewChat => {
            let v=local.request("POST","/conversations",json!({"title":"Nouvelle conversation","projectId":s.composer.project,"mode":s.composer.mode})).await?;
            let id = v["conversation"]["id"].as_str().ok_or_else(auth::invalid)?;
            s.composer.conversation = Some(id.into());
            subscribe(app, pair, id)?;
            api.say(
                pair.chat,
                "Nouveau chat prêt. Écrivez votre demande.",
                Value::Null,
            )
            .await?;
        }
        Action::SelectChat(id) => {
            let all = local.get("/conversations").await?;
            let c = items(&all, "conversations")
                .into_iter()
                .find(|c| c["conversation"]["id"] == id)
                .ok_or_else(auth::invalid)?;
            s.composer.project = c["conversation"]["projectId"].as_str().map(str::to_owned);
            s.composer.conversation = Some(id.clone());
            if let Some(mode) = c["conversation"]["bobMode"].as_str() {
                s.composer.mode = mode.into();
            }
            subscribe(app, pair, &id)?;
            s.preferences.unread.remove(&id);
            controls::save_preferences(&app.state::<Database>(), pair.generation, &s.preferences)?;
            let current = native::conversation_values(&all)
                .into_iter()
                .find(|v| v["id"] == id)
                .ok_or_else(auth::invalid)?;
            let text = format!(
                "**{}**\n{}\n\nÉcrivez ici pour reprendre cet échange.",
                presentation::conversation_title(&current),
                native::conversation_details(&current)
            );
            let rows = vec![
                vec![s.button(pair, "Messages", Action::History(id.clone(), None))],
                vec![s.button(
                    pair,
                    "Gérer",
                    Action::View("chat-settings".into(), id.clone()),
                )],
                vec![
                    s.button(
                        pair,
                        "‹ Conversations",
                        Action::Menu("conversations".into()),
                    ),
                    s.button(pair, "⌂ Accueil", Action::Menu("accueil".into())),
                ],
            ];
            api.say(pair.chat, &text, keyboard(rows)).await?;
        }

        Action::SelectProject(id) => {
            s.composer.project = id;
            s.composer.conversation = None;
            api.say(
                pair.chat,
                "Projet sélectionné pour la prochaine conversation.",
                Value::Null,
            )
            .await?;
        }
        Action::SetMode(mode) => {
            s.composer.mode = mode;
            api.say(
                pair.chat,
                &format!("Mode de réponse : {}", presentation::mode(&s.composer.mode)),
                Value::Null,
            )
            .await?;
        }
        Action::SetModel(model) => {
            local
                .request(
                    "PATCH",
                    "/settings/agent-runtime",
                    json!({"icaDefaultModel":model}),
                )
                .await?;
            s.composer.model = Some(model);
            api.say(
                pair.chat,
                "Modèle sélectionné pour le prochain message.",
                Value::Null,
            )
            .await?;
        }
        Action::SetReasoning(r) => {
            local
                .request(
                    "PATCH",
                    "/settings/agent-runtime",
                    json!({"icaReasoningEffort":r}),
                )
                .await?;
            s.composer.reasoning = Some(r);
            api.say(
                pair.chat,
                &format!(
                    "Raisonnement : {}",
                    presentation::reasoning(s.composer.reasoning.as_deref().unwrap_or("medium"))
                ),
                Value::Null,
            )
            .await?;
        }
        Action::Toggle(kind, id, title, page) => {
            let set = match kind.as_str() {
                "plugins" => &mut s.composer.plugins,
                "skills" => &mut s.composer.skills,
                "mcpServers" => &mut s.composer.mcps,
                "dbConnections" => &mut s.composer.dbs,
                "integrations" | "capabilities" | "apis" => &mut s.composer.mentions,
                _ => return Err(auth::invalid()),
            };
            let selected = if set.contains(&id) {
                set.retain(|x| x != &id);
                false
            } else {
                set.push(id.clone());
                true
            };
            api.say(
                pair.chat,
                &format!(
                    "{} : {}",
                    title,
                    if selected { "sélectionné" } else { "retiré" }
                ),
                Value::Null,
            )
            .await?;
            return menu(app, api, local, pair, s, &page).await;
        }
        Action::Permissions => {
            let mut rows: Vec<Vec<Value>> = [
                ("read", "Lire"),
                ("edit", "Modifier"),
                ("execute", "Exécuter"),
                ("mcp", "MCP"),
                ("skill", "Skills"),
                ("todo", "Plan"),
                ("subtask", "Sous-tâches"),
                ("subagent", "Sous-agents"),
                ("mode", "Changement de mode"),
            ]
            .into_iter()
            .map(|(id, _label)| {
                vec![s.button(
                    pair,
                    &format!(
                        "{} {}",
                        if s.composer.permissions.iter().any(|p| p == id) {
                            "✓"
                        } else {
                            "○"
                        },
                        presentation::permission(id)
                    ),
                    Action::Permission(id.into()),
                )]
            })
            .collect();
            rows.push(vec![s.button(
                pair,
                "‹ Harnais",
                Action::Menu("composeur".into()),
            )]);
            api.say(
                pair.chat,
                "**Permissions**\nPar défaut, tous les groupes sont autorisés (comme sur le Mac). Les actions cochées passent sans nouvel accord. Décochez un groupe pour demander confirmation. Le mode Ask reste en lecture seule même si Edit/Exécuter sont cochés. Computer Use et démarrage de session restent interactifs.",
                keyboard(rows),
            )
            .await?;
        }
        Action::Permission(id) => {
            // Changing permissions needs an explicit confirmation, never a text 'yes'.
            let enabled = !s.composer.permissions.contains(&id);
            let button = s.button(
                pair,
                if enabled {
                    "Confirmer"
                } else {
                    "Retirer"
                },
                Action::Execute(
                    "LOCAL".into(),
                    "permission".into(),
                    json!({"id":id,"enabled":enabled}),
                ),
            );
            api.say(
                pair.chat,
                &format!(
                    "{} le groupe **{}** pour les prochains travaux Telegram ?",
                    if enabled { "Autoriser" } else { "Retirer" },
                    presentation::permission(&id)
                ),
                keyboard(vec![vec![button]]),
            )
            .await?;
        }
        Action::Task(id) => {
            let detail = local.get(&format!("/tasks/{}", enc(&id))).await?;
            let t = &detail["task"];
            let state = t["state"].as_str().unwrap_or("");
            let mut rows = vec![];
            if matches!(
                state,
                "starting"
                    | "running"
                    | "queued"
                    | "awaiting_info"
                    | "awaiting_approval"
                    | "paused"
            ) {
                rows.push(vec![s.button(
                    pair,
                    "Arrêter",
                    Action::Confirm(
                        "POST".into(),
                        format!("/tasks/{}/cancel", enc(&id)),
                        Value::Null,
                    ),
                )]);
            }
            if matches!(state, "failed" | "cancelled") {
                rows.push(vec![s.button(
                    pair,
                    "Réessayer",
                    Action::Confirm(
                        "POST".into(),
                        format!("/tasks/{}/retry", enc(&id)),
                        json!({}),
                    ),
                )]);
            }
            rows.push(vec![s.button(
                pair,
                if t["pinned"] == true {
                    "Désépingler"
                } else {
                    "Épingler"
                },
                Action::Confirm(
                    "PATCH".into(),
                    format!("/tasks/{}", enc(&id)),
                    json!({"pinned":t["pinned"]!=true}),
                ),
            )]);
            rows.push(vec![s.button(
                pair,
                "Journal",
                Action::View("task-detail".into(), id.clone()),
            )]);
            rows.push(vec![s.button(
                pair,
                "Répondre",
                native::form(
                    "Réponse",
                    "POST",
                    &format!("/tasks/{}/reply", enc(&id)),
                    json!({}),
                    vec![native::text("prompt", "Votre précision")],
                ),
            )]);
            rows.push(vec![
                s.button(pair, "‹ Activité", Action::Menu("taches".into())),
                s.button(pair, "⌂ Accueil", Action::Menu("accueil".into())),
            ]);
            api.say(
                pair.chat,
                &format!(
                    "**{}**\nÉtat : {}\n{}",
                    presentation::topic(label(t)),
                    presentation::state(state),
                    t["summary"].as_str().unwrap_or("")
                ),
                keyboard(rows),
            )
            .await?;
        }
        Action::Artifact(_) | Action::PreviewArtifact(_) => {
            let (id, preview) = match action {
                Action::Artifact(id) => (id, false),
                Action::PreviewArtifact(id) => (id, true),
                _ => unreachable!(),
            };
            let info = local.get(&format!("/artifacts/{}", enc(&id))).await?;
            let (bytes, mime) = local
                .raw(
                    "GET",
                    &format!("/artifacts/{}/content?download=true", enc(&id)),
                    Value::Null,
                )
                .await?;
            api.document(
                pair.chat,
                bytes,
                info["fileName"].as_str().unwrap_or(label(&info)),
                &mime,
                preview,
            )
            .await?;
        }
        Action::Approval(p) => {
            let id = p["id"].as_str().ok_or_else(auth::invalid)?;
            let mut rows = vec![];
            for (label, decision, duration) in [
                ("Refuser", "denied", "once"),
                ("Autoriser une fois", "approved", "once"),
                ("Pour cette tâche", "approved", "task"),
                ("Toujours autoriser", "approved", "always"),
            ] {
                if duration == "always" && p["riskLevel"] == "critical" {
                    continue;
                }
                rows.push(vec![s.button(
                    pair,
                    label,
                    Action::Confirm(
                        "POST".into(),
                        format!("/approvals/{}/resolve", enc(id)),
                        json!({"decision":decision,"permissionDuration":duration}),
                    ),
                )]);
            }
            let why = match p["actionType"].as_str() {
                Some("computer.use") => {
                    "Pourquoi : Computer Use reste toujours interactif (sécurité)."
                }
                Some("bob.session_start") => {
                    "Pourquoi : le démarrage de session nécessite un accord explicite selon la politique Mac."
                }
                _ => {
                    "Pourquoi : ce groupe n’est pas auto-approuvé pour cette tâche (Telegram → Permissions) ou reste interactif pour des raisons de sécurité."
                }
            };
            api.say(
                pair.chat,
                &format!(
                    "**Décision requise**\n{}\n{}\n```\n{}\n```\nRisque : {}",
                    p["humanDescription"].as_str().unwrap_or(""),
                    why,
                    p["commandOrChange"].as_str().unwrap_or(""),
                    p["riskLevel"].as_str().unwrap_or("")
                ),
                keyboard(rows),
            )
            .await?;
        }
        Action::Confirm(method, path, body) => {
            let text = native::confirmation_text(local, &method, &path, &body).await;
            let cancel_action = native::return_action(&path, &body);
            let b = s.button(pair, "Confirmer", Action::Execute(method, path, body));
            let cancel = s.button(pair, "Annuler", cancel_action);
            api.say(pair.chat, &text, keyboard(vec![vec![b, cancel]]))
                .await?;
        }
        Action::Execute(method, path, body) => {
            let return_to = native::after_action(&method, &path, &body);
            if method == "LOCAL" && path == "disconnect" {
                app.state::<TelegramService>().disconnect(app)?;
                return api
                    .say(
                        pair.chat,
                        "Compte déconnecté de Bob Desktop. Les commandes et boutons de cette association sont révoqués.",
                        Value::Null,
                    )
                    .await;
            }
            if method == "LOCAL" && path == "notifications" {
                s.preferences.all_notifications = body["enabled"] == true;
                s.preferences.since = chrono::Utc::now().to_rfc3339();
                controls::save_preferences(
                    &app.state::<Database>(),
                    pair.generation,
                    &s.preferences,
                )?;
                return menu(app, api, local, pair, s, "reglages").await;
            }
            if method == "LOCAL" && path == "queue-retry" {
                if let Some(item) = s
                    .queue
                    .iter_mut()
                    .find(|item| Some(item.id.as_str()) == body["id"].as_str())
                {
                    item.blocked = false;
                }
                return menu(app, api, local, pair, s, "file-attente").await;
            }
            if method == "LOCAL" && path == "permission" {
                let id = body["id"].as_str().ok_or_else(auth::invalid)?;
                s.composer.permissions.retain(|p| p != id);
                if body["enabled"] == true {
                    s.composer.permissions.push(id.into());
                }
            } else {
                local.request(&method, &path, body).await?;
            }
            api.say(
                pair.chat,
                "C’est enregistré.",
                keyboard(vec![vec![s.button(
                    pair,
                    &native::action_caption(&return_to),
                    return_to,
                )]]),
            )
            .await?;
        }
        Action::DraftRemove(index) => {
            if index < s.draft.len() {
                s.draft.remove(index);
            }
            return menu(app, api, local, pair, s, "pieces-jointes").await;
        }
        Action::QueueMove(id, direction) => {
            parity::move_queued(&mut s.queue, &id, direction);
            return menu(app, api, local, pair, s, "file-attente").await;
        }
        Action::QueueRemove(id) => {
            if id == "*" {
                s.queue.clear();
            } else {
                s.queue.retain(|item| item.id != id);
            }
            return menu(app, api, local, pair, s, "file-attente").await;
        }
        Action::Command(name) => {
            s.composer.command = Some(name.clone());
            return api.say(pair.chat,&format!("Commande /{name} sélectionnée. Envoyez ses arguments ou /send pour l’exécuter sans argument. /cancel abandonne ce choix."),Value::Null).await;
        }
        Action::MapPage(message, index, offset) => {
            return maps::show(app, api, pair, s, &message, index, offset).await
        }
        Action::McpApp(id, operation) => {
            return apps::show(app, api, pair, s, &id, &operation).await;
        }
        Action::Bot(..) => {
            return dot::explain(api, pair, s).await;
        }
        Action::WidgetStatus => {
            return widgets::show_status(api, local, pair, s).await;
        }
        Action::WidgetApprovals => {
            return widgets::show_approvals(api, local, pair, s).await;
        }
        Action::WidgetActivity => {
            return widgets::show_activity(api, local, pair, s).await;
        }
        Action::Language(language) => {
            controls::save(&app.state::<Database>(), &language)?;
            s.language = language;
            let _ = sync_commands(api, &s.language).await;
            return menu(app, api, local, pair, s, "reglages").await;
        }
    }
    Ok(())
}
fn authorized_message(pair: &Pair, message: &Value) -> bool {
    message["chat"]["type"] == "private"
        && message["chat"]["id"].as_i64() == Some(pair.chat)
        && message["from"]["id"].as_i64() == Some(pair.user)
        && message["from"]["is_bot"] != true
}
fn control_command(text: &str) -> &str {
    let command = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("");
    match command {
        "/conversations" => "/chats",
        "/nouveau" => "/new",
        "/projets" => "/projects",
        "/travaux" | "/activite" => "/tasks",
        "/approbations" => "/approvals",
        "/fichiers" => "/files",
        "/modeles" => "/models",
        "/reglages" => "/settings",
        "/planifications" => "/automations",
        "/rechercher" => "/search",
        "/joindre" => "/attach",
        "/pieces" => "/attachments",
        "/envoyer" => "/send",
        "/attente" => "/queue",
        "/arreter" => "/stop",
        "/annuler" => "/cancel",
        "/deconnecter" => "/disconnect",
        "/bot" | "/dot" | "/moves" => "/dot-desktop",
        "/statut" | "/status" | "/etat" => "/status",
        "/aide" => "/help",
        _ => command,
    }
}

async fn try_form_reply(
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
    text: &str,
) -> AppResult<bool> {
    // Absolute macOS paths and other slash-prefixed field values are data.
    // Only actual bot commands escape the active conversational form.
    let command = control_command(text);
    let control = matches!(
        command,
        "/assistant"
            | "/cancel"
            | "/start"
            | "/menu"
            | "/help"
            | "/chats"
            | "/projects"
            | "/tasks"
            | "/files"
            | "/approvals"
            | "/models"
            | "/modes"
            | "/settings"
            | "/extensions"
            | "/automations"
            | "/new"
            | "/stop"
            | "/disconnect"
            | "/search"
            | "/attach"
            | "/attachments"
            | "/send"
            | "/queue"
            | "/dot-desktop"
            | "/status"
    );
    if s.pending.is_none() || control {
        return Ok(false);
    }
    native::accept(api, local, pair, s, None, Value::String(text.into())).await?;
    Ok(true)
}

async fn message(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
    m: &Value,
) -> AppResult<()> {
    s.invalidate_confirmations();
    let text = m["text"]
        .as_str()
        .or(m["caption"].as_str())
        .unwrap_or("")
        .trim();
    let command = control_command(text);
    if command == "/cancel" {
        s.pending = None;
        s.composer.command = None;
        s.collecting = false;
        return api.say(pair.chat, "Saisie annulée.", Value::Null).await;
    }
    if try_form_reply(api, local, pair, s, text).await? {
        return Ok(());
    }
    if command == "/attach" {
        s.collecting = true;
        return api.say(pair.chat,"Joignez vos fichiers, photos ou messages vocaux. Ils restent en préparation. Envoyez ensuite votre demande ou /send. /attachments permet de retirer un fichier.",Value::Null).await;
    }
    if command == "/attachments" {
        return menu(app, api, local, pair, s, "pieces-jointes").await;
    }
    if command == "/queue" {
        return menu(app, api, local, pair, s, "file-attente").await;
    }
    if command == "/stop" {
        let data = local.get("/tasks").await?;
        let mut rows = vec![];
        let selected = s.composer.conversation.clone();
        let active = app
            .state::<crate::services::bob::BobService>()
            .sessions
            .lock()
            .unwrap()
            .values()
            .filter_map(|session| session.task_id.clone())
            .collect::<std::collections::HashSet<_>>();
        for task in items(&data, "tasks")
            .into_iter()
            .filter(|t| stoppable_task(t, selected.as_deref(), &active))
        {
            if let Some(id) = task["id"].as_str() {
                let title = label(&task)
                    .split_whitespace()
                    .skip_while(|word| word.starts_with('@'))
                    .collect::<Vec<_>>()
                    .join(" ");
                rows.push(vec![s.button(
                    pair,
                    &format!("Arrêter · {title}"),
                    Action::Confirm(
                        "POST".into(),
                        format!("/tasks/{}/cancel", enc(id)),
                        Value::Null,
                    ),
                )]);
            }
        }
        return api
            .say(
                pair.chat,
                "Choisissez le travail à arrêter. Aucun arrêt sans confirmation.",
                keyboard(rows),
            )
            .await;
    }
    let page = match command {
        "/start" | "/menu" | "/help" => Some("accueil"),
        "/chats" => Some("conversations"),
        "/projects" => Some("projets"),
        "/tasks" => Some("taches"),
        "/files" => Some("fichiers"),
        "/approvals" => Some("accords"),
        "/models" => Some("modeles"),
        "/modes" => Some("modes"),
        "/settings" => Some("reglages"),
        "/assistant" => Some("composeur"),
        "/extensions" => Some("extensions"),
        "/automations" => Some("planifie"),
        _ => None,
    };
    if let Some(page) = page {
        return menu(app, api, local, pair, s, page).await;
    }
    if command == "/dot-desktop" {
        return dot::explain(api, pair, s).await;
    }
    if command == "/status" {
        return widgets::show_status(api, local, pair, s).await;
    }
    if command == "/new" {
        return act(app, api, local, pair, s, Action::NewChat).await;
    }
    if command == "/disconnect" {
        let confirm = s.button(
            pair,
            "Confirmer la déconnexion",
            Action::Execute("LOCAL".into(), "disconnect".into(), Value::Null),
        );
        let cancel = s.button(pair, "Annuler", Action::Menu("accueil".into()));
        return api
            .say(
                pair.chat,
                "**Déconnecter Telegram ?**\nBob Desktop restera ouvert. Seule cette association Telegram sera révoquée. Tapez /deconnecter uniquement si vous voulez couper l’accès distant.",
                keyboard(vec![vec![confirm, cancel]]),
            )
            .await;
    }
    if command == "/search" {
        let query = text.split_once(' ').map(|(_, q)| q.trim()).unwrap_or("");
        return menu(
            app,
            api,
            local,
            pair,
            s,
            &format!("recherche?{}", enc(query)),
        )
        .await;
    }

    if m.get("location").is_some() {
        let v = &m["location"];
        local
            .request(
                "POST",
                "/location",
                json!({"latitude":v["latitude"],"longitude":v["longitude"]}),
            )
            .await?;
        return api
            .say(
                pair.chat,
                "Position partagée avec Bob Desktop pour vos demandes.",
                Value::Null,
            )
            .await;
    }
    let mut attachments = Vec::new();
    let file = m
        .get("document")
        .or_else(|| m.get("voice"))
        .or_else(|| m.get("audio"))
        .or_else(|| m.get("video"))
        .or_else(|| m.get("video_note"))
        .or_else(|| m.get("animation"))
        .or_else(|| {
            m.get("photo")
                .and_then(Value::as_array)
                .and_then(|p| p.last())
        });
    if let Some(file) = file {
        attachments.push(api.attachment(file).await?);
    }
    if !attachments.is_empty() && (s.collecting || m["media_group_id"].is_string()) {
        let mut next = s.draft.clone();
        next.extend(attachments);
        parity::validate_attachments(&next)?;
        s.draft = next;
        return api.say(pair.chat,&format!("{} pièce(s) en préparation. Envoyez votre demande ou /send pour les transmettre ensemble.",s.draft.len()),Value::Null).await;
    }
    let prompt = if command == "/send" { "" } else { text };
    let mut combined = s.draft.clone();
    combined.extend(attachments);
    if prompt.is_empty() && combined.is_empty() && s.composer.command.is_none() {
        return api
            .say(
                pair.chat,
                "Envoyez un message, un fichier, une image ou utilisez /menu.",
                Value::Null,
            )
            .await;
    }
    if s.composer.conversation.is_none() {
        act(app, api, local, pair, s, Action::NewChat).await?;
    }
    let cid = s.composer.conversation.as_ref().unwrap().clone();
    subscribe(app, pair, &cid)?;
    parity::validate_attachments(&combined)?;
    s.draft = combined.clone();
    let snapshot = parity::with_runtime_defaults(&s.composer, &local.get("/bootstrap").await?);
    let body = parity::composer_body(&snapshot, prompt, combined);
    if parity::busy(app, &cid, true)? {
        if s.queue.len() >= 8 {
            return Err(AppError::ValidationFailed("La file contient déjà huit messages. Gérez-la avec /queue ; les pièces en préparation sont conservées.".into()));
        }
        s.queue.push(parity::QueuedPrompt {
            id: auth::random_token(),
            conversation: cid,
            body,
            blocked: false,
        });
        s.draft.clear();
        s.collecting = false;
        s.composer.command = None;
        return api.say(pair.chat,"Message ajouté à la file. Le modèle, les capacités et les permissions de ce message sont conservés. /queue permet de le déplacer ou le retirer.",Value::Null).await;
    }
    local
        .request(
            "POST",
            &format!("/conversations/{}/messages", enc(&cid)),
            body,
        )
        .await?;
    s.draft.clear();
    s.collecting = false;
    s.composer.command = None;
    api.say(pair.chat,"Envoyé. Le résultat (et les accords) reviendront ici.",Value::Null).await
}
async fn deliver(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
) -> AppResult<()> {
    let pending: Vec<(String, String)> = {
        let db = app.state::<Database>();
        let c = db.connection();
        // Exclude moves_agents (Dot) chats even when all_notifications is on.
        let mut q=c.prepare("SELECT m.id,m.content FROM messages m LEFT JOIN telegram_conversations t ON t.conversation_id=m.conversation_id AND t.generation=?1 WHERE ((t.generation=?1 AND julianday(m.created_at)>=julianday(t.subscribed_at)) OR (?2 AND julianday(m.created_at)>=julianday(?3))) AND m.author='assistant' AND m.send_state='sent' AND NOT EXISTS(SELECT 1 FROM moves_agents a WHERE a.conversation_id=m.conversation_id) AND NOT EXISTS(SELECT 1 FROM telegram_deliveries d WHERE d.id='message:'||m.id) ORDER BY m.created_at LIMIT 8")?;
        let rows = q
            .query_map(
                rusqlite::params![
                    pair.generation,
                    s.preferences.all_notifications,
                    s.preferences.since
                ],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    for (id, content) in pending {
        // Claim before external delivery. An interrupted send is never replayed
        // blindly. /chats can retrieve history if delivery was interrupted.
        let n = app.state::<Database>().connection().execute(
            "INSERT OR IGNORE INTO telegram_deliveries(id,created_at) VALUES(?1,?2)",
            rusqlite::params![format!("message:{id}"), chrono::Utc::now().to_rfc3339()],
        )?;
        if n == 1 {
            let cid: String = app.state::<Database>().connection().query_row(
                "SELECT conversation_id FROM messages WHERE id=?1",
                [&id],
                |r| r.get(0),
            )?;
            let page = local
                .get(&format!("/conversations/{}/messages?limit=8", enc(&cid)))
                .await?;
            let mut rows = vec![];
            let mut images = vec![];
            let mut viz_docs = vec![];
            let mut map_count = 0;
            let mut app_tools = Value::Null;
            if let Some(message) = items(&page, "messages").into_iter().find(|m| m["id"] == id) {
                app_tools = message["toolsUsed"].clone();
                map_count = if apps::has_apps(&app_tools) { 0 } else { maps::specs(&app_tools).len() };
                rows.extend(apps::buttons(s, pair, &message["toolsUsed"]));
                for artifact in items(&message, "artifacts").into_iter().take(6) {
                    if let Some(aid) = artifact["id"].as_str() {
                        let mime = artifact["mimeType"].as_str().unwrap_or("");
                        let name = artifact["fileName"].as_str().unwrap_or(label(&artifact));
                        let size = artifact["size"].as_u64().unwrap_or(0);
                        if telegram_preview_image(mime, size) {
                            images.push(aid.to_owned());
                        } else if telegram_viz_document(mime, name, size) {
                            // Visualize HTML/SVG cannot render interactively in Telegram;
                            // attach the file so the chart arrives without an extra tap.
                            viz_docs.push(aid.to_owned());
                        }
                        rows.push(vec![s.button(
                            pair,
                            &format!("{} {}", artifact_glyph(mime, name), name),
                            Action::Artifact(aid.into()),
                        )]);
                    }
                }
            }
            let title = presentation::stored_title(&app.state::<Database>(), &cid);
            rows.push(vec![s.button(
                pair,
                "Ouvrir",
                Action::SelectChat(cid.clone()),
            )]);
            if map_count > 0 {
                rows.push(vec![s.button(
                    pair,
                    &format!("Cartes et itinéraires ({map_count})"),
                    Action::MapPage(id.clone(), 0, 0),
                )]);
            }
            let cleaned =
                crate::services::bob::strip_machine_payloads_for_display(&content);
            let mut body = format!("**{title}**\n\n{cleaned}");
            if !viz_docs.is_empty() {
                body.push_str(
                    "\n\n📊 Aperçu du graphique ci-dessous (image). Le fichier HTML/SVG reste joint pour l’interactif dans Bob Work.",
                );
            }
            api.rich(pair.chat, &body, keyboard(rows), vec![])
                .await?;
            if s.composer.conversation.as_deref() != Some(&cid) {
                *s.preferences.unread.entry(cid.clone()).or_default() += 1;
                controls::save_preferences(
                    &app.state::<Database>(),
                    pair.generation,
                    &s.preferences,
                )?;
            }
            // Prefer chart PNG/JPEG previews first, then rasterize visualize HTML/SVG
            // to an inline photo, and keep the durable HTML/SVG as a secondary doc.
            for aid in images.into_iter().take(4) {
                let pending = s.pending.take();
                let result = act(app, api, local, pair, s, Action::PreviewArtifact(aid)).await;
                s.pending = pending;
                result?;
            }
            for aid in viz_docs.into_iter().take(3) {
                let info = local.get(&format!("/artifacts/{}", enc(&aid))).await.ok();
                let name = info
                    .as_ref()
                    .and_then(|v| v["fileName"].as_str())
                    .unwrap_or("visualisation.html");
                let _ = send_viz_inline_preview(app, api, pair, &aid, name).await;
                let pending = s.pending.take();
                let result = act(app, api, local, pair, s, Action::Artifact(aid)).await;
                s.pending = pending;
                result?;
            }
            if map_count > 0 {
                maps::show(app, api, pair, s, &id, 0, 0).await?;
            }
            apps::preview(app, api, pair, &app_tools).await?;
        }
    }
    let running:bool=app.state::<Database>().connection().query_row("SELECT EXISTS(SELECT 1 FROM tasks t JOIN telegram_conversations c ON c.conversation_id=t.conversation_id WHERE c.generation=?1 AND t.state IN ('starting','running'))",[pair.generation],|r|r.get(0))?;
    if running {
        let _ = api
            .call(
                "sendChatAction",
                json!({"chat_id":pair.chat,"action":"typing"}),
            )
            .await;
    }
    let approvals = items(&local.get("/approvals").await?, "approvals");
    for approval in approvals {
        let Some(id) = approval["id"].as_str() else {
            continue;
        };
        let Some(tid) = approval["taskId"].as_str() else {
            continue;
        };
        let subscribed:bool=app.state::<Database>().connection().query_row("SELECT EXISTS(SELECT 1 FROM tasks t JOIN telegram_conversations c ON c.conversation_id=t.conversation_id WHERE t.id=?1 AND c.generation=?2)",rusqlite::params![tid,pair.generation],|r|r.get(0))?;
        if !subscribed
            && !controls::global_allowed(
                &s.preferences,
                approval["createdAt"].as_str().unwrap_or(""),
            )
        {
            continue;
        }
        let n = app.state::<Database>().connection().execute(
            "INSERT OR IGNORE INTO telegram_deliveries(id,created_at) VALUES(?1,?2)",
            rusqlite::params![format!("approval:{id}"), chrono::Utc::now().to_rfc3339()],
        )?;
        if n == 1 {
            let pending = s.pending.take();
            let result = act(app, api, local, pair, s, Action::Approval(approval)).await;
            s.pending = pending;
            result?;
        }
    }
    parity::drain(app, api, local, pair, s).await?;
    Ok(())
}
pub(super) async fn run(app: tauri::AppHandle, token: String) {
    let api = TelegramApi::new(token);
    let mut live = live::Live::new(&app);
    let (router, token) = crate::services::remote_control::telegram_api(app.clone());
    let local = LocalApi { router, token };
    let mut session = Session {
        composer: Composer::default(),
        callbacks: HashMap::new(),
        generation: -1,
        pending: None,
        draft: vec![],
        collecting: false,
        queue: vec![],
        language: controls::load(&app.state::<Database>()),
        preferences: controls::Preferences::default(),
    };
    let _ = sync_commands(&api, &session.language).await;
    let _ = api
        .call(
            "setChatMenuButton",
            json!({"menu_button":{"type":"commands"}}),
        )
        .await;
    loop {
        if !TelegramService::enabled(&app.state::<Database>()) {
            break;
        }
        let pair = TelegramService::pair(&app.state::<Database>())
            .ok()
            .flatten();
        if let Some(p) = &pair {
            if p.generation != session.generation {
                session = Session::new(
                    p.generation,
                    controls::load(&app.state::<Database>()),
                    controls::load_preferences(&app.state::<Database>(), p.generation),
                );
                dot::follow(&app, p, &session); // detaches Dot mirrors; no proactive subscribe
            }
            if let Err(e) = deliver(&app, &api, &local, p, &mut session).await {
                app.state::<TelegramService>()
                    .publish(&app, "error", Some(e.to_string()));
            }
            if let Err(e) = live.flush(&api, p, &mut session).await {
                app.state::<TelegramService>()
                    .publish(&app, "error", Some(e.to_string()));
            }
        }
        let offset: i64 = app
            .state::<Database>()
            .connection()
            .query_row(
                "SELECT update_offset FROM telegram_remote WHERE id=1",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let updates=api.call("getUpdates",json!({"offset":offset,"timeout":3,"limit":20,"allowed_updates":["message","callback_query","widget_query"]})).await;
        let values = match updates {
            Ok(v) => {
                app.state::<TelegramService>().publish(
                    &app,
                    if pair.is_some() {
                        "ready"
                    } else {
                        "awaiting_pairing"
                    },
                    None,
                );
                v.as_array().cloned().unwrap_or_default()
            }
            Err(e) => {
                app.state::<TelegramService>()
                    .publish(&app, "error", Some(e.to_string()));
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        for update in values {
            let Some(id) = update["update_id"].as_i64() else {
                continue;
            };
            let claimed=app.state::<Database>().connection().execute("UPDATE telegram_remote SET update_offset=?1 WHERE id=1 AND update_offset<=?2 AND enabled=1",rusqlite::params![id+1,id]).unwrap_or(0);
            if claimed == 0 {
                continue;
            }
            let result:AppResult<()>=async {
                let mut pair=TelegramService::pair(&app.state::<Database>())?;
                if let Some(m)=update.get("message") {
                    if pair.is_none(){
                        let text=m["text"].as_str().unwrap_or("");if m["chat"]["type"]!="private"||m["from"]["is_bot"]==true{return Ok(());}
                        if let Some(code)=text.strip_prefix("/start "){
                            let user=m["from"]["id"].as_i64().ok_or_else(auth::invalid)?;let chat=m["chat"]["id"].as_i64().ok_or_else(auth::invalid)?;
                            app.state::<TelegramService>().accept_pairing(&app,code.trim(),user,chat,m["from"]["first_name"].as_str().unwrap_or("Compte Telegram"))?;
                            pair=TelegramService::pair(&app.state::<Database>())?;
                            if let Some(p)=pair{
                                session=Session::new(p.generation,controls::load(&app.state::<Database>()),controls::load_preferences(&app.state::<Database>(),p.generation));
                                dot::follow(&app,&p,&session);
                                api.say(p.chat,"**Bob Desktop associé**\nCe compte privé peut maintenant piloter votre Bob Work (chat, tâches, accords, fichiers). Les permissions Desktop restent actives.\n\n**Dot / Bot** (suggestions proactives) reste sur macOS — barre latérale → Bot. Telegram ne relaie pas Dot.",Value::Null).await?;
                                menu(&app,&api,&local,&p,&mut session,"accueil").await?;
                            }return Ok(());
                        }return Ok(());
                    }
                    let p=pair.unwrap();if !authorized_message(&p,m){return Ok(());}return message(&app,&api,&local,&p,&mut session,m).await;
                }
                if let Some(c)=update.get("callback_query"){
                    let p=pair.ok_or_else(auth::invalid)?;let mut m=c["message"].clone();m["from"]=c["from"].clone();if !authorized_message(&p,&m){return Ok(());}
                    let _=api.call("answerCallbackQuery",json!({"callback_query_id":c["id"]})).await;
                    let action=session.take(c["data"].as_str().unwrap_or(""),&p)?;return act(&app,&api,&local,&p,&mut session,action).await;
                }
                if let Some(q)=update.get("widget_query"){
                    // Background widget pings look identical to taps — never treat as confirmation.
                    let p=pair.ok_or_else(auth::invalid)?;
                    return widgets::handle_query(&app,&api,&local,&p,&mut session,q).await;
                }
                Ok(())
            }.await;
            if let Err(error) = result {
                if let Ok(Some(p)) = TelegramService::pair(&app.state::<Database>()) {
                    let detail = match error {
                        AppError::ValidationFailed(message)
                        | AppError::PermissionDenied(message)
                        | AppError::Io(message) => message,
                        error => error.to_string(),
                    };
                    let _ = api
                        .say(
                            p.chat,
                            &format!("L’action n’a pas abouti : {}", detail),
                            Value::Null,
                        )
                        .await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> Pair {
        Pair {
            user: 42,
            chat: 42,
            generation: 1,
        }
    }
    #[test]
    fn messages_are_private_and_belong_to_the_paired_user() {
        let p = pair();
        let mut m = json!({"chat":{"id":42,"type":"private"},"from":{"id":42,"is_bot":false}});
        assert!(authorized_message(&p, &m));
        m["chat"]["type"] = json!("group");
        assert!(!authorized_message(&p, &m));
        m["chat"]["type"] = json!("private");
        m["from"]["id"] = json!(99);
        assert!(!authorized_message(&p, &m));
    }
    #[test]
    fn callbacks_are_bound_one_use_and_revoked_by_generation() {
        let p = pair();
        let mut s = Session {
            composer: Composer::default(),
            callbacks: HashMap::new(),
            generation: 1,
            pending: None,
            draft: vec![],
            collecting: false,
            queue: vec![],
            language: "fr".into(),
            preferences: controls::Preferences::default(),
        };
        let b = s.button(
            &p,
            "Confirmer",
            Action::Execute("POST".into(), "/tasks/task/cancel".into(), Value::Null),
        );
        let key = b["callback_data"].as_str().unwrap();
        assert!(key.len() <= 64);
        assert!(matches!(s.take(key, &p).unwrap(), Action::Execute(..)));
        let error = s.take(key, &p).err().unwrap().to_string();
        assert!(error.contains("bouton"));
        assert!(!error.contains("Association"));
        let b = s.button(&p, "Action", Action::NewChat);
        assert!(s
            .take(
                b["callback_data"].as_str().unwrap(),
                &Pair { generation: 2, ..p }
            )
            .is_err());
    }
    #[test]
    fn native_composer_grants_desktop_default_permissions() {
        let c = Composer::default();
        assert_eq!(c.mode, "orchestrator");
        assert!(c.permissions.contains(&"read".into()));
        assert!(c.permissions.contains(&"edit".into()));
        assert!(c.permissions.contains(&"execute".into()));
        assert!(c.permissions.contains(&"mcp".into()));
        assert!(c.permissions.contains(&"skill".into()));
        assert_eq!(c.permissions.len(), DEFAULT_COMPOSER_PERMISSIONS.len());
    }
    #[test]
    fn artifacts_with_the_same_title_remain_distinguishable_by_extension() {
        assert_eq!(
            label(&json!({"title":"ventes-graphique","fileName":"ventes-graphique.png"})),
            "ventes-graphique.png"
        );
        assert_eq!(
            label(&json!({"title":"ventes-graphique","fileName":"ventes-graphique.html"})),
            "ventes-graphique.html"
        );
        assert_eq!(label(&json!({"title":"Projet"})), "Projet");
    }
    #[test]
    fn visualize_html_is_auto_attached_and_images_stay_previews() {
        assert!(telegram_preview_image("image/png", 1024));
        assert!(!telegram_preview_image("text/html", 1024));
        assert!(telegram_viz_document(
            "text/html; charset=utf-8",
            "chart.html",
            2048
        ));
        assert!(telegram_viz_document("image/svg+xml", "diagram.svg", 512));
        assert!(!telegram_viz_document("application/pdf", "note.pdf", 512));
        assert_eq!(artifact_glyph("text/html", "a.html"), "📊");
        assert_eq!(artifact_glyph("image/png", "a.png"), "🖼");
        assert_eq!(artifact_glyph("application/pdf", "a.pdf"), "📎");
        assert_eq!(mime_from_name("photos/file_12.jpg"), "image/jpeg");
        assert_eq!(mime_from_name("note.PDF"), "application/pdf");
    }
    #[tokio::test]
    async fn image_buttons_send_original_documents_and_only_previews_send_photos() {
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let captured = requests.clone();
        let router = Router::new().fallback(move |request: Request<Body>| {
            let captured = captured.clone();
            async move {
                let route = request.uri().path().to_owned();
                let body = to_bytes(request.into_body(), 10000).await.unwrap().to_vec();
                captured.lock().unwrap().push((route, body));
                axum::Json(json!({"ok":true,"result":{}}))
            }
        });
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        let mut api = TelegramApi::new("fixture-only".into());
        api.endpoint = Some(format!("http://{address}"));
        let original = b"\x89PNG\r\n\x1a\noriginal chart bytes";
        api.document(42, original.to_vec(), "chart.png", "image/png", false)
            .await
            .unwrap();
        api.document(42, original.to_vec(), "chart.png", "image/png", true)
            .await
            .unwrap();
        let captured = requests.lock().unwrap();
        assert_eq!(captured[0].0, "/sendDocument");
        assert_eq!(captured[1].0, "/sendPhoto");
        assert!(captured[0]
            .1
            .windows(original.len())
            .any(|bytes| bytes == original));
        server.abort();
    }
    #[tokio::test]
    async fn local_transport_dispatches_through_the_router_and_preserves_errors() {
        let router = Router::new().route(
            "/api/v1/echo",
            axum::routing::post(
                |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                    assert_eq!(headers["authorization"], "Bearer internal");
                    axum::Json(body)
                },
            ),
        );
        let api = LocalApi {
            router,
            token: "internal".into(),
        };
        let sent = json!({"mode":"ask","taskApproval":{"autoApprovalEnabled":false,"allowedPermissions":[]}});
        assert_eq!(
            api.request("POST", "/echo", sent.clone()).await.unwrap(),
            sent
        );
        assert!(api.get("/missing").await.is_err());
    }
    #[test]
    fn cancelling_or_replacing_a_confirmation_revokes_its_old_execute_button() {
        let mut s = Session {
            composer: Composer::default(),
            callbacks: HashMap::new(),
            generation: 1,
            pending: None,
            draft: vec![],
            collecting: false,
            queue: vec![],
            language: "fr".into(),
            preferences: controls::Preferences::default(),
        };
        let p = Pair {
            user: 42,
            chat: 42,
            generation: 1,
        };
        let old = s.button(
            &p,
            "Confirmer",
            Action::Execute(
                "PATCH".into(),
                "/conversations/test".into(),
                json!({"title":"old"}),
            ),
        );
        let cancel = s.button(&p, "Annuler", Action::Menu("accueil".into()));
        s.take(cancel["callback_data"].as_str().unwrap(), &p)
            .unwrap();
        assert!(s.take(old["callback_data"].as_str().unwrap(), &p).is_err());
        let first = s.button(
            &p,
            "Confirmer",
            Action::Execute(
                "PATCH".into(),
                "/conversations/test".into(),
                json!({"title":"first"}),
            ),
        );
        let newest = s.button(
            &p,
            "Confirmer",
            Action::Execute(
                "PATCH".into(),
                "/conversations/test".into(),
                json!({"title":"newest"}),
            ),
        );
        assert!(s
            .take(first["callback_data"].as_str().unwrap(), &p)
            .is_err());
        assert!(s
            .take(newest["callback_data"].as_str().unwrap(), &p)
            .is_ok());
    }
    #[test]
    fn french_menu_commands_and_legacy_commands_use_the_same_controls() {
        for (alias, command) in [
            ("/conversations", "/chats"),
            ("/projets", "/projects"),
            ("/travaux", "/tasks"),
            ("/approbations", "/approvals"),
            ("/reglages", "/settings"),
            ("/rechercher", "/search"),
            ("/statut", "/status"),
            ("/etat", "/status"),
        ] {
            assert_eq!(control_command(alias), command);
            assert_eq!(
                control_command(&format!("{alias}@BobWorkAnisDesktopBot texte")),
                command
            );
            assert_eq!(control_command(command), command);
        }
        assert_eq!(control_command("/status"), "/status");
    }
}
