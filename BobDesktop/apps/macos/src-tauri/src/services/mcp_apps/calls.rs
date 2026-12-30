//! Calls from a view remain bound to its originating server. Only an identical,
//! positively read-only refresh is automatic; every new action needs a host
//! confirmation, valid once for the exact request and current tool definition.
use super::*;

#[derive(Clone)]
pub(super) struct PendingCall {
    instance: String,
    pub(super) token: String,
    method: String,
    params: Value,
    definition: Value,
    expires: Instant,
}
fn active(service: &McpAppsService, id: &str, token: &str) -> AppResult<()> {
    if !service
        .pages
        .lock()
        .unwrap()
        .get(token)
        .is_some_and(|p| p.instance_id == id && p.expires > Instant::now())
    {
        return Err(denied("Cette vue a expiré. Rouvrez-la pour continuer."));
    }
    Ok(())
}
pub(super) fn definition(
    instance: &AppInstance,
    method: &str,
    params: &Value,
) -> AppResult<(Value, bool, String)> {
    if serde_json::to_vec(params)?.len() > 64_000 {
        return Err(invalid("Demande de l’application trop volumineuse"));
    }
    let env = environment(instance);
    match method {
        "ui/update-model-context" => {
            if params.get("content").is_some_and(|v| !v.is_array())
                || params
                    .get("structuredContent")
                    .is_some_and(|v| !v.is_object())
                || serde_json::to_vec(params)?.len() > 16_000
            {
                return Err(invalid(
                    "Contexte de l’application invalide ou trop volumineux",
                ));
            }
            Ok((Value::Null, true, "contexte".into()))
        }
        "tools/list" | "resources/list" => Ok((Value::Null, true, "catalogue".into())),
        "tools/call" => {
            let name = params["name"]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| invalid("Outil MCP absent"))?;
            if params.get("arguments").is_some_and(|v| !v.is_object()) {
                return Err(invalid("Paramètres d’outil invalides"));
            }
            let tool = McpGatewayService::list_local_tools(&instance.server, &env)?
                .into_iter()
                .find(|t| t["name"] == name && app_visible(t))
                .ok_or_else(|| denied("Cet outil n’est pas accessible à l’application."))?;
            if ui_resource_uri(&tool).is_some_and(|uri| uri != instance.resource_uri) {
                return Err(denied("Cet outil appartient à une autre application."));
            }
            let automatic = authorize_refresh(instance, &tool, params).is_ok();
            let effect = crate::services::mcp_gateway::tool_effect(&tool, name)
                .as_str()
                .to_string();
            Ok((tool, automatic, effect))
        }
        "resources/read" => {
            let uri = params["uri"]
                .as_str()
                .filter(|v| v.len() <= 2048)
                .ok_or_else(|| invalid("Ressource MCP absente"))?;
            if uri == instance.resource_uri {
                return Ok((json!({"uri":uri}), true, "lecture".into()));
            }
            let resources = McpGatewayService::list_local_resources(&instance.server, &env)?;
            let resource = resources["resources"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| r["uri"] == uri)
                .cloned()
                .ok_or_else(|| denied("Cette ressource n’est pas déclarée par le serveur."))?;
            Ok((resource, false, "lecture".into()))
        }
        _ => Err(denied(
            "Cette méthode n’est pas disponible dans l’application intégrée.",
        )),
    }
}
impl McpAppsService {
    pub fn prepare(
        &self,
        db: &Database,
        id: &str,
        token: &str,
        method: &str,
        params: &Value,
    ) -> AppResult<Value> {
        active(self, id, token)?;
        let instance = load(db, id)?;
        ensure_enabled(db, &instance)?;
        let (definition, automatic, effect) = definition(&instance, method, params)?;
        if automatic {
            return Ok(json!({"requiresApproval":false}));
        }
        let mut pending = self.pending.lock().unwrap();
        pending.retain(|_, p| p.expires > Instant::now() && p.token != token);
        if pending.len() >= MAX_VIEWS {
            return Err(invalid("Trop de demandes d’accord en attente"));
        }
        let approval = uuid::Uuid::new_v4().to_string();
        pending.insert(
            approval.clone(),
            PendingCall {
                instance: id.into(),
                token: token.into(),
                method: method.into(),
                params: params.clone(),
                definition: definition.clone(),
                expires: Instant::now() + Duration::from_secs(120),
            },
        );
        Ok(
            json!({"requiresApproval":true,"approvalId":approval,"server":instance.server,
            "title":definition["title"].as_str().or(definition["name"].as_str()).unwrap_or("Lire une ressource"),
            "description":definition["description"].as_str().unwrap_or(""),"effect":effect,"arguments":params.get("arguments").unwrap_or(params)}),
        )
    }
    pub fn cancel_call(&self, approval: &str) {
        self.pending.lock().unwrap().remove(approval);
    }
    pub fn call_with_approval(
        &self,
        db: &Database,
        id: &str,
        token: &str,
        method: &str,
        params: &Value,
        approval: Option<&str>,
    ) -> AppResult<Value> {
        active(self, id, token)?;
        let mut instance = load(db, id)?;
        ensure_enabled(db, &instance)?;
        let (current, automatic, _) = definition(&instance, method, params)?;
        if !automatic {
            let claimed = approval
                .and_then(|key| self.pending.lock().unwrap().remove(key))
                .ok_or_else(|| denied("Cette action nécessite votre accord dans Bob Work."))?;
            validate_approval(&claimed, id, token, method, params, &current)?;
        }
        {
            let mut calls = self.calls.lock().unwrap();
            let entry = calls
                .entry(token.into())
                .or_insert((Instant::now() - Duration::from_secs(2), 0));
            if entry.1 >= 1000
                || (method == "tools/call" && entry.0.elapsed() < Duration::from_millis(250))
            {
                return Err(denied("Patientez un instant avant une nouvelle action."));
            }
            if method == "tools/call" {
                entry.0 = Instant::now();
            }
            entry.1 += 1;
        }
        active(self, id, token)?;
        ensure_enabled(db, &instance)?;
        let env = environment(&instance);
        match method {
            "ui/update-model-context" => {
                instance.model_context = json!({"content":params["content"],"structuredContent":params["structuredContent"]});
                db.connection().execute(
                    "UPDATE mcp_app_instances SET descriptor=?2 WHERE id=?1",
                    rusqlite::params![id, serde_json::to_string(&instance)?],
                )?;
                Ok(json!({}))
            }
            "tools/list" => Ok(
                json!({"tools":McpGatewayService::list_local_tools(&instance.server,&env)?.into_iter().filter(|t|app_visible(t) && ui_resource_uri(t).is_none_or(|uri|uri==instance.resource_uri)).collect::<Vec<_>>()}),
            ),
            "resources/list" => McpGatewayService::list_local_resources(&instance.server, &env),
            "resources/read" => McpGatewayService::read_local_resource(
                &instance.server,
                params["uri"].as_str().unwrap_or(""),
                &env,
            ),
            "tools/call" => {
                let result = McpGatewayService::call_local_tool(
                    &instance.server,
                    params["name"].as_str().unwrap_or(""),
                    params.get("arguments").cloned().unwrap_or(json!({})),
                    &env,
                )?;
                // Reopening the card shows its latest successful state, without
                // changing the original tool result kept in conversation history.
                if result["isError"] != true {
                    instance.result = result.clone();
                    let mut context = result.clone();
                    if let Some(object) = context.as_object_mut() {
                        object.remove("_meta");
                    }
                    if context.to_string().len() <= 16_000 {
                        instance.model_context = context;
                    }
                    instance.tool = current;
                    instance.arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                    db.connection().execute(
                        "UPDATE mcp_app_instances SET descriptor=?2 WHERE id=?1",
                        rusqlite::params![id, serde_json::to_string(&instance)?],
                    )?;
                }
                Ok(result)
            }
            _ => unreachable!(),
        }
    }
}

