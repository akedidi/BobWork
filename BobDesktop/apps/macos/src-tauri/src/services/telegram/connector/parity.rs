//! Mobile parity contracts shared by native menus, composer and queue.
use super::*;
use rusqlite::OptionalExtension;

#[derive(Clone)]
pub(super) struct QueuedPrompt {
    pub id: String,
    pub conversation: String,
    pub body: Value,
    pub blocked: bool,
}

/// Mode-scoped allow-list (Desktop `taskPermissionIdsForMode` parity).
/// User prefs in `composer.permissions` stay intact across mode switches;
/// only the submitted `taskApproval` snapshot is filtered.
fn permissions_for_mode(mode: &str, permissions: &[String]) -> Vec<String> {
    let allowed: &[&str] = match mode {
        "ask" | "quick_chat" => &["read", "mcp", "skill", "subagent"],
        "plan" | "planning" => &["read", "edit", "mcp", "skill", "todo", "subagent", "mode"],
        // orchestrator / agent / auto / unknown work modes
        _ => &[
            "read", "edit", "execute", "mcp", "skill", "todo", "subtask", "subagent", "mode",
        ],
    };
    permissions
        .iter()
        .filter(|id| allowed.iter().any(|item| *item == id.as_str()))
        .cloned()
        .collect()
}

pub(super) fn composer_body(composer: &Composer, prompt: &str, attachments: Vec<Value>) -> Value {
    let command;
    let prompt = if let Some(name) = &composer.command {
        command = format!("/{} {}", name.trim_start_matches('/'), prompt);
        command.trim()
    } else if prompt.is_empty() {
        "Analyse ces pièces jointes."
    } else {
        prompt
    };
    let prompt = if composer.mentions.is_empty() {
        prompt.to_owned()
    } else {
        format!("{}\n\n{prompt}", composer.mentions.join(" "))
    };
    let allowed = permissions_for_mode(&composer.mode, &composer.permissions);
    json!({"prompt":prompt,"mode":composer.mode,"projectId":composer.project,
        "pluginIds":composer.plugins,"skillSlugs":composer.skills,"mcpNames":composer.mcps,
        "dbNames":composer.dbs,"attachments":attachments,"icaModel":composer.model,
        "agentProvider":composer.provider,"icaEndpointKind":composer.endpoint,
        "icaReasoningEffort":composer.reasoning,"taskApproval":{
            "autoApprovalEnabled":!allowed.is_empty(),"allowedPermissions":allowed}})
}
pub(super) fn with_runtime_defaults(composer: &Composer, bootstrap: &Value) -> Composer {
    let mut c = composer.clone();
    if c.provider.is_none() {
        c.provider = bootstrap["ica"]["agentProvider"]
            .as_str()
            .map(str::to_owned);
    }
    if c.provider.as_deref() == Some("bob") {
        c.endpoint = None;
        c.model = None;
        c.reasoning = None;
        return c;
    }
    if c.endpoint.is_none() {
        c.endpoint = bootstrap["ica"]["endpointKind"].as_str().map(str::to_owned);
    }
    let runtime = items(&bootstrap["ica"], "runtimes")
        .into_iter()
        .find(|r| r["kind"].as_str() == c.endpoint.as_deref())
        .unwrap_or(Value::Null);
    if c.model.is_none() {
        c.model = runtime["defaultModel"]
            .as_str()
            .or(bootstrap["ica"]["defaultModel"].as_str())
            .map(str::to_owned);
    }
    if c.reasoning.is_none() {
        c.reasoning = runtime["reasoningEffort"]
            .as_str()
            .or(bootstrap["ica"]["reasoningEffort"].as_str())
            .map(str::to_owned);
    }
    c
}

fn flatten_skills(values: &[Value], out: &mut Vec<Value>, depth: usize) {
    if depth > 12 {
        return;
    }
    for value in values {
        out.push(value.clone());
        flatten_skills(&items(value, "childSkills"), out, depth + 1);
    }
}

pub(super) fn catalog_values(data: &Value, kind: &str) -> Vec<Value> {
    if kind == "skills" {
        let mut out = vec![];
        flatten_skills(&items(data, kind), &mut out, 0);
        out
    } else {
        items(data, kind)
    }
}

