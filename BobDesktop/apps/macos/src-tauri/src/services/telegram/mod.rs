//! Telegram is a transport for the existing Mobile API, not a second agent or
//! permission engine. It uses outgoing Telegram polling with no public server.
mod auth;
mod connector;
mod render;
mod viz_raster;
#[cfg(test)]
mod tests;
use crate::{
    db::Database,
    error::{AppError, AppResult},
    services::keychain::KeychainService,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};
const SECRET: &str = "telegram_remote_bot_token";

#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TelegramStatus {
    pub enabled: bool,
    pub token_configured: bool,
    pub bot_username: Option<String>,
    pub paired_user: Option<String>,
    pub state: String,
    pub error: Option<String>,
}
#[derive(Clone)]
pub(super) struct Pair {
    pub user: i64,
    pub chat: i64,
    pub generation: i64,
}
struct Pairing {
    hash: Vec<u8>,
    expires: Instant,
    attempts: u8,
}
impl Pairing {
    fn verify(&mut self, code: &str) -> AppResult<()> {
        if self.expires < Instant::now() || self.attempts >= 20 {
            return Err(auth::invalid());
        }
        self.attempts += 1;
        if auth::equal(&self.hash, &auth::digest(code)) {
            Ok(())
        } else {
            Err(auth::invalid())
        }
    }
}
#[derive(Default)]
pub struct TelegramService {
    state: Arc<Mutex<TelegramStatus>>,
    pairing: Mutex<Option<Pairing>>,
    runtime: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}
