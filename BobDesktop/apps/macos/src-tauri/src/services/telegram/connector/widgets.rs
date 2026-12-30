//! Telegram HTML widgets (Bot API `sendWidget` / `widget_query`).
//!
//! # Trap (core.telegram.org/bots/widgets#requests-to-the-bot)
//! A visible widget in the private chat may send a **background** request when
//! it appears (and every ~5s while visible). The bot **cannot** tell that ping
//! apart from a button tap. Therefore:
//! - Background-safe opcodes are **read-only** (`refresh` / `status` / `ping`).
//! - `agent:start` (and similar) must **never** start or approve work by itself.
//! - Launching an agent requires a **separate** confirmation via a classic
//!   `callback_query` button (always a real tap). Dot / Bot tips live on macOS only.
use super::*;
use presentation::compact;

/// Widget request kinds. Only `Refresh*` may mutate widget *state* (status text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WidgetIntent {
    /// Read-only status refresh — safe for background pings and Actualiser.
    Refresh,
    /// Read-only approvals card refresh.
    RefreshApprovals,
    /// Read-only active work card refresh.
    RefreshActivity,
    /// Legacy Dot tips opcode — answered with desktop-only copy (no tip payload).
    RefreshBotTips,
    /// Probe that looks like “start the agent”. Must not execute; confirmation lives elsewhere.
    AgentStartProbe,
    Unknown,
}

/// Classify untrusted `widget_query.data` (1–64 bytes).
pub(super) fn classify_request(data: &str) -> WidgetIntent {
    let d = data.trim();
    match d {
        "refresh" | "status" | "ping" | "s" | "actualiser" => WidgetIntent::Refresh,
        "approvals" | "accords" | "refresh:approvals" => WidgetIntent::RefreshApprovals,
        "activity" | "travaux" | "refresh:activity" => WidgetIntent::RefreshActivity,
        "bot" | "tips" | "refresh:bot" | "suggestions" => WidgetIntent::RefreshBotTips,
        // Yesterday’s trap: treating this as confirmation. Background can emit it.
        "agent:start" | "agent:run" | "start" | "lancer" => WidgetIntent::AgentStartProbe,
        other if other.starts_with("agent:") => WidgetIntent::AgentStartProbe,
        _ => WidgetIntent::Unknown,
    }
}

/// Widget queries never confirm / start agents — only callback buttons do.
pub(super) fn may_execute_agent_from_widget(intent: WidgetIntent) -> bool {
    let _ = intent;
    false
}

/// True when this intent is allowed to update a read-only status card.
pub(super) fn is_status_refresh(intent: WidgetIntent) -> bool {
    matches!(
        intent,
        WidgetIntent::Refresh
            | WidgetIntent::RefreshApprovals
            | WidgetIntent::RefreshActivity
    )
}

fn widget_kind(intent: WidgetIntent) -> &'static str {
    match intent {
        WidgetIntent::RefreshApprovals => "approvals",
        WidgetIntent::RefreshActivity => "activity",
        _ => "status",
    }
}

fn status_html_for(kind: &str, title: &str, opcode: &str) -> String {
    // Keep tiny: ≤32 KiB UTF-8 and ≤4 KiB zlib. Auto-request is read-only opcode only.
    format!(
        r#"<style>
body{{margin:0;padding:10px 12px;font:var(--tg-text-font-size,15px)/var(--tg-text-line-height,1.35) system-ui;color:var(--tg-theme-text-color)}}
h1{{font-size:1.05em;margin:0 0 8px}}
.r{{margin:3px 0}}
.m{{color:var(--tg-theme-hint-color);font-size:.9em;margin-top:8px}}
button{{width:100%;margin-top:10px}}
</style>
<h1>{title}</h1>
<div class=r id=c></div>
<div class=r id=m></div>
<div class=r id=o></div>
<div class=r id=t></div>
<div class=r id=a></div>
<div class=m id=u></div>
<button type=button id=b>Actualiser</button>
<script>
var W=TelegramWidget,KIND={kind:?};
function paint(raw){{
  var d={{}};try{{d=typeof raw==='string'?JSON.parse(raw||'{{}}'):(raw||{{}})}}catch(e){{return}}
  c.textContent=d.c||'—';m.textContent=d.m||'—';o.textContent=d.o||'—';
  t.textContent=d.t||'—';a.textContent=d.a||'—';u.textContent=d.u||'';
}}
function apply(){{paint(W.chatData)}}
W.onEvent('chatDataChanged',apply);apply();
function go(){{W.request({opcode:?}).then(function(ans){{if(ans&&ans.result)paint(ans.result)}},function(){{}})}}
b.addEventListener('click',go);
/* Background ping: read-only refresh opcode only — never agent launch */
go();
W.ready&&W.ready();
</script>"#
    )
}

