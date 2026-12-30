//! Durable mobile delegation receipts. A lost HTTP reply never authorizes replay.
use crate::{db::Database, error::{AppError, AppResult}};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"
CREATE TABLE delegated_work_host (id INTEGER PRIMARY KEY CHECK(id=1), host_id TEXT NOT NULL);
INSERT INTO delegated_work_host VALUES (1,lower(hex(randomblob(16))));
CREATE TABLE delegated_work (
 id TEXT PRIMARY KEY, request_json TEXT NOT NULL,
 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 task_id TEXT, phase TEXT NOT NULL, error TEXT, created_at TEXT NOT NULL
);
CREATE INDEX delegated_work_conversation ON delegated_work(conversation_id);
"#;

pub fn host_id(db:&Database)->AppResult<String>{Ok(db.connection().query_row("SELECT host_id FROM delegated_work_host WHERE id=1",[],|r|r.get(0))?)}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub struct WorkRequest { pub prompt: String, pub mode: String, pub resume_of: Option<String> }

#[derive(Debug, Clone)]
pub struct Receipt { pub id: String, pub conversation_id: String, pub task_id: Option<String>, pub phase: String, pub request: WorkRequest, pub error: Option<String> }

fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 80 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c==b'-' || c==b'_') }

pub fn get(db: &Database, id: &str) -> AppResult<Receipt> {
    let row = db.connection().query_row("SELECT conversation_id,task_id,phase,request_json,error FROM delegated_work WHERE id=?1", [id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,Option<String>>(4)?))).optional()?;
    let (conversation_id,task_id,phase,request,error)=row.ok_or_else(||AppError::NotFound("Travail confié introuvable".into()))?;
    let request=serde_json::from_str(&request).map_err(|_|AppError::Database("Reçu de travail invalide".into()))?;
    Ok(Receipt{id:id.into(),conversation_id,task_id,phase,request,error})
}

/// The reservation and dedicated conversation are committed before launch.
pub fn reserve(db: &Database, id: &str, mut input: WorkRequest) -> AppResult<(Receipt,bool)> {
    input.prompt=input.prompt.trim().to_string();
    if !valid_id(id) || input.prompt.is_empty() || input.prompt.len()>32000 || !matches!(input.mode.as_str(),"agent"|"ask"|"plan") || input.resume_of.as_deref().is_some_and(|id|!valid_id(id)) { return Err(AppError::ValidationFailed("Demande de travail invalide".into())); }
    let encoded=serde_json::to_string(&input).unwrap();
    let mut conn=db.connection(); let tx=conn.transaction()?;
    if let Some(previous)=tx.query_row("SELECT request_json FROM delegated_work WHERE id=?1",[id],|r|r.get::<_,String>(0)).optional()? {
        if previous!=encoded { return Err(AppError::ValidationFailed("Cet identifiant désigne déjà une autre demande".into())); }
        drop(tx);drop(conn);return Ok((get(db,id)?,false));
    }
    let now=chrono::Utc::now().to_rfc3339();
    let conversation_id=if let Some(parent)=&input.resume_of {
        let cid:String=tx.query_row("SELECT conversation_id FROM delegated_work WHERE id=?1",[parent],|r|r.get(0)).optional()?.ok_or_else(||AppError::NotFound("Travail d’origine introuvable".into()))?;
        let active:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE conversation_id=?1 AND state IN ('starting','running','queued','awaiting_approval','awaiting_info')) OR EXISTS(SELECT 1 FROM delegated_work WHERE conversation_id=?1 AND phase='dispatching') OR EXISTS(SELECT 1 FROM approvals a JOIN tasks t ON a.task_id=t.id WHERE t.conversation_id=?1 AND a.decision='pending')",[&cid],|r|r.get(0))?;
        if active { return Err(AppError::ValidationFailed("Ce travail est actif ou attend une autorisation. Ouvrez sa conversation.".into())); }
        cid
    } else {
        let cid=uuid::Uuid::new_v4().to_string();
        tx.execute("INSERT INTO conversations (id,title,type,bob_mode,date) VALUES (?1,?2,'chat',?3,?4)",params![cid,input.prompt.chars().take(80).collect::<String>(),input.mode,now])?;
        cid
    };
    tx.execute("INSERT INTO delegated_work (id,request_json,conversation_id,phase,created_at) VALUES (?1,?2,?3,'dispatching',?4)",params![id,encoded,conversation_id,now])?;
    tx.commit()?;drop(conn);Ok((get(db,id)?,true))
}