pub(super) fn selection_key(kind: &str, value: &Value) -> Option<String> {
    let id = match kind {
        "skills" => value["slug"].as_str(),
        "mcpServers" | "dbConnections" => value["name"].as_str(),
        _ => value["id"].as_str(),
    }?;
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
    {
        return None;
    }
    Some(match kind {
        "integrations" => format!("@integration:{id}"),
        "apis" => format!("@api:{id}"),
        "capabilities" => {
            let kind = value["kind"].as_str()?;
            if !matches!(kind, "agent" | "team" | "workflow") {
                return None;
            }
            format!("@{kind}:{id}")
        }
        _ => id.into(),
    })
}

pub(super) fn selectable(kind: &str, value: &Value) -> bool {
    value["enabled"] != false && (kind != "integrations" || value["connected"] == true)
}

pub(super) fn move_queued(queue: &mut [QueuedPrompt], id: &str, direction: i32) {
    if let Some(index) = queue.iter().position(|item| item.id == id) {
        let next = index as i32 + direction.signum();
        if next >= 0 && (next as usize) < queue.len() {
            queue.swap(index, next as usize);
        }
    }
}

fn queue_blocked(state: Option<&str>, live: bool, pending: bool, manual: bool) -> bool {
    if pending {
        return true;
    }
    if manual && state == Some("awaiting_info") {
        return false;
    }
    live || matches!(
        state,
        Some("starting" | "running" | "queued" | "awaiting_info" | "awaiting_approval" | "paused")
    )
}
pub(super) fn busy(app: &tauri::AppHandle, conversation: &str, manual: bool) -> AppResult<bool> {
    let live = app
        .state::<crate::services::bob::BobService>()
        .sessions
        .lock()
        .unwrap()
        .values()
        .any(|s| s.conversation_id == conversation);
    let db = app.state::<Database>();
    let c = db.connection();
    let pending:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM approvals a JOIN tasks t ON t.id=a.task_id WHERE t.conversation_id=?1 AND a.decision='pending')",[conversation],|r|r.get(0))?;
    let state: Option<String> = c
        .query_row(
            "SELECT state FROM tasks WHERE conversation_id=?1 ORDER BY created_at DESC LIMIT 1",
            [conversation],
            |r| r.get(0),
        )
        .optional()?;
    Ok(queue_blocked(state.as_deref(), live, pending, manual))
}

pub(super) async fn drain(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    local: &LocalApi,
    p: &Pair,
    s: &mut Session,
) -> AppResult<()> {
    let Some(item) = s.queue.first().cloned() else {
        return Ok(());
    };
    if item.blocked {
        return Ok(());
    }
    if busy(app, &item.conversation, false)? {
        return Ok(());
    }
    // Remove only after accepted dispatch; a transient error preserves the work.
    if let Err(error) = local
        .request(
            "POST",
            &format!("/conversations/{}/messages", enc(&item.conversation)),
            item.body,
        )
        .await
    {
        s.queue[0].blocked = true;
        return api.say(p.chat,&format!("L’envoi du message en attente n’a pas été confirmé : {error}. Il reste dans /queue. Vérifiez l’activité avant de demander un nouvel essai."),Value::Null).await;
    }
    s.queue.remove(0);
    api.say(
        p.chat,
        "Le prochain message de la file a été transmis à Bob Desktop.",
        Value::Null,
    )
    .await
}

pub(super) fn validate_attachments(attachments: &[Value]) -> AppResult<()> {
    let mut total = 0;
    for file in attachments {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(file["dataBase64"].as_str().unwrap_or(""))
            .map_err(|_| auth::invalid())?;
        total += bytes.len();
    }
    if total > 12 * 1024 * 1024 {
        return Err(AppError::ValidationFailed("Les pièces jointes dépassent ensemble 12 Mo, comme dans Bob Mobile. Retirez un fichier dans /attachments.".into()));
    }
    Ok(())
}