fn status_html() -> String {
    status_html_for("status", "Statut Bob Work", "refresh")
}

/// Compact chat_data / answer payload (≤1024 bytes).
pub(super) fn status_chat_data(
    conversation: &str,
    mode: &str,
    model: &str,
    tasks_line: &str,
    approvals_line: &str,
) -> String {
    let now = chrono::Local::now().format("%H:%M").to_string();
    let payload = json!({
        "c": compact(&format!("💬 {conversation}"), 80),
        "m": compact(&format!("Mode · {mode}"), 60),
        "o": compact(&format!("Modèle · {model}"), 80),
        "t": compact(tasks_line, 60),
        "a": compact(approvals_line, 60),
        "u": format!("Mis à jour {now}"),
    });
    let mut raw = payload.to_string();
    if raw.len() > 1024 {
        raw.truncate(1024);
    }
    raw
}

async fn collect_status(local: &LocalApi, s: &Session) -> AppResult<String> {
    let conversation = if let Some(cid) = s.composer.conversation.as_deref() {
        let all = local.get("/conversations").await.unwrap_or_else(|_| json!({}));
        native::conversation_values(&all)
            .into_iter()
            .find(|c| c["id"] == cid)
            .map(|c| presentation::conversation_title(&c))
            .unwrap_or_else(|| "Conversation sélectionnée".into())
    } else {
        "Aucune conversation sélectionnée".into()
    };
    let bootstrap = local.get("/bootstrap").await.unwrap_or_else(|_| json!({}));
    let model = s
        .composer
        .model
        .as_deref()
        .or_else(|| bootstrap["ica"]["defaultModel"].as_str())
        .filter(|v| !v.is_empty())
        .unwrap_or("modèle configuré");
    let mode = presentation::mode(&s.composer.mode);
    let tasks = local.get("/tasks").await.unwrap_or_else(|_| json!({}));
    let active = items(&tasks, "tasks")
        .iter()
        .filter(|t| {
            matches!(
                t["status"].as_str().or(t["state"].as_str()).unwrap_or(""),
                "running" | "queued" | "active" | "in_progress" | "pending"
            )
        })
        .count();
    let approvals = local.get("/approvals").await.unwrap_or_else(|_| json!({}));
    let pending = items(&approvals, "approvals").len();
    Ok(status_chat_data(
        &conversation,
        mode,
        model,
        &format!("⚡ {active} travail(aux) actif(s)"),
        &format!("✅ {pending} accord(s) en attente"),
    ))
}