impl TelegramService {
    pub fn enabled(db: &Database) -> bool {
        db.connection()
            .query_row("SELECT enabled FROM telegram_remote WHERE id=1", [], |r| {
                r.get(0)
            })
            .unwrap_or(false)
    }
    pub(super) fn pair(db: &Database) -> AppResult<Option<Pair>> {
        let row: (Option<i64>, Option<i64>, i64) = db.connection().query_row(
            "SELECT user_id,chat_id,generation FROM telegram_remote WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(row.0.zip(row.1).map(|(user, chat)| Pair {
            user,
            chat,
            generation: row.2,
        }))
    }
    pub fn status(&self, app: &tauri::AppHandle) -> AppResult<TelegramStatus> {
        let db = app.state::<Database>();
        let mut out = self.state.lock().unwrap().clone();
        out.enabled = Self::enabled(&db);
        out.token_configured = KeychainService::new().exists(SECRET);
        let row: (Option<String>, Option<String>) = db.connection().query_row(
            "SELECT bot_username,user_label FROM telegram_remote WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        out.bot_username = row.0;
        out.paired_user = row.1;
        if !out.enabled {
            out.state = "disabled".into();
            out.error = None;
        }
        Ok(out)
    }
    fn publish(&self, app: &tauri::AppHandle, state: &str, error: Option<String>) {
        {
            let mut s = self.state.lock().unwrap();
            s.state = state.into();
            s.error = error;
        }
        if let Ok(s) = self.status(app) {
            let _ = app.emit("telegram-remote-status", s);
        }
    }
    pub async fn save_token(
        &self,
        app: &tauri::AppHandle,
        token: String,
    ) -> AppResult<TelegramStatus> {
        let token = zeroize::Zeroizing::new(token.trim().to_owned());
        if token.len() > 256
            || !token.split_once(':').is_some_and(|(id, key)| {
                id.parse::<u64>().is_ok()
                    && key.len() >= 25
                    && key
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            })
        {
            return Err(AppError::ValidationFailed(
                "Jeton BotFather invalide.".into(),
            ));
        }
        let api = connector::TelegramApi::new(token.to_string());
        let me = api.call("getMe", json!({})).await?;
        let username = me["username"].as_str().ok_or_else(|| {
            AppError::ValidationFailed("Ce compte Telegram n’est pas un bot.".into())
        })?;
        self.set_enabled(app, false).await?;
        KeychainService::new().set(SECRET, &token)?;
        app.state::<Database>().connection().execute("UPDATE telegram_remote SET bot_username=?1,user_id=NULL,chat_id=NULL,user_label=NULL,generation=generation+1,update_offset=0,enabled=0 WHERE id=1",[username])?;
        // Best-effort: apply the official Bob logo after a successful token save.
        let _ = connector::TelegramApi::new(token.to_string())
            .set_profile_photo(include_bytes!("../../../resources/telegram/bob-profile.jpg"))
            .await;
        self.publish(app, "disabled", None);
        self.status(app)
    }
    pub fn stop(&self, app: &tauri::AppHandle) {
        if let Some(h) = self.runtime.lock().unwrap().take() {
            h.abort();
        }
        self.pairing.lock().unwrap().take();
        self.publish(app, "disabled", None);
    }
    pub async fn set_enabled(
        &self,
        app: &tauri::AppHandle,
        enabled: bool,
    ) -> AppResult<TelegramStatus> {
        if enabled && !KeychainService::new().exists(SECRET) {
            return Err(AppError::ValidationFailed(
                "Enregistrez d’abord le jeton BotFather.".into(),
            ));
        }
        app.state::<Database>().connection().execute(
            "UPDATE telegram_remote SET enabled=?1 WHERE id=1",
            [enabled],
        )?;
        self.stop(app);
        if enabled {
            self.start(app.clone())?;
        }
        self.status(app)
    }
    pub fn start(&self, app: tauri::AppHandle) -> AppResult<()> {
        if !Self::enabled(&app.state::<Database>()) || self.runtime.lock().unwrap().is_some() {
            return Ok(());
        }
        let token = KeychainService::new()
            .get(SECRET)?
            .ok_or_else(|| AppError::ValidationFailed("Jeton Telegram absent.".into()))?;
        self.publish(&app, "connecting", None);
        let h = tauri::async_runtime::spawn(connector::run(app, token));
        *self.runtime.lock().unwrap() = Some(h);
        Ok(())
    }
    pub fn create_pairing(&self, app: &tauri::AppHandle) -> AppResult<Value> {
        let s = self.status(app)?;
        if !s.enabled {
            return Err(AppError::ValidationFailed(
                "Activez Telegram avant de l’associer.".into(),
            ));
        }
        if Self::pair(&app.state::<Database>())?.is_some() {
            return Err(AppError::ValidationFailed(
                "Déconnectez d’abord le compte associé.".into(),
            ));
        }
        let code = auth::random_token();
        *self.pairing.lock().unwrap() = Some(Pairing {
            hash: auth::digest(&code),
            expires: Instant::now() + Duration::from_secs(300),
            attempts: 0,
        });
        Ok(
            json!({"code":code,"expiresInSeconds":300,"url":format!("https://t.me/{}?start={}",s.bot_username.unwrap_or_default(),code)}),
        )
    }
    pub(super) fn accept_pairing(
        &self,
        app: &tauri::AppHandle,
        code: &str,
        user: i64,
        chat: i64,
        label: &str,
    ) -> AppResult<()> {
        if user <= 0 || chat <= 0 {
            return Err(auth::invalid());
        }
        let mut pairing = self.pairing.lock().unwrap();
        let p = pairing.as_mut().ok_or_else(auth::invalid)?;
        p.verify(code)?;
        let n=app.state::<Database>().connection().execute("UPDATE telegram_remote SET user_id=?1,chat_id=?2,user_label=?3,generation=generation+1 WHERE id=1 AND enabled=1 AND user_id IS NULL",rusqlite::params![user,chat,label.chars().take(100).collect::<String>()])?;
        if n != 1 {
            return Err(auth::invalid());
        }
        pairing.take();
        Ok(())
    }
    pub fn disconnect(&self, app: &tauri::AppHandle) -> AppResult<TelegramStatus> {
        self.pairing.lock().unwrap().take();
        let db = app.state::<Database>();
        db.connection().execute("UPDATE telegram_remote SET user_id=NULL,chat_id=NULL,user_label=NULL,generation=generation+1 WHERE id=1",[])?;
        self.publish(app, "awaiting_pairing", None);
        self.status(app)
    }
    /// Apply the bundled Bob profile photo to the configured bot.
    pub async fn set_logo(&self, app: &tauri::AppHandle) -> AppResult<()> {
        let token = KeychainService::new()
            .get(SECRET)?
            .ok_or_else(|| AppError::ValidationFailed("Jeton Telegram absent.".into()))?;
        let jpeg = include_bytes!("../../../resources/telegram/bob-profile.jpg");
        connector::TelegramApi::new(token)
            .set_profile_photo(jpeg)
            .await?;
        let _ = self.status(app)?;
        Ok(())
    }
}
impl Drop for TelegramService {
    fn drop(&mut self) {
        if let Ok(slot) = self.runtime.get_mut() {
            if let Some(h) = slot.take() {
                h.abort();
            }
        }
    }
}

pub(super) fn local_api_token() -> String {
    auth::random_token()
}