pub fn launched(db:&Database,id:&str,task:&str)->AppResult<()> { db.connection().execute("UPDATE delegated_work SET task_id=?2,phase='launched',error=NULL WHERE id=?1",params![id,task])?;Ok(()) }
pub fn failed(db:&Database,id:&str,error:&str)->AppResult<()> { db.connection().execute("UPDATE delegated_work SET phase='failed',error=?2 WHERE id=?1",params![id,error])?;Ok(()) }
pub fn recover(db:&Database)->AppResult<usize> { Ok(db.connection().execute("UPDATE delegated_work SET phase='uncertain' WHERE phase='dispatching'",[])?) }

pub fn snapshot(db:&Database,id:&str)->AppResult<Value> {
    let r=get(db,id)?;
    let task_id=r.task_id.clone().or_else(||db.connection().query_row("SELECT id FROM tasks WHERE conversation_id=?1 ORDER BY created_at DESC LIMIT 1",[&r.conversation_id],|row|row.get(0)).optional().ok().flatten());
    let task=task_id.as_deref().map(|id|crate::services::task::TaskService::new().get_by_id(db,id)).transpose()?.flatten();
    let mut state=match r.phase.as_str(){"failed"=>"failed","uncertain"=>"interrupted",_=>"starting"}.to_string();
    let mut summary=None; let mut error=r.error;
    let mut updated_at=None;
    if let Some(task)=&task {
        let pending:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM approvals WHERE task_id=?1 AND decision='pending')",[&task.id],|r|r.get(0))?;
        state=if pending {"awaiting_approval".into()} else if task.state=="failed" && was_interrupted(&task.errors) {"interrupted".into()} else {task.state.clone()};
        summary=task.summary.clone(); updated_at=Some(task.updated_at.clone());
        if error.is_none() && task.state=="failed" { error=task.errors.as_array().and_then(|a|a.last()).and_then(|v|v.as_str().or_else(||v.get("message").and_then(Value::as_str))).map(str::to_string); }
    }
    let can_resume=matches!(state.as_str(),"failed"|"interrupted"|"cancelled");
    Ok(json!({"id":r.id,"conversationId":r.conversation_id,"taskId":task_id,"state":state,"summary":summary,"error":error,"canResume":can_resume,"updatedAt":updated_at,"mode":r.request.mode,"executionTarget":"desktop"}))
}

pub fn was_interrupted(errors:&Value)->bool { errors.as_array().is_some_and(|a|a.iter().any(|v|v.get("code").and_then(Value::as_str)==Some("desktop-interrupted"))) }

/// Preserve a paired phone's identity across app restarts, while stop revokes it.
pub fn remote_token()->AppResult<String> {
    use base64::Engine; use rand::RngCore;
    let vault=crate::services::keychain::SecretVaultService::new();
    if let Some(token)=vault.get("remote-control-pairing")? { if token.len()==43 && token.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'||c==b'_') { return Ok(token); } return Err(AppError::Security("Identité de connexion mobile invalide".into())); }
    let mut bytes=[0u8;32];rand::thread_rng().fill_bytes(&mut bytes);
    let token=base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);vault.set("remote-control-pairing",&token)?;Ok(token)
}