async fn collect_approvals(local: &LocalApi) -> AppResult<String> {
    let approvals = local.get("/approvals").await.unwrap_or_else(|_| json!({}));
    let list = items(&approvals, "approvals");
    let now = chrono::Local::now().format("%H:%M").to_string();
    let mut lines = vec![format!("✅ {} accord(s) en attente", list.len())];
    for item in list.iter().take(3) {
        let title = item["humanDescription"]
            .as_str()
            .or(item["title"].as_str())
            .unwrap_or("Accord");
        lines.push(compact(&format!("• {title}"), 80));
    }
    if list.is_empty() {
        lines.push("Rien à approuver pour l’instant.".into());
    }
    lines.push(format!("Mis à jour {now} · lecture seule"));
    let payload = json!({
        "c": lines.first().cloned().unwrap_or_default(),
        "m": lines.get(1).cloned().unwrap_or_default(),
        "o": lines.get(2).cloned().unwrap_or_default(),
        "t": lines.get(3).cloned().unwrap_or_default(),
        "a": lines.get(4).cloned().unwrap_or_default(),
        "u": lines.last().cloned().unwrap_or_default(),
    });
    let mut raw = payload.to_string();
    if raw.len() > 1024 {
        raw.truncate(1024);
    }
    Ok(raw)
}

async fn collect_activity(local: &LocalApi) -> AppResult<String> {
    let tasks = local.get("/tasks").await.unwrap_or_else(|_| json!({}));
    let list: Vec<_> = items(&tasks, "tasks")
        .into_iter()
        .filter(|t| {
            matches!(
                t["status"].as_str().or(t["state"].as_str()).unwrap_or(""),
                "running" | "queued" | "active" | "in_progress" | "starting" | "awaiting_info"
            )
        })
        .collect();
    let now = chrono::Local::now().format("%H:%M").to_string();
    let mut lines = vec![format!("⚡ {} travail(aux) actif(s)", list.len())];
    for item in list.iter().take(3) {
        let title = item["objective"]
            .as_str()
            .or(item["title"].as_str())
            .unwrap_or("Travail");
        lines.push(compact(&format!("• {title}"), 80));
    }
    if list.is_empty() {
        lines.push("Aucun travail en cours.".into());
    }
    lines.push(format!("Mis à jour {now} · lecture seule"));
    let payload = json!({
        "c": lines.first().cloned().unwrap_or_default(),
        "m": lines.get(1).cloned().unwrap_or_default(),
        "o": lines.get(2).cloned().unwrap_or_default(),
        "t": lines.get(3).cloned().unwrap_or_default(),
        "a": lines.get(4).cloned().unwrap_or_default(),
        "u": lines.last().cloned().unwrap_or_default(),
    });
    let mut raw = payload.to_string();
    if raw.len() > 1024 {
        raw.truncate(1024);
    }
    Ok(raw)
}

async fn collect_for_intent(
    _app: Option<&tauri::AppHandle>,
    local: &LocalApi,
    s: &Session,
    intent: WidgetIntent,
) -> AppResult<String> {
    match intent {
        WidgetIntent::RefreshApprovals => collect_approvals(local).await,
        WidgetIntent::RefreshActivity => collect_activity(local).await,
        // Dot tips are macOS-only — never pack suggestions into Telegram widgets.
        WidgetIntent::RefreshBotTips => Ok(json!({
            "c": "Dot / Bot — macOS uniquement",
            "m": "Ouvrez Bob Work → barre latérale → Bot.",
            "o": "Telegram ne relaie pas les suggestions.",
            "t": "",
            "a": "",
            "u": "client distant pour le chat Bob",
        })
        .to_string()),
        _ => collect_status(local, s).await,
    }
}

fn chat_data_as_text(raw: &str) -> String {
    let v: Value = serde_json::from_str(raw).unwrap_or_default();
    [
        v["c"].as_str().unwrap_or("—"),
        v["m"].as_str().unwrap_or("—"),
        v["o"].as_str().unwrap_or("—"),
        v["t"].as_str().unwrap_or("—"),
        v["a"].as_str().unwrap_or("—"),
        v["u"].as_str().unwrap_or(""),
    ]
    .into_iter()
    .filter(|line| !line.is_empty())
    .collect::<Vec<_>>()
    .join("\n")
}

