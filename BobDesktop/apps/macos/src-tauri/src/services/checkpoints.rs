//! Local turn checkpoints, optimistic conflict detection and non-overwriting
//! restoration. Saved native context is imported before the next prompt.
use crate::{
    db::Database,
    error::{AppError, AppResult},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Component, Path, PathBuf},
};

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS bob_checkpoints (
 seq INTEGER PRIMARY KEY AUTOINCREMENT,id TEXT NOT NULL UNIQUE,
 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 message_id TEXT NOT NULL,task_id TEXT,workspace TEXT NOT NULL,
 before_json TEXT NOT NULL,after_json TEXT,native_json TEXT,app_json TEXT NOT NULL,
 state TEXT NOT NULL DEFAULT 'pending',active INTEGER NOT NULL DEFAULT 1,created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_bob_checkpoint_chat ON bob_checkpoints(conversation_id,active,seq);
CREATE TABLE IF NOT EXISTS bob_restore_plans (
 id TEXT PRIMARY KEY,conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 checkpoint_id TEXT NOT NULL,stamp TEXT NOT NULL,created_at TEXT NOT NULL,used INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS bob_restore_contexts (
 token TEXT PRIMARY KEY,conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 snapshot_json TEXT NOT NULL,created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS bob_code_reviews (
 id TEXT PRIMARY KEY,conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 data_json TEXT NOT NULL,created_at TEXT NOT NULL
);
"#;

const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_CONTENT: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FileState {
    kind: String,
    hash: String,
    mode: u32,
    blob: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Snapshot {
    files: BTreeMap<String, FileState>,
    root: String,
    complete: bool,
    #[serde(default)]
    uncertain: BTreeSet<String>,
}
#[derive(Default)]
pub struct NativeCapture {
    pub snapshot: Option<Value>,
    pub restore: Option<Value>,
    edits: Vec<EditProof>,
}
struct EditProof {
    path: String,
    before: Option<String>,
    after: Option<String>,
}
pub type NativeHandle = std::sync::Arc<std::sync::Mutex<NativeCapture>>;
pub fn record_native_edits(capture: &NativeHandle, update: &Value) {
    if !matches!(update["status"].as_str(), Some("completed" | "failed")) {
        return;
    }
    let mut capture = capture.lock().unwrap();
    for change in update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["type"] == "diff")
    {
        if let Some(path) = change["path"].as_str() {
            capture.edits.push(EditProof {
                path: path.into(),
                before: change["oldText"].as_str().map(|s| digest(s.as_bytes())),
                after: change["newText"].as_str().map(|s| digest(s.as_bytes())),
            });
        }
    }
}
#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn same(a: Option<&FileState>, b: Option<&FileState>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.kind == b.kind && a.hash == b.hash && a.mode == b.mode,
        _ => false,
    }
}
fn directory(state: Option<&FileState>) -> bool {
    state.is_some_and(|s| s.kind == "directory")
}
fn ignored(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".bob"
            | ".bob-work"
            | "node_modules"
            | "target"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".next"
            | ".cache"
            | ".turbo"
            | "DerivedData"
            | "Pods"
            | ".DS_Store"
    )
}
fn private_directory(path: &Path) -> AppResult<()> {
    if path.exists() && path.symlink_metadata()?.file_type().is_symlink() {
        return Err(AppError::Security(
            "Dossier de sauvegarde symbolique refusé.".into(),
        ));
    }
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
fn root_identity(path: &Path) -> AppResult<String> {
    let meta = std::fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(format!("{:?}", meta.created().ok()))
    }
}
pub fn checked_path(root: &Path, relative: &str) -> AppResult<PathBuf> {
    let path = Path::new(relative);
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::Security(
            "Chemin de restauration invalide.".into(),
        ));
    }
    let mut current = root.to_path_buf();
    for part in path.components() {
        current.push(part.as_os_str());
        if current
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(AppError::Security(
                "Un lien symbolique empêche cette opération.".into(),
            ));
        }
    }
    Ok(current)
}

