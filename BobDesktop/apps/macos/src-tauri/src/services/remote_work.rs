//! Durable task delegation through the existing authenticated remote API.
use super::*;
use crate::services::long_work::{self,WorkRequest};
use rusqlite::OptionalExtension;

pub(super) async fn capabilities(State(state):State<ApiState>,headers:HeaderMap)->ApiResult<Value>{
 authorize(&headers,&state.token)?;
 Ok(Json(json!({"protocolVersion":1,"desktopId":long_work::host_id(&state.app.state::<Database>())?,"executionTarget":"desktop","durableReceipts":true,"mobileMayClose":true,"desktopMustRemainRunning":true,"hosted":false})))
}
pub(super) async fn status(State(state):State<ApiState>,headers:HeaderMap,AxumPath(id):AxumPath<String>)->ApiResult<Value>{
 authorize(&headers,&state.token)?;Ok(Json(long_work::snapshot(&state.app.state::<Database>(),&id)?))
}
pub(super) async fn submit(State(state):State<ApiState>,headers:HeaderMap,AxumPath(id):AxumPath<String>,Json(input):Json<WorkRequest>)->ApiResult<Value>{
 authorize(&headers,&state.token)?;
 let (receipt,new)=long_work::reserve(&state.app.state::<Database>(),&id,input)?;
 if new {
  // Detached from HTTP lifetime: closing the phone never cancels accepted work.
  let app=state.app.clone(); let job=id.clone();
  tauri::async_runtime::spawn(async move {
   let result=launch(&app,&receipt).await;
   match result {
    Ok(session)=>{let _=long_work::launched(&app.state::<Database>(),&job,&session.task_id);},
    Err(error)=>{let safe=BobService::redact_secrets(&error.to_string());let _=long_work::failed(&app.state::<Database>(),&job,&safe);}
   }
  });
 }
 Ok(Json(long_work::snapshot(&state.app.state::<Database>(),&id)?))
}

async fn launch(app:&tauri::AppHandle,r:&long_work::Receipt)->AppResult<crate::commands::bob::StartSessionResult>{
 let mut resume=None;
 if r.request.resume_of.is_some() {
  let db=app.state::<Database>();
  let tid:Option<String>=db.connection().query_row("SELECT id FROM tasks WHERE conversation_id=?1 ORDER BY created_at DESC LIMIT 1",[&r.conversation_id],|row|row.get(0)).optional()?;
  if let Some(task)=tid.map(|id|TaskService::new().get_by_id(&db,&id)).transpose()?.flatten(){
   let settings=SettingsService::new().get(&db)?;
   if settings.agent_provider=="ica" || (task.resumable&&task.shell_task_id.is_some()){resume=Some(task.id);}
  }
 }
 let prompt=if r.request.resume_of.is_some(){format!("{}\n\nReprends à partir des résultats enregistrés. Vérifie les fichiers existants et les effets externes avant toute nouvelle action. Ne rejoue pas une action dont le résultat est incertain.",r.request.prompt)}else{r.request.prompt.clone()};
 let conversation=ConversationService::new().get_by_id(&app.state::<Database>(),&r.conversation_id)?.ok_or_else(||AppError::NotFound("Conversation introuvable".into()))?;
 let mode=match conversation.bob_mode.as_deref(){Some("ask")=>"ask",Some("plan")=>"plan",_=>&r.request.mode}.to_string();
 crate::commands::bob::send_message(app.clone(),r.conversation_id.clone(),prompt,mode,None,None,resume,None,Some(crate::services::bob::TaskApprovalConfig::default()),None,None,None,None,None,app.state::<BobService>(),app.state::<crate::services::runtime_manager::RuntimeManager>(),app.state::<Database>()).await
}