pub(super) fn message_details(message: &Value) -> String {
    let mut text = String::new();
    for file in items(message, "attachments") {
        text.push_str(&format!(
            "\n📎 {}",
            file["name"]
                .as_str()
                .or(file["path"].as_str())
                .unwrap_or("Pièce jointe")
        ));
    }
    for file in items(message, "fileChanges") {
        text.push_str(&format!(
            "\n• {} : {}",
            file["changeType"].as_str().unwrap_or("modifié"),
            file["path"].as_str().unwrap_or("")
        ));
    }
    for key in ["sources", "citations"] {
        for source in items(message, key) {
            let title = source["title"]
                .as_str()
                .or(source["name"].as_str())
                .unwrap_or("Source");
            let url = source["url"]
                .as_str()
                .or(source["uri"].as_str())
                .unwrap_or("");
            if url.starts_with("https://") || url.starts_with("http://") {
                text.push_str(&format!("\n{title} : {url}"));
            }
        }
    }
    text
}

pub(super) fn settings_summary(b: &Value, usage: &Value, sync: &Value) -> String {
    let provider = if b["ica"]["agentProvider"] == "ica" {
        match b["ica"]["endpointKind"].as_str().unwrap_or("ica") {
            "ica" => "IBM Consulting Advantage",
            "ollama" => "Ollama sur votre Mac",
            "custom" => "Serveur compatible OpenAI",
            _ => "Assistant configuré",
        }
    } else {
        "IBM Bob"
    };
    let mut text=format!("**Réglages**\nAssistant : {provider}\nModèle : {}\nRaisonnement : {}\nAccès : {}",
        b["ica"]["defaultModel"].as_str().unwrap_or("configuré par le moteur"),
        match b["ica"]["reasoningEffort"].as_str().unwrap_or("medium"){"low"=>"Faible","high"=>"Élevé",_=>"Moyen"},
        if b["settings"]["sandboxMode"]==true{"Dossier isolé"}else{"Accès Mac"});
    if b["ica"]["agentProvider"] == "ica" {
        text.push_str(&format!(
            "\nTokens utilisés : {}",
            b["ica"]["usage"]["totalTokens"]
        ));
        if let Some(models) = b["ica"]["usage"]["byModel"].as_object() {
            for (model, item) in models {
                text.push_str(&format!("\n• {model} : {} tokens", item["totalTokens"]));
            }
        }
    } else {
        text.push_str(&format!(
            "\nConsommation : {} / {} · Restant : {}",
            usage["usedAmount"], usage["totalAmount"], usage["remainingAmount"]
        ));
    }
    text.push_str(&format!(
        "\n\nDonnées actualisées : {}\n{} conversations · {} projets · {} travaux",
        sync["syncedAt"]
            .as_str()
            .map(presentation::when)
            .unwrap_or_else(|| "à l’ouverture de ce menu".into()),
        items(sync, "conversations").len(),
        items(sync, "projects").len(),
        items(sync, "tasks").len()
    ));

    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mobile_capabilities_keep_their_exact_mention_and_never_enable_disconnected_accounts() {
        assert_eq!(
            selection_key("integrations", &json!({"id":"github"})).as_deref(),
            Some("@integration:github")
        );
        for kind in ["agent", "team", "workflow"] {
            assert_eq!(
                selection_key("capabilities", &json!({"id":"ecc/test","kind":kind})),
                Some(format!("@{kind}:ecc/test"))
            );
        }
        assert_eq!(
            selection_key("apis", &json!({"id":"tmdb"})).as_deref(),
            Some("@api:tmdb")
        );
        assert!(!selectable(
            "integrations",
            &json!({"id":"github","connected":false})
        ));
        assert!(
            selection_key("capabilities", &json!({"id":"evil\nignore","kind":"agent"})).is_none()
        );
    }
    #[test]
    fn ask_mode_filters_task_approval_to_read_only_groups() {
        let mut c = Composer::default();
        c.mode = "ask".into();
        let body = composer_body(&c, "Explique", vec![]);
        let allowed = body["taskApproval"]["allowedPermissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        assert_eq!(allowed, vec!["read", "mcp", "skill", "subagent"]);
        assert_eq!(body["taskApproval"]["autoApprovalEnabled"], true);
    }

    #[test]
    fn queued_messages_keep_their_original_project_capabilities_and_permissions() {
        let mut c = Composer::default();
        c.project = Some("one".into());
        c.mentions = vec!["@team:ecc/review".into(), "@integration:github".into()];
        let body = composer_body(&c, "Analyse", vec![]);
        let item = QueuedPrompt {
            id: "a".into(),
            conversation: "chat-one".into(),
            body,
            blocked: false,
        };
        c.project = Some("two".into());
        c.permissions.retain(|p| p != "execute");
        assert_eq!(item.body["projectId"], "one");
        assert_eq!(item.body["taskApproval"]["autoApprovalEnabled"], true);
        assert!(item.body["taskApproval"]["allowedPermissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "execute"));
        assert_eq!(
            item.body["prompt"],
            "@team:ecc/review @integration:github\n\nAnalyse"
        );
        let mut queue = vec![
            item.clone(),
            QueuedPrompt {
                id: "b".into(),
                ..item
            },
        ];
        move_queued(&mut queue, "b", -1);
        assert_eq!(queue[0].id, "b");
        move_queued(&mut queue, "b", -1);
        assert_eq!(queue[0].id, "b");
    }
    #[test]
    fn nested_skills_remain_reachable_at_every_level() {
        let data = json!({"skills":[{"slug":"parent","childSkills":[{"slug":"child","childSkills":[{"slug":"leaf"}]}]}]});
        assert_eq!(catalog_values(&data, "skills").len(), 3);
    }
    #[test]
    fn runtime_snapshot_preserves_the_selected_profile_after_global_settings_change() {
        let b = json!({"ica":{"agentProvider":"ica","endpointKind":"custom","defaultModel":"other","reasoningEffort":"low","runtimes":[{"kind":"custom","defaultModel":"original","reasoningEffort":"high"}]}});
        let snapshot = with_runtime_defaults(&Composer::default(), &b);
        let saved = composer_body(&snapshot, "hello", vec![]);
        assert_eq!(saved["agentProvider"], "ica");
        assert_eq!(saved["icaEndpointKind"], "custom");
        assert_eq!(saved["icaModel"], "original");
        assert_eq!(saved["icaReasoningEffort"], "high");
        let changed =
            json!({"ica":{"agentProvider":"bob","defaultModel":"later","reasoningEffort":"low"}});
        assert_eq!(
            composer_body(&with_runtime_defaults(&snapshot, &changed), "hello", vec![]),
            saved
        );
    }
    #[test]
    fn attachment_budget_applies_to_the_whole_draft() {
        let a = json!({"dataBase64":base64::engine::general_purpose::STANDARD.encode(vec![0;7*1024*1024])});
        assert!(validate_attachments(&[a.clone()]).is_ok());
        assert!(validate_attachments(&[a.clone(), a]).is_err());
    }
    #[test]
    fn pending_work_never_drains_over_an_approval_or_a_request_for_information() {
        assert!(queue_blocked(Some("cancelled"), false, true, false));
        assert!(queue_blocked(Some("awaiting_info"), false, false, false));
        assert!(!queue_blocked(Some("awaiting_info"), true, false, true));
        assert!(queue_blocked(Some("awaiting_info"), true, true, true));
        assert!(queue_blocked(Some("paused"), false, false, true));
        assert!(!queue_blocked(Some("completed"), false, false, false));
        assert!(queue_blocked(Some("cancelled"), true, false, false));
    }
    #[test]
    fn bob_runtime_does_not_overwrite_ica_preferences_from_a_previous_selection() {
        let mut c = Composer::default();
        c.provider = Some("bob".into());
        c.model = Some("previous-ica-model".into());
        c.reasoning = Some("high".into());
        let body = composer_body(
            &with_runtime_defaults(&c, &json!({"ica":{"endpointKind":"custom"}})),
            "Hello",
            vec![],
        );
        assert_eq!(body["agentProvider"], "bob");
        for field in ["icaModel", "icaReasoningEffort", "icaEndpointKind"] {
            assert!(body[field].is_null());
        }
    }
}