fn validate_approval(
    claimed: &PendingCall,
    id: &str,
    token: &str,
    method: &str,
    params: &Value,
    current: &Value,
) -> AppResult<()> {
    if claimed.expires <= Instant::now()
        || claimed.instance != id
        || claimed.token != token
        || claimed.method != method
        || claimed.params != *params
        || claimed.definition != *current
    {
        return Err(denied(
            "Cette demande a changé ou a expiré. Relancez l’action dans l’application.",
        ));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_is_bound_to_view_arguments_method_definition_and_expiry() {
        let mut p = PendingCall {
            instance: "i".into(),
            token: "t".into(),
            method: "tools/call".into(),
            params: json!({"name":"create","arguments":{"value":1}}),
            definition: json!({"name":"create"}),
            expires: Instant::now() + Duration::from_secs(120),
        };
        assert!(validate_approval(&p, "i", "t", "tools/call", &p.params, &p.definition).is_ok());
        for (id, token, method, params, definition) in [
            (
                "other",
                "t",
                "tools/call",
                p.params.clone(),
                p.definition.clone(),
            ),
            (
                "i",
                "other",
                "tools/call",
                p.params.clone(),
                p.definition.clone(),
            ),
            (
                "i",
                "t",
                "resources/read",
                p.params.clone(),
                p.definition.clone(),
            ),
            (
                "i",
                "t",
                "tools/call",
                json!({"name":"create","arguments":{"value":2}}),
                p.definition.clone(),
            ),
            (
                "i",
                "t",
                "tools/call",
                p.params.clone(),
                json!({"name":"create","annotations":{"destructiveHint":true}}),
            ),
        ] {
            assert!(validate_approval(&p, id, token, method, &params, &definition).is_err());
        }
        p.expires = Instant::now() - Duration::from_secs(1);
        assert!(validate_approval(&p, "i", "t", "tools/call", &p.params, &p.definition).is_err());
    }
    #[test]
    fn close_and_cancel_invalidate_pending_grants() {
        let service = McpAppsService::default();
        let pending = PendingCall {
            instance: "i".into(),
            token: "t".into(),
            method: "tools/call".into(),
            params: json!({}),
            definition: json!({}),
            expires: Instant::now() + TTL,
        };
        service
            .pending
            .lock()
            .unwrap()
            .insert("a".into(), pending.clone());
        service.cancel_call("a");
        assert!(service.pending.lock().unwrap().remove("a").is_none());
        service.pending.lock().unwrap().insert("b".into(), pending);
        service.close("t");
        assert!(service.pending.lock().unwrap().is_empty());
        assert!(active(&service, "i", "t").is_err());
    }
}