impl Store {
    pub fn new(app_data: &Path, cid: &str) -> AppResult<Self> {
        if cid.is_empty() || cid.len() > 120 {
            return Err(AppError::ValidationFailed("Conversation invalide.".into()));
        }
        Ok(Self {
            root: app_data
                .join("bob-checkpoints")
                .join(cid.bytes().map(|b| format!("{b:02x}")).collect::<String>()),
        })
    }
    pub fn remove(&self) -> AppResult<()> {
        if self.root.exists() {
            std::fs::remove_dir_all(&self.root)?;
        }
        Ok(())
    }
    fn state(&self, path: &Path, save: bool, budget: &mut usize) -> AppResult<Option<FileState>> {
        let meta = match path.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o777
        };
        #[cfg(not(unix))]
        let mode = 0o600;
        let special = if meta.file_type().is_symlink() {
            Some("symlink")
        } else if meta.is_dir() {
            Some("directory")
        } else if !meta.is_file() {
            Some("special")
        } else {
            None
        };
        if let Some(kind) = special {
            return Ok(Some(FileState {
                kind: kind.into(),
                hash: if kind == "symlink" {
                    std::fs::read_link(path)?.to_string_lossy().into_owned()
                } else {
                    kind.into()
                },
                mode,
                blob: None,
            }));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() > 1 {
                return Ok(Some(FileState {
                    kind: "hardlink".into(),
                    hash: format!("{}:{}:{}", meta.ino(), meta.len(), meta.mtime_nsec()),
                    mode,
                    blob: None,
                }));
            }
        }
        if meta.len() > MAX_FILE {
            return Ok(Some(FileState {
                kind: "large".into(),
                hash: format!("{}:{:?}", meta.len(), meta.modified().ok()),
                mode,
                blob: None,
            }));
        }
        let bytes = std::fs::read(path)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(AppError::ValidationFailed(
                "Fichier modifié pendant la sauvegarde.".into(),
            ));
        }
        let hash = digest(&bytes);
        let mut blob = None;
        if save && *budget + bytes.len() <= MAX_CONTENT {
            private_directory(&self.root)?;
            let destination = self.root.join(&hash);
            if !destination.exists() {
                let mut temp = tempfile::NamedTempFile::new_in(&self.root)?;
                temp.write_all(&bytes)?;
                match temp.persist_noclobber(&destination) {
                    Ok(_) => {}
                    Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.error.into()),
                }
            }
            *budget += bytes.len();
            blob = Some(hash.clone());
        }
        Ok(Some(FileState {
            kind: "file".into(),
            hash,
            mode,
            blob,
        }))
    }
    fn capture(&self, root: &Path) -> AppResult<Snapshot> {
        let mut result = Snapshot {
            files: BTreeMap::new(),
            root: root_identity(root)?,
            complete: true,
            uncertain: BTreeSet::new(),
        };
        let mut pending = vec![root.to_path_buf()];
        let mut budget = 0;
        while let Some(dir) = pending.pop() {
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(_) => {
                    result.complete = false;
                    continue;
                }
            };
            for entry in entries {
                let entry = match entry {
                    Ok(e) => e,
                    Err(_) => {
                        result.complete = false;
                        continue;
                    }
                };
                if ignored(&entry.file_name().to_string_lossy()) {
                    continue;
                }
                if result.files.len() >= 50_000 {
                    result.complete = false;
                    break;
                }
                let path = entry.path();
                let Some(relative) = path
                    .strip_prefix(root)
                    .ok()
                    .and_then(|p| p.to_str())
                    .map(str::to_string)
                else {
                    result.complete = false;
                    continue;
                };
                match self.state(&path, true, &mut budget) {
                    Ok(Some(state)) => {
                        if state.kind == "directory" {
                            pending.push(path);
                        }
                        result.files.insert(relative, state);
                    }
                    Ok(None) => {}
                    Err(_) => result.complete = false,
                }
            }
        }
        Ok(result)
    }
    pub fn begin(
        &self,
        db: &Database,
        cid: &str,
        message_id: &str,
        task_id: Option<&str>,
        workspace: &Path,
    ) -> AppResult<String> {
        let workspace = workspace.canonicalize()?;
        let author: String = db.connection().query_row(
            "SELECT author FROM messages WHERE id=?1 AND conversation_id=?2",
            rusqlite::params![message_id, cid],
            |r| r.get(0),
        )?;
        if author != "user" {
            return Err(AppError::ValidationFailed(
                "Point de départ utilisateur requis.".into(),
            ));
        }
        let before = self.capture(&workspace)?;
        let app = crate::services::conversation::ConversationService::new()
            .get_by_id(db, cid)?
            .ok_or_else(|| AppError::NotFound("Conversation absente.".into()))?;
        let id = uuid::Uuid::new_v4().to_string();
        db.connection().execute("INSERT INTO bob_checkpoints(id,conversation_id,message_id,task_id,workspace,before_json,app_json,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",rusqlite::params![id,cid,message_id,task_id,workspace.to_string_lossy(),serde_json::to_string(&before)?,serde_json::to_string(&app)?,chrono::Utc::now().to_rfc3339()])?;
        Ok(id)
    }
    pub fn finish(&self, db: &Database, id: &str, capture: NativeCapture) -> AppResult<()> {
        let workspace = db.connection().query_row(
            "SELECT workspace FROM bob_checkpoints WHERE id=?1 AND state='pending'",
            [id],
            |r| r.get::<_, String>(0),
        );
        let workspace = match workspace {
            Ok(p) => p,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut after = self.capture(Path::new(&workspace))?;
        let before: String = db.connection().query_row(
            "SELECT before_json FROM bob_checkpoints WHERE id=?1",
            [id],
            |r| r.get(0),
        )?;
        let before: Snapshot = serde_json::from_str(&before)?;
        for path in before.files.keys().chain(after.files.keys()) {
            let start = before.files.get(path);
            let end = after.files.get(path);
            if same(start, end)
                || ((directory(start) || start.is_none()) && (directory(end) || end.is_none()))
            {
                continue;
            }
            let edits = capture
                .edits
                .iter()
                .filter(|edit| {
                    let candidate = if edit.path.starts_with("file://") {
                        url::Url::parse(&edit.path)
                            .ok()
                            .and_then(|u| u.to_file_path().ok())
                    } else {
                        Some(PathBuf::from(&edit.path))
                    };
                    let relative = candidate.and_then(|p| {
                        if p.is_absolute() {
                            p.canonicalize()
                                .ok()
                                .or_else(|| {
                                    Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?))
                                })
                                .and_then(|p| {
                                    p.strip_prefix(&workspace).ok().map(Path::to_path_buf)
                                })
                        } else {
                            Some(p)
                        }
                    });
                    relative.as_deref() == Some(Path::new(path))
                })
                .collect::<Vec<_>>();
            let mut expected = start.map(|f| f.hash.clone());
            let mut proven = !edits.is_empty();
            for edit in edits {
                if expected != edit.before {
                    proven = false;
                }
                expected = edit.after.clone();
            }
            if expected != end.map(|f| f.hash.clone()) {
                proven = false;
            }
            if !proven {
                after.uncertain.insert(path.clone());
            }
        }
        let native = capture
            .snapshot
            .filter(|n| n["version"] == 1 && n["tasks"].is_array());
        db.connection().execute(
            "UPDATE bob_checkpoints SET after_json=?1,native_json=?2,state='ready' WHERE id=?3",
            rusqlite::params![
                serde_json::to_string(&after)?,
                native.map(|n| n.to_string()),
                id
            ],
        )?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreFile {
    pub path: String,
    pub change_type: String,
    pub conflict: bool,
    pub reason: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreview {
    pub id: String,
    pub message_id: String,
    pub draft: String,
    pub files: Vec<RestoreFile>,
    pub available: bool,
    pub reason: Option<String>,
    pub messages_to_remove: u64,
    pub recovery_directory: String,
}
struct PlannedFile {
    path: String,
    target: Option<FileState>,
    expected: Option<FileState>,
}
pub struct PreparedRestore {
    pub preview: RestorePreview,
    pub workspace: PathBuf,
    pub native: Value,
    files: Vec<PlannedFile>,
    checkpoint_id: String,
    seq: i64,
    stamp: String,
    chat: String,
    app: Value,
    boundary: i64,
    attachments: Vec<String>,
}

fn chat_stamp(db: &Database, cid: &str) -> AppResult<String> {
    chat_stamp_connection(&db.connection(), cid)
}
fn chat_stamp_connection(conn: &rusqlite::Connection, cid: &str) -> AppResult<String> {
    let mut statement = conn.prepare(
        "SELECT id,content,created_at FROM messages WHERE conversation_id=?1 ORDER BY rowid",
    )?;
    let rows = statement
        .query_map([cid], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(digest(&serde_json::to_vec(&rows)?))
}

impl Store {
    pub fn targets(&self, db: &Database, cid: &str) -> AppResult<Vec<String>> {
        let conn = db.connection();
        let mut s=conn.prepare("SELECT DISTINCT c.message_id FROM bob_checkpoints c JOIN messages m ON m.id=c.message_id AND m.conversation_id=c.conversation_id WHERE c.conversation_id=?1 AND c.active=1 AND c.state='ready' AND c.native_json IS NOT NULL ORDER BY c.seq")?;
        let rows = s
            .query_map([cid], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
    fn build(&self, db: &Database, cid: &str, message_id: &str) -> AppResult<PreparedRestore> {
        let (id,seq,workspace,before,native,app):(String,i64,String,String,Option<String>,String)=db.connection().query_row("SELECT id,seq,workspace,before_json,native_json,app_json FROM bob_checkpoints WHERE conversation_id=?1 AND message_id=?2 AND active=1 ORDER BY seq LIMIT 1",rusqlite::params![cid,message_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(|_|AppError::NotFound("Aucun point de restauration disponible pour cet échange.".into()))?;
        let (boundary,draft,attachments):(i64,String,String)=db.connection().query_row("SELECT rowid,content,attachments FROM messages WHERE conversation_id=?1 AND id=?2 AND author='user'",rusqlite::params![cid,message_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let attachments: Value = serde_json::from_str(&attachments)?;
        let attachments = attachments
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| {
                a.get("stagedPath")
                    .or_else(|| a.get("path"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        let before: Snapshot = serde_json::from_str(&before)?;
        let workspace = PathBuf::from(workspace);
        let mut reason = None;
        if !before.complete || root_identity(&workspace)? != before.root {
            reason = Some("Le dossier du projet a changé ou le point est incomplet.".into());
        }
        let native: Value = native
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or(Value::Null);
        if native.is_null() {
            reason = Some("L’historique natif n’a pas été sauvegardé pour cet échange.".into());
        }
        let rows = {
            let conn = db.connection();
            let mut s=conn.prepare("SELECT before_json,after_json FROM bob_checkpoints WHERE conversation_id=?1 AND active=1 AND seq>=?2 ORDER BY seq")?;
            let rows = s
                .query_map(rusqlite::params![cid, seq], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        let mut changed = BTreeSet::new();
        let mut transitions = vec![];
        for (start, end) in rows {
            let start: Snapshot = serde_json::from_str(&start)?;
            let Some(end) = end else {
                reason = Some("Un échange n’a pas de point de fin fiable.".into());
                continue;
            };
            let end: Snapshot = serde_json::from_str(&end)?;
            if !start.complete
                || !end.complete
                || start.root != before.root
                || end.root != before.root
            {
                reason = Some("Un point intermédiaire est incomplet.".into());
            }
            for path in start.files.keys().chain(end.files.keys()) {
                let a = start.files.get(path);
                let b = end.files.get(path);
                if !same(a, b) && !((directory(a) || a.is_none()) && (directory(b) || b.is_none()))
                {
                    changed.insert(path.clone());
                }
            }
            transitions.push((start, end));
        }
        let mut files = vec![];
        let mut planned = vec![];
        let mut stamp_rows = vec![];
        for path in changed {
            let target = before.files.get(&path).cloned();
            let mut previous = before.files.get(&path);
            let mut gap = false;
            for (start, end) in &transitions {
                if !same(previous, start.files.get(&path)) {
                    gap = true;
                }
                previous = end.files.get(&path);
            }
            if transitions
                .iter()
                .any(|(_, end)| end.uncertain.contains(&path))
            {
                gap = true;
            }
            let expected = previous.cloned();
            let current =
                checked_path(&workspace, &path).and_then(|p| self.state(&p, false, &mut 0));
            let mut conflict = gap;
            let mut why=gap.then(||"Modification personnelle ou changement non attribuable aux outils de fichiers Bob détecté.".to_string());
            match current {
                Ok(current) => {
                    stamp_rows.push(json!([path, current]));
                    if same(current.as_ref(), target.as_ref()) {
                        continue;
                    }
                    if !same(current.as_ref(), expected.as_ref()) {
                        conflict = true;
                        why = Some("Le fichier a été modifié depuis le dernier échange.".into());
                    }
                    if target
                        .as_ref()
                        .is_some_and(|s| s.kind != "file" || s.blob.is_none())
                        || expected.as_ref().is_some_and(|s| s.kind != "file")
                    {
                        conflict = true;
                        why = Some(
                            "Type de fichier ou contenu non restaurable dans ce point.".into(),
                        );
                    }
                }
                Err(_) => {
                    conflict = true;
                    why = Some("Chemin inaccessible ou lien symbolique modifié.".into());
                    stamp_rows.push(json!([path, "inaccessible"]));
                }
            }
            files.push(RestoreFile {
                path: path.clone(),
                change_type: if target.is_none() {
                    "delete"
                } else if expected.is_none() {
                    "recreate"
                } else {
                    "restore"
                }
                .into(),
                conflict,
                reason: why,
            });
            planned.push(PlannedFile {
                path,
                target,
                expected,
            });
        }
        let messages: u64 = db.connection().query_row(
            "SELECT count(*) FROM messages WHERE conversation_id=?1 AND rowid>=?2",
            rusqlite::params![cid, boundary],
            |r| r.get(0),
        )?;
        let chat = chat_stamp(db, cid)?;
        let stamp = digest(&serde_json::to_vec(&json!([seq, chat, stamp_rows]))?);
        let preview = RestorePreview {
            id: String::new(),
            message_id: message_id.into(),
            draft,
            available: reason.is_none() && !files.iter().any(|f| f.conflict),
            reason,
            files,
            messages_to_remove: messages,
            recovery_directory: workspace
                .join(".bob-work/restore-recovery")
                .to_string_lossy()
                .into_owned(),
        };
        Ok(PreparedRestore {
            preview,
            workspace,
            native,
            files: planned,
            checkpoint_id: id,
            seq,
            stamp,
            chat,
            app: serde_json::from_str(&app)?,
            boundary,
            attachments,
        })
    }
    pub fn preview(&self, db: &Database, cid: &str, message_id: &str) -> AppResult<RestorePreview> {
        let mut prepared = self.build(db, cid, message_id)?;
        let id = uuid::Uuid::new_v4().to_string();
        prepared.preview.id = id.clone();
        db.connection().execute("INSERT INTO bob_restore_plans(id,conversation_id,checkpoint_id,stamp,created_at) VALUES (?1,?2,?3,?4,?5)",rusqlite::params![id,cid,prepared.checkpoint_id,prepared.stamp,chrono::Utc::now().to_rfc3339()])?;
        Ok(prepared.preview)
    }
    pub fn prepare_apply(
        &self,
        db: &Database,
        cid: &str,
        plan_id: &str,
    ) -> AppResult<PreparedRestore> {
        let (message,stamp,date):(String,String,String)=db.connection().query_row("SELECT c.message_id,p.stamp,p.created_at FROM bob_restore_plans p JOIN bob_checkpoints c ON c.id=p.checkpoint_id WHERE p.id=?1 AND p.conversation_id=?2 AND p.used=0",rusqlite::params![plan_id,cid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let age = chrono::DateTime::parse_from_rfc3339(&date)
            .map_err(|_| AppError::ValidationFailed("Aperçu invalide.".into()))?;
        if chrono::Utc::now().signed_duration_since(age).num_minutes() > 10 {
            return Err(AppError::ValidationFailed(
                "L’aperçu a expiré ; actualisez-le.".into(),
            ));
        }
        let mut prepared = self.build(db, cid, &message)?;
        prepared.preview.id = plan_id.into();
        if !prepared.preview.available || prepared.stamp != stamp {
            return Err(AppError::PermissionDenied("Le projet ou la conversation a changé. Actualisez l’aperçu ; aucune restauration n’a été appliquée.".into()));
        }
        Ok(prepared)
    }

    pub fn apply_prepared(
        &self,
        db: &Database,
        cid: &str,
        plan_id: &str,
    ) -> AppResult<RestoreResult> {
        // Rebuild the confirmed preview immediately before writing any files.
        let plan = self.prepare_apply(db, cid, plan_id)?;
        let recovery = checked_path(
            &plan.workspace,
            &format!(".bob-work/restore-recovery/{}", uuid::Uuid::new_v4()),
        )?;
        private_directory(&plan.workspace.join(".bob-work"))?;
        private_directory(&plan.workspace.join(".bob-work/restore-recovery"))?;
        private_directory(&recovery)?;
        let mut written = vec![];
        let work = (|| -> AppResult<RestoreResult> {
            for (index, file) in plan.files.iter().enumerate() {
                let path = checked_path(&plan.workspace, &file.path)?;
                let current = self.state(&path, false, &mut 0)?;
                if !same(current.as_ref(), file.expected.as_ref()) {
                    return Err(AppError::PermissionDenied(
                        "Modification intervenue pendant la restauration ; opération arrêtée."
                            .into(),
                    ));
                }
                let mut staged = if let Some(target) = &file.target {
                    let blob = target
                        .blob
                        .as_ref()
                        .ok_or_else(|| AppError::NotFound("Copie de fichier absente.".into()))?;
                    if blob != &target.hash
                        || blob.len() != 64
                        || !blob.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        return Err(AppError::Security("Copie de restauration invalide.".into()));
                    }
                    let source = self.root.join(blob);
                    if source.symlink_metadata()?.file_type().is_symlink() {
                        return Err(AppError::Security("Copie symbolique refusée.".into()));
                    }
                    let bytes = std::fs::read(source)?;
                    if digest(&bytes) != target.hash {
                        return Err(AppError::Security(
                            "Copie de restauration endommagée.".into(),
                        ));
                    }
                    let parent = path
                        .parent()
                        .ok_or_else(|| AppError::Security("Dossier absent.".into()))?;
                    std::fs::create_dir_all(parent)?;
                    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
                    temp.write_all(&bytes)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        temp.as_file()
                            .set_permissions(std::fs::Permissions::from_mode(target.mode))?;
                    }
                    Some(temp)
                } else {
                    None
                };
                let backup = if current.is_some() {
                    let backup = recovery.join(format!("original-{index}"));
                    std::fs::rename(&path, &backup)?;
                    Some(backup)
                } else {
                    None
                };
                written.push(WrittenFile {
                    path: path.clone(),
                    backup: backup.clone(),
                    written: file.target.clone(),
                });
                // Rename captures the actual old inode. Detect edits racing the
                // earlier hash check before installing a replacement.
                if let Some(backup) = &backup {
                    if !same(
                        self.state(backup, false, &mut 0)?.as_ref(),
                        file.expected.as_ref(),
                    ) {
                        return Err(AppError::PermissionDenied("Une modification personnelle a été capturée dans la copie de sécurité. Restauration arrêtée.".into()));
                    }
                }
                if let Some(temp) = staged.take() {
                    temp.persist_noclobber(&path).map_err(|e| {
                        AppError::Io(format!(
                            "Le fichier a été recréé pendant la restauration : {}",
                            e.error
                        ))
                    })?;
                }
            }
            if chat_stamp(db, cid)? != chat_stamp_for_plan(db, cid, &plan)? {
                return Err(AppError::PermissionDenied(
                    "La conversation a changé pendant la restauration.".into(),
                ));
            }
            let mut connection = db.connection();
            let tx =
                connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if chat_stamp_connection(&tx, cid)? != plan.chat {
                return Err(AppError::PermissionDenied(
                    "La conversation a changé avant validation ; restauration annulée.".into(),
                ));
            }
            let count: u64 = tx.query_row(
                "SELECT count(*) FROM messages WHERE conversation_id=?1 AND rowid>=?2",
                rusqlite::params![cid, plan.boundary],
                |r| r.get(0),
            )?;
            tx.execute(
                "DELETE FROM messages WHERE conversation_id=?1 AND rowid>=?2",
                rusqlite::params![cid, plan.boundary],
            )?;
            tx.execute(
                "UPDATE tasks SET resumable=0 WHERE conversation_id=?1",
                [cid],
            )?;
            tx.execute("UPDATE tasks SET state='cancelled',bob_process_id=NULL WHERE conversation_id=?1 AND (id IN (SELECT task_id FROM bob_checkpoints WHERE conversation_id=?1 AND active=1 AND seq>=?2) OR state IN ('queued','awaiting_approval','running','planning'))",rusqlite::params![cid,plan.seq])?;
            tx.execute("UPDATE approvals SET decision='denied',decided_by='conversation_restore' WHERE decision='pending' AND task_id IN (SELECT id FROM tasks WHERE conversation_id=?1)",[cid])?;
            let now = chrono::Utc::now().to_rfc3339();
            tx.execute("UPDATE conversations SET bob_context_state=?1,summary=?2,plan_activities=?3,bob_mode=?4,date=?5 WHERE id=?6",rusqlite::params![plan.app["bobContextState"].to_string(),plan.app["summary"].as_str(),plan.app["planActivities"].to_string(),plan.app["bobMode"].as_str(),now,cid])?;
            let has_history = plan.native["tasks"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|task| {
                    task["messages"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|message| message["role"] == "user")
                });
            if has_history {
                let native_id = format!("bwrestore_{}", uuid::Uuid::new_v4());
                tx.execute("INSERT INTO bob_restore_contexts(token,conversation_id,snapshot_json,created_at) VALUES (?1,?2,?3,?4)",rusqlite::params![native_id,cid,plan.native.to_string(),now])?;
                tx.execute("INSERT INTO tasks(id,objective,conversation_id,mode,state,resumable,shell_task_id,created_at,updated_at) VALUES (?1,'Conversation restaurée',?2,?3,'completed',1,?4,?5,?5)",rusqlite::params![format!("task_restore_{}",uuid::Uuid::new_v4()),cid,plan.app["bobMode"].as_str(),native_id,now])?;
            }
            tx.execute("UPDATE bob_checkpoints SET active=0 WHERE conversation_id=?1 AND active=1 AND seq>=?2",rusqlite::params![cid,plan.seq])?;
            tx.execute(
                "UPDATE bob_restore_plans SET used=1 WHERE conversation_id=?1",
                [cid],
            )?;
            tx.commit()?;
            Ok(RestoreResult {
                draft: plan.preview.draft.clone(),
                mode: plan.app["bobMode"].as_str().map(str::to_string),
                attachment_paths: plan.attachments.clone(),
                restored_files: written.len(),
                deleted_messages: count,
                recovery_directory: recovery.to_string_lossy().into_owned(),
            })
        })();
        match work {
            Ok(result) => {
                let _=std::fs::write(recovery.join("journal.json"),json!({"state":"committed","conversationId":cid,"messageId":plan.preview.message_id,"files":plan.preview.files}).to_string());
                Ok(result)
            }
            Err(error) => {
                let clean = self.rollback(&written, &recovery);
                let _=std::fs::write(recovery.join("journal.json"),json!({"state":if clean {"rolled_back"}else{"manual_recovery_required"},"files":plan.preview.files}).to_string());
                Err(AppError::PermissionDenied(format!(
                    "{error} Les versions sauvegardées sont conservées dans {}{}",
                    recovery.display(),
                    if clean {
                        "."
                    } else {
                        ". Une modification concurrente a été préservée ; vérifiez les fichiers avant de poursuivre."
                    }
                )))
            }
        }
    }
    fn rollback(&self, written: &[WrittenFile], recovery: &Path) -> bool {
        let mut clean = true;
        for (index, file) in written.iter().enumerate().rev() {
            let current = match self.state(&file.path, false, &mut 0) {
                Ok(s) => s,
                Err(_) => {
                    clean = false;
                    continue;
                }
            };
            if current.is_some() {
                if !same(current.as_ref(), file.written.as_ref()) {
                    clean = false;
                    continue;
                }
                let captured = recovery.join(format!("replacement-{index}"));
                if std::fs::rename(&file.path, &captured).is_err() {
                    clean = false;
                    continue;
                }
                if !same(
                    self.state(&captured, false, &mut 0).ok().flatten().as_ref(),
                    file.written.as_ref(),
                ) {
                    let _ = move_exclusive(&captured, &file.path);
                    clean = false;
                    continue;
                }
            }
            if let Some(backup) = &file.backup {
                if move_exclusive(backup, &file.path).is_err() {
                    clean = false;
                }
            }
        }
        clean
    }
}

pub fn take_restore_context(
    db: &Database,
    cid: &str,
    token: Option<&str>,
) -> AppResult<Option<Value>> {
    let Some(token) = token.filter(|t| t.starts_with("bwrestore_")) else {
        return Ok(None);
    };
    let data: String = db.connection().query_row(
        "SELECT snapshot_json FROM bob_restore_contexts WHERE token=?1 AND conversation_id=?2",
        rusqlite::params![token, cid],
        |r| r.get(0),
    )?;
    Ok(Some(serde_json::from_str(&data)?))
}

// The preview stamp already includes the complete chat. This helper extracts
// a fresh comparison through a rebuild without touching a plan or any file.
fn chat_stamp_for_plan(db: &Database, cid: &str, plan: &PreparedRestore) -> AppResult<String> {
    let connection = db.connection();
    let valid:bool=connection.query_row("SELECT EXISTS(SELECT 1 FROM bob_restore_plans WHERE id=?1 AND conversation_id=?2 AND stamp=?3 AND used=0)",rusqlite::params![plan.preview.id,cid,plan.stamp],|r|r.get(0))?;
    if !valid {
        return Err(AppError::PermissionDenied(
            "Cet aperçu n’est plus valide.".into(),
        ));
    }
    drop(connection);
    // Saved separately in PreparedRestore below to detect edits during writes.
    Ok(plan.chat.clone())
}
struct WrittenFile {
    path: PathBuf,
    backup: Option<PathBuf>,
    written: Option<FileState>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub draft: String,
    pub mode: Option<String>,
    pub attachment_paths: Vec<String>,
    pub restored_files: usize,
    pub deleted_messages: u64,
    pub recovery_directory: String,
}

#[cfg(target_os = "macos")]
fn move_exclusive(source: &Path, destination: &Path) -> AppResult<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let source = CString::new(source.as_os_str().as_bytes())
        .map_err(|_| AppError::Security("Chemin invalide.".into()))?;
    let destination = CString::new(destination.as_os_str().as_bytes())
        .map_err(|_| AppError::Security("Chemin invalide.".into()))?;
    let result = unsafe {
        libc::renameatx_np(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    if result != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn move_exclusive(source: &Path, destination: &Path) -> AppResult<()> {
    std::fs::hard_link(source, destination)?;
    std::fs::remove_file(source)?;
    Ok(())
}

pub struct CaptureGuard<R: tauri::Runtime> {
    app: tauri::AppHandle<R>,
    store: Store,
    id: String,
    native: NativeHandle,
}
impl<R: tauri::Runtime> CaptureGuard<R> {
    pub fn begin(
        app: &tauri::AppHandle<R>,
        cid: &str,
        message_id: Option<&str>,
        task_id: Option<&str>,
        workspace: Option<&str>,
    ) -> AppResult<Option<Self>> {
        use tauri::Manager;
        let (Some(message), Some(workspace)) = (message_id, workspace) else {
            return Ok(None);
        };
        let data = app
            .path()
            .app_data_dir()
            .map_err(|e| AppError::Io(e.to_string()))?;
        let store = Store::new(&data, cid)?;
        let db = app.state::<Database>();
        let id = store.begin(&db, cid, message, task_id, Path::new(workspace))?;
        Ok(Some(Self {
            app: app.clone(),
            store,
            id,
            native: Default::default(),
        }))
    }
    pub fn native_capture(&self) -> NativeHandle {
        self.native.clone()
    }
}
impl<R: tauri::Runtime> Drop for CaptureGuard<R> {
    fn drop(&mut self) {
        use tauri::Manager;
        let capture = std::mem::take(&mut *self.native.lock().unwrap());
        let db = self.app.state::<Database>();
        if let Err(error) = self.store.finish(&db, &self.id, capture) {
            tracing::warn!("Checkpoint unavailable: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture {
        db: Database,
        workspace: tempfile::TempDir,
        _data: tempfile::TempDir,
        store: Store,
    }
    impl Fixture {
        fn new() -> Self {
            let db = Database::new_in_memory().unwrap();
            db.run_migrations().unwrap();
            db.connection().execute_batch("INSERT INTO conversations(id,title,date) VALUES ('chat','Title','2026-12-29'),('other','Other','2026-12-29'); INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES ('seed','chat','user','Previous request','1'),('answer','chat','assistant','Previous answer','2');").unwrap();
            let workspace = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            let store = Store::new(data.path(), "chat").unwrap();
            Self {
                db,
                workspace,
                _data: data,
                store,
            }
        }
        fn message(&self, id: &str) {
            self.db.connection().execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES (?1,'chat','user',?1,?1)",[id]).unwrap();
        }
        fn begin(&self, message: &str) -> String {
            self.message(message);
            self.store
                .begin(&self.db, "chat", message, None, self.workspace.path())
                .unwrap()
        }
        fn finish(&self, id: &str, edits: &[(&str, Option<&str>, Option<&str>)]) {
            let mut capture = NativeCapture {
                snapshot: Some(
                    json!({"version":1,"tasks":[{"messages":[{"role":"user","data":{"content":"Previous request"}}]}]}),
                ),
                ..Default::default()
            };
            for (path, before, after) in edits {
                capture.edits.push(EditProof {
                    path: self
                        .workspace
                        .path()
                        .join(path)
                        .to_string_lossy()
                        .into_owned(),
                    before: before.map(|s| digest(s.as_bytes())),
                    after: after.map(|s| digest(s.as_bytes())),
                });
            }
            self.store.finish(&self.db, id, capture).unwrap();
        }
        fn write(&self, path: &str, content: &str) {
            std::fs::write(self.workspace.path().join(path), content).unwrap();
        }
        fn read(&self, path: &str) -> String {
            std::fs::read_to_string(self.workspace.path().join(path)).unwrap()
        }
        fn setup_edit(&self) -> String {
            self.write("code.txt", "original");
            let id = self.begin("turn1");
            self.write("code.txt", "bob");
            self.finish(&id, &[("code.txt", Some("original"), Some("bob"))]);
            id
        }
    }

    #[test]
    fn restoring_rewinds_files_messages_and_native_resume_without_touching_other_data() {
        let f = Fixture::new();
        f.setup_edit();
        f.db.connection().execute_batch("INSERT INTO tasks(id,objective,conversation_id,mode,state,resumable,shell_task_id,created_at,updated_at) VALUES ('old-task','Undone work','chat','agent','completed',1,'native-old','1','2'); UPDATE bob_checkpoints SET task_id='old-task';").unwrap();
        f.write("personal.txt", "keep me");
        f.db.connection().execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES ('reply','chat','assistant','Done','z')",[]).unwrap();
        let preview = f.store.preview(&f.db, "chat", "turn1").unwrap();
        assert!(preview.available, "{:?}", preview.files);
        assert_eq!(preview.files.len(), 1);
        let result = f.store.apply_prepared(&f.db, "chat", &preview.id).unwrap();
        assert_eq!(f.read("code.txt"), "original");
        assert_eq!(f.read("personal.txt"), "keep me");
        assert_eq!(result.deleted_messages, 2);
        assert!(Path::new(&result.recovery_directory)
            .join("original-0")
            .exists());
        let token = crate::services::task::TaskService::new()
            .latest_resumable_shell_task_id(&f.db, "chat")
            .unwrap()
            .unwrap();
        assert!(take_restore_context(&f.db, "chat", Some(&token))
            .unwrap()
            .is_some());
        assert!(take_restore_context(&f.db, "other", Some(&token)).is_err());
        assert_eq!(
            f.db.connection()
                .query_row(
                    "SELECT title FROM conversations WHERE id='other'",
                    [],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "Other"
        );
        assert!(f.store.targets(&f.db, "chat").unwrap().is_empty());
        for bob_runtime in [false, true] {
            assert!(
                crate::services::task_resolver::TaskResolver::new()
                    .resolve_for_resume(&f.db, "old-task", "chat", bob_runtime)
                    .is_err(),
                "An undone task must never reintroduce its stale context through another runtime"
            );
        }
    }

    #[test]
    fn manual_edits_before_or_after_preview_never_get_overwritten() {
        let f = Fixture::new();
        f.setup_edit();
        let preview = f.store.preview(&f.db, "chat", "turn1").unwrap();
        assert!(preview.available);
        f.write("code.txt", "my personal edit");
        assert!(f.store.apply_prepared(&f.db, "chat", &preview.id).is_err());
        assert_eq!(f.read("code.txt"), "my personal edit");
        let preview = f.store.preview(&f.db, "chat", "turn1").unwrap();
        assert!(!preview.available);
        assert!(preview.files[0].conflict);
        assert_eq!(
            f.db.connection()
                .query_row("SELECT count(*) FROM messages WHERE id='turn1'", [], |r| {
                    r.get::<_, u64>(0)
                })
                .unwrap(),
            1
        );
    }

    #[test]
    fn manual_edits_between_exchanges_are_preserved_by_a_more_recent_checkpoint() {
        let f = Fixture::new();
        f.setup_edit();
        f.write("code.txt", "personal baseline");
        let id = f.begin("turn2");
        f.write("code.txt", "bob2");
        f.finish(
            &id,
            &[("code.txt", Some("personal baseline"), Some("bob2"))],
        );
        assert!(!f.store.preview(&f.db, "chat", "turn1").unwrap().available);
        let recent = f.store.preview(&f.db, "chat", "turn2").unwrap();
        assert!(recent.available, "{:?}", recent.files);
        f.store.apply_prepared(&f.db, "chat", &recent.id).unwrap();
        assert_eq!(f.read("code.txt"), "personal baseline");
    }

    #[test]
    fn manual_edits_during_an_exchange_and_unattributed_command_changes_are_blocked() {
        let f = Fixture::new();
        f.write("code.txt", "original");
        let id = f.begin("turn1");
        f.write("code.txt", "personal");
        f.write("code.txt", "bob");
        f.finish(&id, &[("code.txt", Some("personal"), Some("bob"))]);
        assert!(!f.store.preview(&f.db, "chat", "turn1").unwrap().available);
        let g = Fixture::new();
        g.write("code.txt", "original");
        let id = g.begin("turn1");
        g.write("code.txt", "command changed");
        g.finish(&id, &[]);
        assert!(!g.store.preview(&g.db, "chat", "turn1").unwrap().available);
    }

    #[test]
    fn created_and_deleted_files_restore_correctly_and_db_failure_rolls_files_back() {
        let f = Fixture::new();
        f.write("gone.txt", "old");
        let id = f.begin("turn1");
        std::fs::remove_file(f.workspace.path().join("gone.txt")).unwrap();
        f.write("new.txt", "new");
        f.finish(
            &id,
            &[
                ("gone.txt", Some("old"), None),
                ("new.txt", None, Some("new")),
            ],
        );
        let preview = f.store.preview(&f.db, "chat", "turn1").unwrap();
        assert!(preview.available, "{:?}", preview.files);
        f.db.connection().execute_batch("CREATE TRIGGER fail_restore BEFORE DELETE ON messages BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
        assert!(f.store.apply_prepared(&f.db, "chat", &preview.id).is_err());
        assert!(!f.workspace.path().join("gone.txt").exists());
        assert_eq!(f.read("new.txt"), "new");
        f.db.connection()
            .execute_batch("DROP TRIGGER fail_restore;")
            .unwrap();
        let preview = f.store.preview(&f.db, "chat", "turn1").unwrap();
        f.store.apply_prepared(&f.db, "chat", &preview.id).unwrap();
        assert_eq!(f.read("gone.txt"), "old");
        assert!(!f.workspace.path().join("new.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_new_messages_after_preview_invalidate_restoration() {
        let f = Fixture::new();
        f.setup_edit();
        let preview = f.store.preview(&f.db, "chat", "turn1").unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(outside.path(), "outside personal").unwrap();
        std::fs::remove_file(f.workspace.path().join("code.txt")).unwrap();
        std::os::unix::fs::symlink(outside.path(), f.workspace.path().join("code.txt")).unwrap();
        assert!(f.store.apply_prepared(&f.db, "chat", &preview.id).is_err());
        assert_eq!(
            std::fs::read_to_string(outside.path()).unwrap(),
            "outside personal"
        );
        let g = Fixture::new();
        g.setup_edit();
        let preview = g.store.preview(&g.db, "chat", "turn1").unwrap();
        g.message("new user message");
        assert!(g.store.apply_prepared(&g.db, "chat", &preview.id).is_err());
        assert_eq!(g.read("code.txt"), "bob");
    }
}