/// Handle an incoming `widget_query`. Never starts an agent.
pub(super) async fn handle_query(
    app: &tauri::AppHandle,
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
    query: &Value,
) -> AppResult<()> {
    let id = query["id"].as_str().unwrap_or("");
    if id.is_empty() {
        return Err(auth::invalid());
    }
    let from = query["from"]["id"].as_i64();
    if from != Some(pair.user) {
        let _ = api
            .call("answerWidgetQuery", json!({"widget_query_id": id}))
            .await;
        return Ok(());
    }
    let data = query["data"].as_str().unwrap_or("");
    let intent = classify_request(data);

    // Hard rule: widget path never executes agent start / approvals.
    debug_assert!(!may_execute_agent_from_widget(intent));

    if is_status_refresh(intent) {
        let chat_data = collect_for_intent(Some(app), local, s, intent).await?;
        if let (Some(chat), Some(message_id)) = (
            query["chat"]["id"].as_i64(),
            query["message_id"].as_i64(),
        ) {
            let _ = api
                .call(
                    "editMessageWidgetData",
                    json!({
                        "chat_id": chat,
                        "message_id": message_id,
                        "chat_data": chat_data,
                    }),
                )
                .await;
        }
        let _ = api
            .call(
                "answerWidgetQuery",
                json!({"widget_query_id": id, "data": chat_data}),
            )
            .await;
        let _ = widget_kind(intent);
        return Ok(());
    }

    if matches!(
        intent,
        WidgetIntent::AgentStartProbe | WidgetIntent::RefreshBotTips
    ) {
        // Never execute; Dot tips / launches stay on macOS Desktop.
        let _ = api
            .call(
                "answerWidgetQuery",
                json!({
                    "widget_query_id": id,
                    "data": "{\"ok\":false,\"need\":\"desktop\"}"
                }),
            )
            .await;
        return dot::explain(api, pair, s).await;
    }

    let _ = api
        .call(
            "answerWidgetQuery",
            json!({"widget_query_id": id, "data": "{\"ok\":false}"}),
        )
        .await;
    let _ = app;
    Ok(())
}

/// Text+callback fallback when `sendWidget` is unavailable: Actualiser only.
pub(super) async fn send_status_fallback_card(
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
) -> AppResult<()> {
    let chat_data = collect_status(local, s).await?;
    let text = format!(
        "**Statut Bob Work**\nLecture seule. Actualiser recharge l’état — cela ne lance pas d’agent.\n\n{}",
        chat_data_as_text(&chat_data)
    );
    let rows = vec![
        vec![s.button(pair, "Actualiser", Action::WidgetStatus)],
        vec![s.button(pair, "⌂ Accueil", Action::Menu("accueil".into()))],
    ];
    api.say(pair.chat, &text, keyboard(rows)).await
}

async fn show_readonly_widget(
    app: Option<&tauri::AppHandle>,
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
    intent: WidgetIntent,
    title: &str,
    opcode: &str,
    caption: &str,
    fallback_action: Action,
) -> AppResult<()> {
    let chat_data = collect_for_intent(app, local, s, intent).await?;
    let html = status_html_for(widget_kind(intent), title, opcode);
    let body = json!({
        "chat_id": pair.chat,
        "html": html,
        "height": 260,
        "chat_data": chat_data,
        "allow_queries": true,
        "caption": caption,
    });
    if api.call("sendWidget", body).await.is_ok() {
        return Ok(());
    }
    let text = format!(
        "**{title}**\nLecture seule. Actualiser recharge l’état — cela ne lance pas d’agent.\n\n{}",
        chat_data_as_text(&chat_data)
    );
    let rows = vec![
        vec![s.button(pair, "Actualiser", fallback_action)],
        vec![s.button(pair, "⌂ Accueil", Action::Menu("accueil".into()))],
    ];
    api.say(pair.chat, &text, keyboard(rows)).await
}

pub(super) async fn show_status(
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
) -> AppResult<()> {
    show_readonly_widget(
        None,
        api,
        local,
        pair,
        s,
        WidgetIntent::Refresh,
        "Statut Bob Work",
        "refresh",
        "Statut Bob Work — lecture seule.",
        Action::WidgetStatus,
    )
    .await
}