#[cfg(test)]
mod tests {
 use super::*;
 fn db()->Database {let db=Database::new_in_memory().unwrap();db.run_migrations().unwrap();db}
 fn request()->WorkRequest {WorkRequest{prompt:"Document à préparer".into(),mode:"plan".into(),resume_of:None}}
 #[test] fn lost_reply_and_process_restart_do_not_authorize_duplicate_dispatch() {let db=db();let (r,new)=reserve(&db,"mobile-1",request()).unwrap();assert!(new);assert!(!reserve(&db,"mobile-1",request()).unwrap().1);assert_eq!(recover(&db).unwrap(),1);assert!(!reserve(&db,"mobile-1",request()).unwrap().1);assert_eq!(snapshot(&db,"mobile-1").unwrap()["state"],"interrupted");assert_eq!(db.connection().query_row("SELECT count(*) FROM conversations",[],|r|r.get::<_,i64>(0)).unwrap(),1);assert_eq!(r.request.mode,"plan");}
 #[test] fn id_cannot_be_reused_for_different_input_and_secrets_are_not_protocol_fields() {let db=db();reserve(&db,"x",request()).unwrap();let mut other=request();other.mode="agent".into();assert!(reserve(&db,"x",other).is_err());assert!(serde_json::from_value::<WorkRequest>(json!({"prompt":"x","mode":"agent","apiKey":"forbidden"})).is_err());}
 #[test] fn explicit_resume_keeps_conversation_and_requires_a_new_receipt() {let db=db();let (r,_)=reserve(&db,"x",request()).unwrap();assert!(reserve(&db,"y",WorkRequest{resume_of:Some("x".into()),..request()}).is_err());recover(&db).unwrap();let (next,new)=reserve(&db,"y",WorkRequest{resume_of:Some("x".into()),..request()}).unwrap();assert!(new);assert_eq!(next.conversation_id,r.conversation_id);}
 #[test] fn pairing_identity_survives_restart_in_encrypted_vault_and_can_be_revoked() {let dir=tempfile::tempdir().unwrap();crate::services::keychain::init_secret_vault(dir.path());let first=remote_token().unwrap();assert_eq!(first,remote_token().unwrap());assert!(!std::fs::read(dir.path().join("secrets.vault")).unwrap().windows(first.len()).any(|w|w==first.as_bytes()));crate::services::keychain::SecretVaultService::new().delete("remote-control-pairing").unwrap();assert_ne!(first,remote_token().unwrap());}
 #[test] fn receipt_and_desktop_identity_survive_a_real_database_reopen() {let dir=tempfile::tempdir().unwrap();let path=dir.path().join("work.sqlite");let host;{let db=Database::new(&path).unwrap();db.run_migrations().unwrap();host=host_id(&db).unwrap();reserve(&db,"durable",request()).unwrap();}let db=Database::new(&path).unwrap();db.run_migrations().unwrap();assert_eq!(host_id(&db).unwrap(),host);recover(&db).unwrap();assert!(!reserve(&db,"durable",request()).unwrap().1);assert_eq!(snapshot(&db,"durable").unwrap()["state"],"interrupted");}
 #[test] fn approval_wait_blocks_a_second_attempt_and_restart_expires_only_stale_cards() {
  let db=db();let(r,_)=reserve(&db,"one",request()).unwrap();let service=crate::services::task::TaskService::new();
  let task=service.create(&db,crate::models::task::CreateTaskInput{objective:"Work".into(),conversation_id:Some(r.conversation_id),project_id:None,mode:Some("plan".into()),permission_policy:None,budget:None,max_time:None,schedule_id:None}).unwrap();
  service.start_run(&db,&task.id,"old-session").unwrap();launched(&db,"one",&task.id).unwrap();
  db.connection().execute("UPDATE tasks SET summary='Résultat partiel conservé',progress=45,errors='[\"earlier issue\"]',shell_task_id='native-session',resumable=1 WHERE id=?1",[&task.id]).unwrap();
  db.connection().execute("INSERT INTO approvals(id,task_id,action_type,human_description,decision,created_at) VALUES('pending',?1,'file.write','Write','pending','2026-12-29')",[&task.id]).unwrap();
  assert_eq!(snapshot(&db,"one").unwrap()["state"],"awaiting_approval");assert!(reserve(&db,"two",WorkRequest{resume_of:Some("one".into()),..request()}).is_err());
  service.recover_orphaned_runs(&db).unwrap();let saved=service.get_by_id(&db,&task.id).unwrap().unwrap();assert_eq!(saved.progress,45.0);assert!(saved.resumable);assert_eq!(saved.errors[0],"earlier issue");
  let view=snapshot(&db,"one").unwrap();assert_eq!(view["state"],"interrupted");assert_eq!(view["summary"],"Résultat partiel conservé");assert_eq!(view["canResume"],true);
  assert_eq!(db.connection().query_row("SELECT decided_by FROM approvals WHERE id='pending'",[],|r|r.get::<_,String>(0)).unwrap(),"system_restart");
 }
}
