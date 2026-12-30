//! Durable ACP history for the existing temporary-HOME macOS envelope.
//! Only the native SQLite history is copied, never HOME settings or credentials.
use crate::error::{AppError, AppResult};
use std::path::{Path, PathBuf};

pub struct HistoryStore {
    path: PathBuf,
}

fn database(home: &Path) -> PathBuf {
    let directory = if std::env::var("NODE_ENV").as_deref() == Ok("development") {
        "dev-db"
    } else {
        "db"
    };
    home.join(".bob").join(directory).join("bob.db")
}

impl HistoryStore {
    pub fn new(app_data: &Path, conversation_id: &str) -> AppResult<Self> {
        if conversation_id.is_empty() || conversation_id.len() > 120 {
            return Err(AppError::ValidationFailed(
                "Identifiant de conversation ACP invalide.".into(),
            ));
        }
        let name = conversation_id
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(Self {
            path: app_data
                .join("bob-acp-history")
                .join(format!("{name}.sqlite")),
        })
    }

    pub fn restore_into(&self, home: &Path) -> AppResult<()> {
        if !self.path.exists() {
            return Ok(());
        }
        if self.path.symlink_metadata()?.file_type().is_symlink() {
            return Err(AppError::Security(
                "Historique ACP : lien symbolique refusé.".into(),
            ));
        }
        backup(&self.path, &database(home))
    }

    pub fn save_from(
        &self,
        db: &crate::db::Database,
        conversation_id: &str,
        home: &Path,
    ) -> AppResult<()> {
        // Deleting a conversation during a turn must not recreate its history.
        if crate::services::conversation::ConversationService::new()
            .get_by_id(db, conversation_id)?
            .is_none()
        {
            return self.remove();
        }
        let source = database(home);
        if !source.exists() {
            return Ok(());
        }
        let source = source.canonicalize()?;
        if !source.starts_with(home.canonicalize()?) {
            return Err(AppError::Security(
                "Historique ACP hors du HOME isolé : sauvegarde refusée.".into(),
            ));
        }
        backup(&source, &self.path)
    }

