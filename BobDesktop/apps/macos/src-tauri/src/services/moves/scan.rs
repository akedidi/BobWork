//! Trusted scan snapshots and atomic publication of independently checked facts.
use super::{chat, models::*, native, store::bounded};
use crate::{db::Database, error::AppResult};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

pub(crate) fn context_for_conversation(db: &Database, cid: &str) -> AppResult<Option<Value>> {
    native::ensure(db)?;
    let row:Option<(String,String,String)>=db.connection().query_row("SELECT r.move_id,r.goal_id,g.agent_id FROM bot_watch_runs r JOIN moves m ON m.id=r.move_id JOIN move_goals g ON g.id=r.goal_id WHERE m.conversation_id=?1 AND r.state IN ('queued','running')",[cid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let Some((move_id, goal_id, owner)) = row else {
        return Ok(None);
    };
    let agent = chat::agents(db)?
        .into_iter()
        .find(|a| a.id == owner)
        .ok_or_else(|| super::store::invalid("Agent du suivi introuvable."))?;
    let goal = native::owned_goal(db, &agent, &goal_id)?;
    let settings = native::settings(db, &goal_id)?.unwrap_or(json!({}));
    let mut documents = vec![];
    if goal.input.enabled && !agent.paused {
        for id in settings["sourceIds"].as_array().into_iter().flatten() {
            let answer = native::context(
                db,
                &agent,
                &json!({"kind":"sources","goalId":goal_id,"sourceId":id,"query":goal.input.instruction}),
            )?;
            for mut doc in answer["documents"].as_array().cloned().unwrap_or_default() {
                let content: String = db.connection().query_row(
                    "SELECT content FROM bot_source_snapshots WHERE source_id=?1 AND hash=?2",
                    params![doc["sourceId"].as_str(), doc["hash"].as_str()],
                    |r| r.get(0),
                )?;
                doc["content"] = json!(content);
                documents.push(doc);
            }
        }
    }
    let context = json!({"moveId":move_id,"goalId":goal_id,"owner":owner,"objective":goal.input.instruction,"goalConfig":serde_json::to_string(&goal.input)?,"revision":settings["revision"],"documents":documents,"superseded":!goal.input.enabled || agent.paused});
    let mut stored = context.clone();
    for doc in stored["documents"].as_array_mut().into_iter().flatten() {
        doc.as_object_mut().map(|m| m.remove("content"));
    }
    db.connection().execute(
        "UPDATE bot_watch_runs SET context=?2,state='running' WHERE move_id=?1",
        params![move_id, stored.to_string()],
    )?;
    Ok(Some(context))
}
fn amount_supported(price: f64, quote: &str) -> bool {
    let Ok(pattern) =
        regex::Regex::new(r"(?:\d{1,3}(?:[ \x{00a0}\x{202f}]\d{3})+|\d+)(?:[,.]\d+)?")
    else {
        return false;
    };
    let supported = pattern.find_iter(quote).any(|m| {
        m.as_str()
            .replace([' ', '\u{00a0}', '\u{202f}'], "")
            .replace(',', ".")
            .parse::<f64>()
            .is_ok_and(|n| (n - price).abs() < 0.00001)
    });
    supported
}
pub(crate) fn finish(db: &Database, context: &Value, result: &Value) -> AppResult<String> {
    native::ensure(db)?;
    let mid = context["moveId"]
        .as_str()
        .ok_or_else(|| super::store::invalid("Analyse non enregistrée."))?;
    let goal_id = context["goalId"].as_str().unwrap_or("");
    let owner = context["owner"].as_str().unwrap_or("");
    let agent = chat::agents(db)?
        .into_iter()
        .find(|a| a.id == owner)
        .ok_or_else(|| super::store::invalid("Agent inconnu."))?;
    // Read current versions before the short commit section; repeat the goal check in it.
    let mut hashes = std::collections::BTreeMap::new();
    for doc in context["documents"].as_array().into_iter().flatten() {
        let current_docs = native::context(
            db,
            &agent,
            &json!({"kind":"sources","goalId":goal_id,"sourceId":doc["sourceId"],"query":""}),
        )?;
        for d in current_docs["documents"].as_array().into_iter().flatten() {
            if let (Some(id), Some(hash)) = (d["sourceId"].as_str(), d["hash"].as_str()) {
                hashes.insert(id.to_owned(), hash.to_owned());
            }
        }
    }
    let mut conn = db.connection();
    let tx = conn.transaction()?;
    let run: Option<String> = tx
        .query_row(
            "SELECT state FROM bot_watch_runs WHERE move_id=?1",
            [mid],
            |r| r.get(0),
        )
        .optional()?;
    if run.as_deref() != Some("running") {
        return Ok(
            "Cette analyse a déjà été traitée ; aucune nouvelle alerte n’a été créée.".into(),
        );
    }
    let current: Option<String> = tx
        .query_row(
            "SELECT config FROM move_goals WHERE id=?1 AND agent_id=?2",
            params![goal_id, owner],
            |r| r.get(0),
        )
        .optional()?;
    let cfgraw: Option<String> = tx
        .query_row(
            "SELECT state FROM bot_watch_state WHERE goal_id=?1",
            [goal_id],
            |r| r.get(0),
        )
        .optional()?;
    let cfg: Value = cfgraw
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or(json!({}));
    let manual: bool = tx.query_row(
        "SELECT manual FROM bot_watch_runs WHERE move_id=?1",
        [mid],
        |r| r.get(0),
    )?;
    let policy: Option<String> = tx
        .query_row("SELECT config FROM moves_settings WHERE id=1", [], |r| {
            r.get(0)
        })
        .optional()?;
    let policy: MovesSettings = policy
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let policy_stale = !manual && (!policy.enabled || super::store::quiet_at(&policy, Utc::now()));
    let stale = policy_stale
        || current.as_deref() != context["goalConfig"].as_str()
        || cfg["revision"] != context["revision"]
        || agent.paused
        || context["superseded"] == true
        || context["documents"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|d| {
                hashes
                    .get(d["sourceId"].as_str().unwrap_or(""))
                    .map(String::as_str)
                    != d["hash"].as_str()
            });
    if stale {
        tx.execute(
            "UPDATE bot_watch_runs SET state='superseded',result=?2 WHERE move_id=?1",
            params![mid, result.to_string()],
        )?;
        tx.commit()?;
        return Ok("Le suivi ou une source a changé pendant l’analyse. Aucune alerte issue de l’ancien état n’a été publiée.".into());
    }
    let mut created = 0;
    let mut rejected = result["rejected"].as_array().map(|a| a.len()).unwrap_or(0);
    for record in result["records"].as_array().into_iter().flatten() {
        let entity = record["entity_id"].as_str().unwrap_or("");
        let Some(doc) = context["documents"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d["sourceId"] == record["sourceId"] && d["hash"] == record["hash"])
        else {
            rejected += 1;
            continue;
        };
        let content = doc["content"].as_str().unwrap_or("");
        let lines = content.lines().collect::<Vec<_>>();
        let Some(start) = lines
            .iter()
            .position(|line| line.starts_with("## ") && native::contains_entity(line, entity))
        else {
            rejected += 1;
            continue;
        };
        let end = lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .find(|(_, line)| line.starts_with("## "))
            .map(|(i, _)| i)
            .unwrap_or(lines.len());
        let indices = record["evidence_lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| {
                n.as_u64()
                    .and_then(|n| n.checked_sub(1))
                    .map(|n| n as usize)
            })
            .collect::<std::collections::BTreeSet<_>>();
        if indices.is_empty() || indices.iter().any(|n| *n < start || *n >= end) {
            rejected += 1;
            continue;
        }
        let quote = indices
            .into_iter()
            .filter_map(|n| lines.get(n).copied())
            .collect::<Vec<_>>()
            .join("\n");
        let price = record["price"].as_f64();
        if entity.is_empty()
            || quote.is_empty()
            || quote != record["quote"].as_str().unwrap_or("")
            || price.is_some_and(|p| !p.is_finite() || !amount_supported(p, &quote))
        {
            rejected += 1;
            continue;
        }
        let old: Option<String> = tx
            .query_row(
                "SELECT state FROM bot_observations WHERE goal_id=?1 AND entity_id=?2",
                params![goal_id, entity],
                |r| r.get(0),
            )
            .optional()?;
        let previous: Value = old
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or(json!({}));
        let expiry = record["expires_on"]
            .as_str()
            .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let eligible = record["eligible"] == true
            && record["unavailable"] != true
            && !cfg["exclusions"]
                .as_object()
                .is_some_and(|m| m.contains_key(entity))
            && expiry.is_none_or(|d| d >= Utc::now().date_naive());
        let currency = record["currency"].as_str();
        let notified_price = if previous.get("notifiedPrice").is_some() {
            previous["notifiedPrice"].as_f64()
        } else {
            previous["price"].as_f64()
        };
        let notified_currency = if previous.get("notifiedCurrency").is_some() {
            previous["notifiedCurrency"].clone()
        } else {
            previous["currency"].clone()
        };
        let event = if eligible && previous["notified"] != true {
            Some("new".to_owned())
        } else if eligible
            && price
                .zip(notified_price)
                .is_some_and(|(new, old)| new < old)
            && record["currency"] == notified_currency
        {
            Some(format!(
                "price:{}:{}",
                currency.unwrap_or(""),
                price.unwrap_or_default()
            ))
        } else {
            None
        };
        let mut state = json!({"eligible":eligible,"price":price.or(previous["price"].as_f64()),"currency":record["currency"].as_str().or(previous["currency"].as_str()),"notified":previous["notified"]==true});
        state["notifiedPrice"] = json!(notified_price);
        state["notifiedCurrency"] = notified_currency;
        if let Some(event) = event {
            let key = format!("bot-watch:{goal_id}:{entity}:{event}");
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM moves WHERE dedupe_key=?1)",
                [&key],
                |r| r.get(0),
            )?;
            if !exists {
                let id = uuid::Uuid::new_v4().to_string();
                let now = Utc::now().to_rfc3339();
                let title = bounded(lines[start].trim_start_matches("## "), 150);
                let path = doc["path"].as_str().unwrap_or("");
                let output = format!(
                    "{} — {}\n\n{}{}\n\n[Source]({})",
                    title,
                    if event == "new" {
                        "nouvel élément pertinent"
                    } else {
                        "baisse de prix observée"
                    },
                    quote,
                    record["uncertainty"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(|s| format!("\n\nRéserve : {s}"))
                        .unwrap_or_default(),
                    path.replace(' ', "%20")
                );
                let item = Move {
                    id: id.clone(),
                    title: title.clone(),
                    summary: bounded(&quote, 2000),
                    why_now: "Information vérifiée dans une source du suivi.".into(),
                    kind: "follow_up".into(),
                    priority: "normal".into(),
                    confidence: 1.0,
                    action_prompt:
                        "Lire les faits et réserves de cette source, sans contact ni achat.".into(),
                    execution_mode: None,
                    owner_agent_id: Some(owner.into()),
                    source_quote: Some(quote.clone()),
                    goal_id: Some(goal_id.into()),
                    project_id: None,
                    sources: vec![MoveSource {
                        id: format!("file:{}", doc["sourceId"].as_str().unwrap_or("")),
                        kind: "file".into(),
                        title,
                        detail: quote.clone(),
                        project_id: None,
                        conversation_id: None,
                    }],
                    evidence_keys: vec![key.clone()],
                    scope_label: None,
                    state: "completed".into(),
                    feedback: None,
                    snoozed_until: None,
                    conversation_id: None,
                    task_id: None,
                    result: Some(output.clone()),
                    error: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                tx.execute("INSERT INTO moves(id,dedupe_key,payload,state,result,created_at,updated_at) VALUES(?1,?2,?3,'completed',?4,?5,?5)",params![id,key,serde_json::to_string(&item)?,output,now])?;
                created += 1;
            }
            state["notified"] = json!(true);
            state["notifiedPrice"] = json!(price);
            state["notifiedCurrency"] = record["currency"].clone();
        }
        tx.execute("INSERT INTO bot_observations VALUES(?1,?2,?3) ON CONFLICT(goal_id,entity_id) DO UPDATE SET state=excluded.state",params![goal_id,entity,state.to_string()])?;
    }
    tx.execute(
        "UPDATE bot_watch_runs SET state='finished',result=?2 WHERE move_id=?1",
        params![mid, result.to_string()],
    )?;
    tx.commit()?;
    Ok(if rejected > 0 {
        format!("Analyse partielle : {created} nouvelle(s) information(s) enregistrée(s), {rejected} élément(s) n’ont pas pu être vérifiés.")
    } else if created == 0 {
        "Aucune nouvelle information pertinente dans les sources vérifiées.".into()
    } else {
        format!("{created} nouvelle(s) information(s) pertinente(s) enregistrée(s).")
    })
}
pub(super) fn internal_scan(db: &Database, id: &str) -> bool {
    db.connection()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM bot_watch_runs WHERE move_id=?1 AND manual=0)",
            [id],
            |r| r.get(0),
        )
        .unwrap_or(false)
}

/// A successful later verification resolves the earlier scan blocker without
/// changing its task history or dismissing an unrelated permission request.
pub(super) fn superseded_failure(db: &Database, id: &str) -> bool {
    db.connection().query_row(
        "SELECT EXISTS(SELECT 1 FROM bot_watch_runs old WHERE old.move_id=?1 AND old.state='failed' AND EXISTS(SELECT 1 FROM bot_watch_runs newer WHERE newer.goal_id=old.goal_id AND newer.state='finished' AND newer.created_at>old.created_at))",
        [id], |row| row.get(0),
    ).unwrap_or(false)
}