pub(super) async fn show_approvals(
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
) -> AppResult<()> {
    show_readonly_widget(
        None,
        api,
        local,
        pair,
        s,
        WidgetIntent::RefreshApprovals,
        "Accords en attente",
        "approvals",
        "Accords — lecture seule (pas d’approbation ici).",
        Action::WidgetApprovals,
    )
    .await
}

pub(super) async fn show_activity(
    api: &TelegramApi,
    local: &LocalApi,
    pair: &Pair,
    s: &mut Session,
) -> AppResult<()> {
    show_readonly_widget(
        None,
        api,
        local,
        pair,
        s,
        WidgetIntent::RefreshActivity,
        "Travaux actifs",
        "activity",
        "Travaux — lecture seule.",
        Action::WidgetActivity,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_opcodes_are_read_only_and_safe_for_background() {
        for data in ["refresh", "status", "ping", "s", "actualiser", " refresh "] {
            let intent = classify_request(data);
            assert_eq!(intent, WidgetIntent::Refresh);
            assert!(is_status_refresh(intent));
            assert!(!may_execute_agent_from_widget(intent));
        }
        for (data, want) in [
            ("approvals", WidgetIntent::RefreshApprovals),
            ("activity", WidgetIntent::RefreshActivity),
        ] {
            let intent = classify_request(data);
            assert_eq!(intent, want);
            assert!(is_status_refresh(intent));
            assert!(!may_execute_agent_from_widget(intent));
        }
        // Legacy bot/tips opcodes are classified but never treated as status refresh.
        assert_eq!(classify_request("bot"), WidgetIntent::RefreshBotTips);
        assert!(!is_status_refresh(WidgetIntent::RefreshBotTips));
        assert!(!may_execute_agent_from_widget(WidgetIntent::RefreshBotTips));
    }

    #[test]
    fn agent_start_widget_request_never_executes() {
        // The trap: visible widget background ping could carry the same data as a tap.
        for data in ["agent:start", "agent:run", "start", "lancer", "agent:confirm"] {
            let intent = classify_request(data);
            assert_eq!(intent, WidgetIntent::AgentStartProbe);
            assert!(!is_status_refresh(intent));
            assert!(
                !may_execute_agent_from_widget(intent),
                "{data} must not start an agent from widget_query"
            );
        }
    }

    #[test]
    fn status_html_never_embeds_agent_start_request() {
        let html = status_html();
        assert!(html.contains("Actualiser"));
        assert!(html.contains("Statut Bob Work"));
        assert!(html.contains("request(\"refresh\")") || html.contains("request('refresh')"));
        assert!(!html.contains("agent:start"));
        assert!(!html.contains("agent:run"));
        assert!(html.contains("request(\"refresh\")") || html.contains("request('refresh')"));
        assert!(html.as_bytes().len() < 4096, "keep well under zlib budget");
        // Dot tip widgets are retired — status cards stay Bob remote status only.
        assert!(!html.contains("Suggestions Bot"));
    }

    #[test]
    fn status_chat_data_fits_telegram_limit() {
        let raw = status_chat_data(
            "Conversation très longue ".repeat(20).as_str(),
            "Agent",
            "Qwen3.8-27B-4bit",
            "⚡ 3 travail(aux) actif(s)",
            "✅ 2 accord(s) en attente",
        );
        assert!(raw.len() <= 1024);
        assert!(raw.contains("Mode"));
    }

    #[test]
    fn bot_start_confirm_path_stays_distinct_from_widget_refresh() {
        // Document the product split: refresh ≠ confirm; Dot launch is desktop-only.
        assert_ne!(classify_request("refresh"), classify_request("agent:start"));
        assert!(!may_execute_agent_from_widget(classify_request("agent:start")));
        assert_eq!(classify_request("start-confirm"), WidgetIntent::Unknown);
        assert!(!is_status_refresh(classify_request("bot")));
    }
}