    pub fn remove(&self) -> AppResult<()> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

fn backup(source: &Path, destination: &Path) -> AppResult<()> {
    let directory = destination
        .parent()
        .ok_or_else(|| AppError::ValidationFailed("Dossier d’historique ACP absent.".into()))?;
    std::fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))?;
    }
    let source =
        rusqlite::Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let temporary = tempfile::NamedTempFile::new_in(directory)?;
    let mut target = rusqlite::Connection::open(temporary.path())?;
    rusqlite::backup::Backup::new(&source, &mut target)?.run_to_completion(
        64,
        std::time::Duration::from_millis(5),
        None,
    )?;
    // Process-bound requests and locks cannot survive a transport restart.
    // Keep editor history but remove global key/value settings or credentials.
    target.execute_batch("PRAGMA secure_delete=ON;")?;
    for table in ["key_value_store", "task_pending_approvals"] {
        let exists: bool = target.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )?;
        if exists {
            target.execute_batch(if table == "key_value_store" {
                "DELETE FROM key_value_store WHERE substr(key,1,14) != 'editorSession:';"
            } else {
                "DELETE FROM task_pending_approvals;"
            })?;
        }
    }
    let columns = target
        .prepare("PRAGMA table_info(tasks)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if [
        "locked_by",
        "lock_lease_until",
        "stop_requested_at",
        "status",
    ]
    .iter()
    .all(|column| columns.iter().any(|c| c == column))
    {
        target.execute_batch("UPDATE tasks SET locked_by=NULL,lock_lease_until=NULL,stop_requested_at=NULL,status=CASE WHEN status IN ('running','compacting') THEN 'active' ELSE status END;")?;
    }
    target.execute_batch("VACUUM;")?;
    drop(target);
    temporary
        .persist(destination)
        .map_err(|error| AppError::Io(error.error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Native SQLite schema created by unmodified Bob 2.2; set BOB_WORK_ACP_HISTORY_FIXTURE and BOB_WORK_NATIVE_PROBE_NODE."]
    fn official_22_history_remains_readable_by_node_after_save_and_restore() {
        let fixture = std::env::var("BOB_WORK_ACP_HISTORY_FIXTURE").unwrap();
        let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
        let app_data = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let next = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(database(home.path()).parent().unwrap()).unwrap();
        std::fs::copy(fixture, database(home.path())).unwrap();
        let native = rusqlite::Connection::open(database(home.path())).unwrap();
        native.execute("INSERT INTO tasks(id,project_id,directory,created_at,updated_at) VALUES ('native-task','file:///test','/test',1,1)",[]).unwrap();
        drop(native);
        let db = crate::db::Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        db.connection()
            .execute(
                "INSERT INTO conversations (id,title,date) VALUES ('chat','ACP','2026-12-29')",
                [],
            )
            .unwrap();
        let history = HistoryStore::new(app_data.path(), "chat").unwrap();
        history.save_from(&db, "chat", home.path()).unwrap();
        history.restore_into(next.path()).unwrap();
        let result=std::process::Command::new(node).args(["--input-type=module","-e","import {DatabaseSync} from 'node:sqlite'; const db=new DatabaseSync(process.argv[1],{readOnly:true}); if(db.prepare(\"SELECT id FROM tasks WHERE id='native-task'\").get()?.id!=='native-task')process.exit(2); db.close();"])
            .arg(database(next.path())).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    #[test]
    fn macos_history_survives_a_new_private_home_without_copying_configuration() {
        let app_data = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let next = tempfile::tempdir().unwrap();
        let db = crate::db::Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        db.connection()
            .execute(
                "INSERT INTO conversations (id,title,date) VALUES ('chat','ACP','2026-12-29')",
                [],
            )
            .unwrap();
        let history = HistoryStore::new(app_data.path(), "chat").unwrap();
        std::fs::create_dir_all(database(first.path()).parent().unwrap()).unwrap();
        std::fs::write(first.path().join(".bob/settings.json"), "private config").unwrap();
        let native = rusqlite::Connection::open(database(first.path())).unwrap();
        native.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE tasks(id TEXT,status TEXT,locked_by TEXT,lock_lease_until INTEGER,stop_requested_at INTEGER); INSERT INTO tasks VALUES ('same-native-task','running','old-process',123,456); CREATE TABLE key_value_store(key TEXT,value_json TEXT); INSERT INTO key_value_store VALUES ('auth.secret','do-not-copy'); CREATE TABLE task_pending_approvals(id TEXT); INSERT INTO task_pending_approvals VALUES ('old-request');").unwrap();
        history.save_from(&db, "chat", first.path()).unwrap();
        history.restore_into(next.path()).unwrap();
        assert!(crate::services::bob_protections::shell_history_has_task(
            next.path(),
            "same-native-task"
        ));
        assert!(!next.path().join(".bob/settings.json").exists());
        let restored = rusqlite::Connection::open(database(next.path())).unwrap();
        assert_eq!(
            restored
                .query_row("SELECT count(*) FROM key_value_store", [], |r| r
                    .get::<_, u64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            restored
                .query_row("SELECT count(*) FROM task_pending_approvals", [], |r| r
                    .get::<_, u64>(0))
                .unwrap(),
            0
        );
        assert_eq!(restored.query_row("SELECT status FROM tasks WHERE locked_by IS NULL AND stop_requested_at IS NULL",[],|r|r.get::<_,String>(0)).unwrap(),"active");
        assert_eq!(
            std::fs::read_to_string(first.path().join(".bob/settings.json")).unwrap(),
            "private config"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&history.path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        db.connection()
            .execute("DELETE FROM conversations WHERE id='chat'", [])
            .unwrap();
        history.save_from(&db, "chat", first.path()).unwrap();
        assert!(!history.path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn sandbox_cannot_make_the_parent_copy_an_external_database() {
        let app_data = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let db = crate::db::Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        db.connection()
            .execute(
                "INSERT INTO conversations (id,title,date) VALUES ('chat','ACP','2026-12-29')",
                [],
            )
            .unwrap();
        let external = outside.path().join("private.sqlite");
        rusqlite::Connection::open(&external)
            .unwrap()
            .execute_batch("CREATE TABLE secret(value TEXT);")
            .unwrap();
        std::fs::create_dir_all(database(home.path()).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&external, database(home.path())).unwrap();
        let history = HistoryStore::new(app_data.path(), "../../chat").unwrap();
        assert!(history.save_from(&db, "chat", home.path()).is_err());
        assert!(!history.path.exists());
        assert!(history.path.starts_with(app_data.path()));
    }
}
