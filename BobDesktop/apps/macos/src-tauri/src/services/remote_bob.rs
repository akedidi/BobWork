//! Authenticated Mobile access to the same Bob commands as the Desktop UI.
//! Long operations return an opaque job ID; neither SSO nor API secrets cross HTTP.
use super::*;
use std::future::Future;
use std::sync::OnceLock;
#[derive(Clone)]
struct Job {
    owner: String,
    request: String,
    kind: String,
    updated: std::time::Instant,
    value: Value,
}
static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn allowed(headers: &HeaderMap, state: &ApiState) -> Result<(), ApiError> {
    authorize(headers, &state.token)?;
    if !crate::services::release_agent_support::supports("bob") {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "Bob indisponible dans cette édition.".into(),
        ));
    }
    Ok(())
}
fn start_job<F>(owner: &str, request: String, kind: String, future: F) -> ApiResult<Value>
where
    F: Future<Output = AppResult<Value>> + Send + 'static,
{
    if request.is_empty() || request.len() > 100 {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Identifiant d’opération invalide.".into(),
        ));
    }
    let mut all = jobs().lock().unwrap();
    all.retain(|_, j| {
        j.value["state"] == "running" || j.updated.elapsed() < Duration::from_secs(1800)
    });
    if let Some((id, _)) = all
        .iter()
        .find(|(_, j)| j.owner == owner && j.request == request && j.kind == kind)
    {
        return Ok(Json(json!({"operationId":id})));
    }
    if all.len() >= 64 {
        let oldest = all
            .iter()
            .filter(|(_, j)| j.value["state"] != "running")
            .min_by_key(|(_, j)| j.updated)
            .map(|(id, _)| id.clone());
        if let Some(id) = oldest {
            all.remove(&id);
        }
    }
    if all.len() >= 64 {
        return Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "Trop d’opérations ; réessayez plus tard.".into(),
        ));
    }
    let id = uuid::Uuid::new_v4().to_string();
    all.insert(
        id.clone(),
        Job {
            owner: owner.to_string(),
            request,
            kind,
            updated: std::time::Instant::now(),
            value: json!({"state":"running"}),
        },
    );
    drop(all);
    let key = id.clone();
    tauri::async_runtime::spawn(async move {
        let result = tokio::time::timeout(Duration::from_secs(1800), future).await;
        let value = match result {
            Ok(Ok(data)) => json!({"state":"completed","result":data}),
            Ok(Err(error)) => {
                json!({"state":"failed","error":BobService::redact_secrets(&error.to_string())})
            }
            Err(_) => {
                json!({"state":"failed","error":"L’opération a dépassé le délai autorisé. Vérifiez son état avant de la relancer."})
            }
        };
        if let Some(job) = jobs().lock().unwrap().get_mut(&key) {
            job.value = value;
            job.updated = std::time::Instant::now();
        }
    });
    Ok(Json(json!({"operationId":id})))
}
pub(super) async fn operation(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    Ok(Json(job_value(&state.token, &id)?))
}
fn job_value(owner: &str, id: &str) -> Result<Value, ApiError> {
    let all = jobs().lock().unwrap();
    let job = all
        .get(id)
        .filter(|j| j.owner == owner)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Opération introuvable.".into()))?;
    Ok(job.value.clone())
}
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FeatureQuery {
    #[serde(default)]
    check_updates: bool,
}
pub(super) async fn features(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(query): Query<FeatureQuery>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    let installation = crate::commands::bob::get_bob_installation_status(
        state.app.clone(),
        Some(query.check_updates),
    )
    .await?;
    let bob = state.app.state::<BobService>();
    let profile = bob.get_profile(None);
    let detection = &profile.detection;
    let auth = if let Some(path) = detection.path.as_deref() {
        match crate::services::bob_auth::connection_status(Path::new(path), false).await {
            Ok(value) => serde_json::to_value(value)?,
            Err(_) => {
                json!({"native":{"state":"unknown","loginSupported":false},"automationReady":crate::services::bob_auth::automation_source()!="none","automationIssue":"Connexion IBM non vérifiable actuellement."})
            }
        }
    } else {
        json!({"native":{"state":"unavailable","loginSupported":false},"automationReady":false,"automationIssue":"Bob Shell absent."})
    };
    Ok(Json(
        json!({"protocolVersion":1,"installation":installation,"capabilities":bob.get_capabilities(),"authentication":auth,"interactiveTransport":if bob.supports_interactive_acp(){"acp"}else{"run"},"automationTransport":"run","features":{"installation":true,"nativeAuth":auth["native"]["loginSupported"]==true,"review":detection.found,"restore":true,"sessionMode":bob.supports_interactive_acp(),"sessionInput":bob.supports_interactive_acp(),"metrics":true,"hooks":true,"nativeCompaction":bob.native_compaction_supported(),"commandSecurity":profile.supports_command_security,"nativeSandbox":profile.supports_sandbox,"sessionResume":profile.supports_resume,"subagents":profile.supports_subagents,"mcp":profile.supports_mcp}}),
    ))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Action {
    request_id: String,
    action: String,
    version: Option<String>,
}
pub(super) async fn installation(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(input): Json<Action>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    if !matches!(input.action.as_str(), "install" | "rollback") {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Action d’installation invalide.".into(),
        ));
    }
    let app = state.app.clone();
    let kind = format!("installation:{}", input.action);
    start_job(&state.token, input.request_id, kind, async move {
        if input.action == "install" {
            crate::commands::bob::install_bob_shell(app.clone(), input.version).await?;
        } else {
            crate::commands::bob::rollback_bob_shell(app.clone()).await?;
        }
        Ok(serde_json::to_value(
            crate::commands::bob::get_bob_installation_status(app, Some(false)).await?,
        )?)
    })
}
pub(super) async fn authentication(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(input): Json<Action>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    if input.action == "cancel" {
        crate::commands::bob_auth::cancel_bob_native_login().await;
        return Ok(Json(json!({"state":"cancelled"})));
    }
    if !matches!(input.action.as_str(), "connect" | "disconnect") {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Action de connexion invalide.".into(),
        ));
    }
    let app = state.app.clone();
    let kind = format!("auth:{}", input.action);
    start_job(&state.token, input.request_id, kind, async move {
        if input.action == "connect" {
            Ok(serde_json::to_value(
                crate::commands::bob_auth::connect_bob_native(
                    app.state::<BobService>(),
                    app.clone(),
                )
                .await?,
            )?)
        } else {
            Ok(
                json!({"status":crate::commands::bob_auth::disconnect_bob_native(app.state::<BobService>(),app.clone()).await?}),
            )
        }
    })
}
pub(super) async fn review_options(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(cid): AxumPath<String>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    Ok(Json(serde_json::to_value(
        crate::commands::code_workbench::get_code_review_options(
            cid,
            state.app.clone(),
            state.app.state::<Database>(),
        )
        .await?,
    )?))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ReviewInput {
    request_id: String,
    reference: String,
    include_uncommitted: bool,
}
pub(super) async fn review(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(cid): AxumPath<String>,
    Json(input): Json<ReviewInput>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    let app = state.app.clone();
    let request = input.request_id.clone();
    start_job(
        &state.token,
        input.request_id,
        format!("review:{cid}"),
        async move {
            Ok(serde_json::to_value(
                crate::commands::code_workbench::run_code_review(
                    cid,
                    input.reference,
                    input.include_uncommitted,
                    request,
                    app.clone(),
                    app.state::<Database>(),
                    app.state::<BobService>(),
                )
                .await?,
            )?)
        },
    )
}
pub(super) async fn targets(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(cid): AxumPath<String>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    Ok(Json(
        json!({"targets":crate::commands::code_workbench::get_restore_targets(cid,state.app.clone(),state.app.state::<Database>()).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PreviewInput {
    message_id: String,
}
pub(super) async fn preview(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(cid): AxumPath<String>,
    Json(input): Json<PreviewInput>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    Ok(Json(serde_json::to_value(
        crate::commands::code_workbench::preview_conversation_restore(
            cid,
            input.message_id,
            state.app.clone(),
            state.app.state::<Database>(),
            state.app.state::<BobService>(),
        )
        .await?,
    )?))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RestoreInput {
    plan_id: String,
}
pub(super) async fn restore(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(cid): AxumPath<String>,
    Json(input): Json<RestoreInput>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    Ok(Json(serde_json::to_value(
        crate::commands::code_workbench::apply_conversation_restore(
            cid,
            input.plan_id,
            state.app.clone(),
            state.app.state::<Database>(),
            state.app.state::<BobService>(),
        )
        .await?,
    )?))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SessionInput {
    mode: Option<String>,
    request_id: Option<String>,
    text: Option<String>,
}
pub(super) fn pending_questions(
    db: &Database,
    tid: &str,
    run: Option<&str>,
) -> AppResult<Vec<Value>> {
    let conn = db.connection();
    let mut query=conn.prepare("SELECT e.payload FROM task_events e WHERE e.task_id=?1 AND e.run_id IS ?2 AND e.event_type='user_input_required' AND json_extract(e.payload,'$.acp')=1 AND NOT EXISTS(SELECT 1 FROM task_events r WHERE r.task_id=e.task_id AND r.event_type='user_input_resolved' AND json_extract(r.payload,'$.id')=json_extract(e.payload,'$.id')) ORDER BY e.sequence LIMIT 32")?;
    let rows = query
        .query_map(rusqlite::params![tid, run], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|row| serde_json::from_str::<Value>(&row).ok())
        .map(|value| activity_payload("user_input_required", &value))
        .collect())
}
pub(super) async fn session_state(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(tid): AxumPath<String>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    let db = state.app.state::<Database>();
    let bob = state.app.state::<BobService>();
    TaskService::new()
        .get_by_id(&db, &tid)?
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Tâche introuvable.".into()))?;
    let active = bob
        .sessions
        .lock()
        .unwrap()
        .values()
        .find(|s| s.task_id.as_deref() == Some(&tid) && s.uses_acp)
        .map(|s| (s.id.clone(), s.run_id.clone(), s.mode.clone()));
    let Some((sid, run, mode)) = active else {
        return Ok(Json(json!({"active":false,"questions":[]})));
    };
    Ok(Json(
        json!({"active":true,"sessionId":sid,"mode":mode,"questions":pending_questions(&db,&tid,run.as_deref())?}),
    ))
}
pub(super) async fn session(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(tid): AxumPath<String>,
    Json(input): Json<SessionInput>,
) -> ApiResult<Value> {
    allowed(&headers, &state)?;
    let bob = state.app.state::<BobService>();
    let db = state.app.state::<Database>();
    TaskService::new()
        .get_by_id(&db, &tid)?
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Tâche introuvable.".into()))?;
    let (sid, active_run_id) = bob
        .sessions
        .lock()
        .unwrap()
        .values()
        .find(|s| s.task_id.as_deref() == Some(&tid) && s.uses_acp)
        .map(|s| (s.id.clone(), s.run_id.clone()))
        .ok_or_else(|| ApiError(StatusCode::CONFLICT, "Session ACP inactive.".into()))?;
    if let Some(mode) = input.mode {
        crate::commands::bob::set_bob_session_mode(sid, mode, bob).await?;
    } else if let (Some(request), Some(text)) = (input.request_id, input.text) {
        let pending:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM task_events e WHERE e.task_id=?1 AND e.run_id IS ?3 AND e.event_type='user_input_required' AND json_extract(e.payload,'$.acp')=1 AND json_extract(e.payload,'$.id')=?2 AND NOT EXISTS(SELECT 1 FROM task_events r WHERE r.task_id=e.task_id AND r.event_type='user_input_resolved' AND json_extract(r.payload,'$.id')=?2))",rusqlite::params![tid,request,active_run_id],|r|r.get(0))?;
        if !pending {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "Cette question n’est plus en attente.".into(),
            ));
        }
        let task = TaskService::new()
            .get_by_id(&db, &tid)?
            .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Tâche introuvable.".into()))?;
        crate::commands::bob::answer_bob_acp_input(sid.clone(), request.clone(), text, bob).await?;
        let payload = json!({"id":request});
        TaskService::new().add_event(
            &db,
            &tid,
            active_run_id.as_deref(),
            "user_input_resolved",
            None,
            None,
            None,
            &payload,
        )?;
        let _=state.app.emit("bob-activity",json!({"sessionId":sid,"conversationId":task.conversation_id,"taskId":tid,"eventType":"user_input_resolved","payload":payload}));
    } else {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Réponse de session invalide.".into(),
        ));
    }
    Ok(Json(json!({"accepted":true})))
}

impl From<serde_json::Error> for ApiError {
    fn from(_: serde_json::Error) -> Self {
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Réponse Bob invalide.".into(),
        )
    }
}
/// Only public session metadata is added to durable mobile activity.
pub(super) fn activity_payload(kind: &str, value: &Value) -> Value {
    let mut object = serde_json::Map::new();
    let mut numbers = |keys: &[&str]| {
        for key in keys {
            if let Some(n) = value[*key].as_f64().filter(|v| v.is_finite() && *v >= 0.0) {
                object.insert((*key).into(), json!(n));
            }
        }
    };
    if kind == "session_metrics" {
        numbers(&[
            "reportedDurationMs",
            "harnessDurationMs",
            "reportedCost",
            "contextTokens",
            "contextWindow",
        ]);
        if let Some(currency) = value["currency"]
            .as_str()
            .filter(|s| s.len() == 3 && s.bytes().all(|c| c.is_ascii_uppercase()))
        {
            object.insert("currency".into(), json!(currency));
        }
        let mut tokens = serde_json::Map::new();
        for key in [
            "inputTokens",
            "outputTokens",
            "cacheReadTokens",
            "cacheWriteTokens",
        ] {
            if let Some(n) = value["tokens"][key]
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0)
            {
                tokens.insert(key.into(), json!(n));
            }
        }
        object.insert("tokens".into(), Value::Object(tokens));
    } else if kind == "compaction_policy" {
        numbers(&["thresholdPercent"]);
        for key in ["autoCompact", "configuredByBobWork"] {
            if let Some(v) = value[key].as_bool() {
                object.insert(key.into(), json!(v));
            }
        }
    } else if matches!(
        kind,
        "session_closed" | "compaction_started" | "compaction_completed" | "compaction_failed"
    ) {
        for key in ["owner", "status"] {
            if let Some(v) = value[key].as_str() {
                object.insert(key.into(), json!(v.chars().take(100).collect::<String>()));
            }
        }
    } else if kind == "user_input_required" && value["acp"] == true {
        for key in ["id", "question"] {
            if let Some(v) = value[key].as_str() {
                object.insert(
                    key.into(),
                    json!(v
                        .chars()
                        .take(if key == "id" { 200 } else { 64000 })
                        .collect::<String>()),
                );
            }
        }
        object.insert("acp".into(), json!(true));
        object.insert(
            "options".into(),
            json!(value["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(100)
                .map(|s| s.chars().take(10000).collect::<String>())
                .collect::<Vec<_>>()),
        );
    } else if kind == "user_input_resolved" {
        if let Some(id) = value["id"].as_str() {
            object.insert("id".into(), json!(id.chars().take(200).collect::<String>()));
        }
    } else {
        return Value::Null;
    }
    let mut result = Value::Object(object);
    crate::security::secret_redaction::redact_json(&mut result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[tokio::test]
    async fn retries_share_one_job_and_other_desktops_cannot_read_it() {
        let owner = uuid::Uuid::new_v4().to_string();
        let count = Arc::new(AtomicUsize::new(0));
        let request = uuid::Uuid::new_v4().to_string();
        let c = count.clone();
        let first = start_job(&owner, request.clone(), "test".into(), async move {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(json!({"safe":true}))
        })
        .ok()
        .unwrap()
        .0;
        let c = count.clone();
        let second = start_job(&owner, request, "test".into(), async move {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(json!({"unexpected":true}))
        })
        .ok()
        .unwrap()
        .0;
        assert_eq!(first, second);
        let id = first["operationId"].as_str().unwrap();
        assert!(matches!(
            job_value("other-desktop", id),
            Err(ApiError(StatusCode::NOT_FOUND, _))
        ));
        let completed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let value = job_value(&owner, id).ok().unwrap();
                if value["state"] != "running" {
                    break value;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .ok()
        .unwrap();
        assert_eq!(completed["state"], "completed");
        assert_eq!(completed["result"]["safe"], true);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        jobs().lock().ok().unwrap().retain(|_, j| j.owner != owner);
    }
    #[test]
    fn pending_questions_are_scoped_to_the_active_run_and_resolved_questions_do_not_return() {
        let db = Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        let task = TaskService::new()
            .create(
                &db,
                crate::models::task::CreateTaskInput {
                    objective: "Mobile test".into(),
                    project_id: None,
                    conversation_id: None,
                    mode: None,
                    permission_policy: None,
                    schedule_id: None,
                    budget: None,
                    max_time: None,
                },
            )
            .unwrap();
        // A run reference is optional in the existing event schema; distinct IDs
        // are represented by nullable run rows in real executions.
        let service = TaskService::new();
        service
            .add_event(
                &db,
                &task.id,
                None,
                "user_input_required",
                None,
                None,
                None,
                &json!({"id":"q","acp":true,"question":"Choose","options":["A"]}),
            )
            .unwrap();
        assert_eq!(pending_questions(&db, &task.id, None).unwrap().len(), 1);
        assert!(pending_questions(&db, &task.id, Some("another-run"))
            .unwrap()
            .is_empty());
        service
            .add_event(
                &db,
                &task.id,
                None,
                "user_input_resolved",
                None,
                None,
                None,
                &json!({"id":"q"}),
            )
            .unwrap();
        assert!(pending_questions(&db, &task.id, None).unwrap().is_empty());
    }
    #[test]
    fn request_schemas_do_not_accept_credentials_or_unrelated_arguments() {
        assert!(serde_json::from_value::<Action>(
            json!({"requestId":"r","action":"connect","apiKey":"do-not-transfer"})
        )
        .is_err());
        assert!(
            serde_json::from_value::<RestoreInput>(json!({"planId":"p","files":["/private"]}))
                .is_err()
        );
        assert!(
            serde_json::from_value::<SessionInput>(json!({"mode":"agent","autoApprove":true}))
                .is_err()
        );
    }
    #[test]
    fn mobile_telemetry_never_exports_history_thoughts_or_nested_credentials() {
        let payload = json!({"reportedCost":0.3,"harnessDurationMs":123,"reportedDurationMs":null,"currency":"XXX","messages":["PRIVATE_HISTORY"],"reasoning":"PRIVATE_THOUGHT","tokens":{"inputTokens":10,"apiKey":"PRIVATE_KEY","summary":"PRIVATE_SUMMARY"}});
        let public = activity_payload("session_metrics", &payload);
        assert_eq!(public["reportedCost"], 0.3);
        assert_eq!(public["tokens"]["inputTokens"], 10.0);
        assert_eq!(public["currency"], "XXX");
        assert!(public.get("reportedDurationMs").is_none());
        assert!(!public.to_string().contains("PRIVATE"));
        assert!(activity_payload("analysis", &payload).is_null());
    }
    #[test]
    fn native_question_metadata_has_only_the_fields_needed_for_a_reply() {
        let payload = activity_payload(
            "user_input_required",
            &json!({"id":"q","acp":true,"question":"Choose","options":["A","B"],"apiKey":"PRIVATE"}),
        );
        assert_eq!(payload["id"], "q");
        assert_eq!(payload["options"].as_array().unwrap().len(), 2);
        assert!(!payload.to_string().contains("PRIVATE"));
    }
}
