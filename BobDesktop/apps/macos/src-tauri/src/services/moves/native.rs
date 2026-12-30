//! Native storage adapter for the bounded conversational Bot façade.
//! No experiment data or second database is imported.
use super::{
    chat,
    models::*,
    store::{bounded, invalid},
    MovesService,
};
use crate::{db::Database, error::AppResult};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, str::FromStr};

pub(super) fn ensure(db: &Database) -> AppResult<()> {
    db.connection().execute_batch("CREATE TABLE IF NOT EXISTS bot_watch_state(goal_id TEXT PRIMARY KEY REFERENCES move_goals(id) ON DELETE CASCADE,state TEXT NOT NULL,revision INTEGER NOT NULL DEFAULT 1); CREATE TABLE IF NOT EXISTS bot_source_snapshots(source_id TEXT NOT NULL,hash TEXT NOT NULL,content TEXT NOT NULL,PRIMARY KEY(source_id,hash)); CREATE TABLE IF NOT EXISTS bot_watch_runs(move_id TEXT PRIMARY KEY,goal_id TEXT NOT NULL,context TEXT,result TEXT,manual INTEGER NOT NULL DEFAULT 0,state TEXT NOT NULL DEFAULT 'queued',created_at TEXT NOT NULL); CREATE TABLE IF NOT EXISTS bot_observations(goal_id TEXT NOT NULL,entity_id TEXT NOT NULL,state TEXT NOT NULL,PRIMARY KEY(goal_id,entity_id));")?;
    Ok(())
}
pub(super) fn settings(db: &Database, id: &str) -> AppResult<Option<Value>> {
    let raw: Option<String> = db
        .connection()
        .query_row(
            "SELECT state FROM bot_watch_state WHERE goal_id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    raw.map(|s| serde_json::from_str(&s).map_err(Into::into))
        .transpose()
}
pub(super) fn owned_goal(db: &Database, agent: &chat::Agent, id: &str) -> AppResult<MoveGoal> {
    let owner: Option<String> = db
        .connection()
        .query_row("SELECT agent_id FROM move_goals WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    if owner.as_deref() != Some(&agent.id) {
        return Err(invalid("Ce suivi n’appartient pas à cet agent."));
    }
    MovesService::goals(db)?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| invalid("Suivi introuvable."))
}
fn words(s: &str) -> std::collections::BTreeSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(str::to_owned)
        .collect()
}
pub(super) fn context(db: &Database, agent: &chat::Agent, args: &Value) -> AppResult<Value> {
    ensure(db)?;
    let kind = args["kind"].as_str().unwrap_or("catalog");
    let query = args["query"].as_str().unwrap_or("");
    let state = chat::status(db, agent)?;
    if kind == "catalog" || kind == "state" {
        let mut value = state;
        let mut watches = BTreeMap::new();
        for goal in value["responsibilities"].as_array().into_iter().flatten() {
            if let Some(id) = goal["id"].as_str() {
                if let Some(s) = settings(db, id)? {
                    watches.insert(id.to_owned(), s);
                }
            }
        }
        value["watchSettings"] = json!(watches);
        let attachments:Option<String>=db.connection().query_row("SELECT attachments FROM messages WHERE conversation_id=?1 AND author='user' ORDER BY created_at DESC LIMIT 1",[&agent.conversation_id],|r|r.get(0)).optional()?;
        value["hasAttachments"] = json!(attachments
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_array().map(|a| !a.is_empty()))
            .unwrap_or(false));
        return Ok(value);
    }
    if kind == "recent" {
        let c = db.connection();
        let mut q=c.prepare("SELECT author,content FROM messages WHERE conversation_id=?1 AND author IN ('user','assistant') AND send_state='sent' ORDER BY created_at DESC LIMIT 5")?;
        let mut rows=q.query_map([&agent.conversation_id],|r|Ok(json!({"role":r.get::<_,String>(0)?,"content":bounded(&r.get::<_,String>(1)?,1000)})))?.collect::<Result<Vec<_>,_>>()?;
        rows.reverse();
        return Ok(json!({"messages":rows}));
    }
    if kind == "memory" {
        let requested = args["scope"].as_str().unwrap_or("").to_lowercase();
        let notes = state["notes"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|n| {
                requested.is_empty()
                    || n["scopeLabel"]
                        .as_str()
                        .is_some_and(|s| s.to_lowercase() == requested)
            })
            .map(|mut n| {
                n["content"] = json!(bounded(n["content"].as_str().unwrap_or(""), 1800));
                n
            })
            .collect::<Vec<_>>();
        return Ok(json!({"notes":notes}));
    }
    if kind == "tasks" || kind == "findings" {
        let terms = words(query);
        let offset = args["offset"].as_u64().unwrap_or(0).min(1000) as usize;
        let limit = args["limit"].as_u64().unwrap_or(8).clamp(1, 10) as usize;
        let mut items = MovesService::list(db)?
            .into_iter()
            .filter(|m| {
                chat::owner_of_move(db, m).is_ok_and(|id| id == agent.id)
                    && m.state != "cancelled"
                    && m.state != "dismissed"
            })
            .filter(|m| {
                if kind == "tasks" {
                    m.execution_mode.is_some()
                } else {
                    m.execution_mode.is_none()
                }
            })
            .filter(|m| !is_excluded(db, m).unwrap_or(true))
            .collect::<Vec<_>>();
        if !terms.is_empty() {
            let matched = items
                .iter()
                .filter(|m| !words(&m.title).is_disjoint(&terms))
                .cloned()
                .collect::<Vec<_>>();
            if !matched.is_empty() {
                items = matched;
            }
        }
        let total = items.len();
        let rows=items.into_iter().skip(offset).take(limit).map(|m|json!({"id":m.id,"title":m.title,"state":m.state,"result":m.result.as_deref().map(|s|bounded(s,1800)),"summary":bounded(&m.summary,700),"conversationId":m.conversation_id,"sources":m.sources})).collect::<Vec<_>>();
        return Ok(
            json!({"items":rows,"total":total,"nextOffset":(offset+limit<total).then_some(offset+limit)}),
        );
    }
    if kind == "history" {
        let terms = words(query);
        let c = db.connection();
        let mut q=c.prepare("SELECT m.id,m.content,m.conversation_id,c.title FROM messages m JOIN conversations c ON c.id=m.conversation_id WHERE c.archived=0 AND m.author='user' AND m.send_state='sent' AND (?1='primary' OR c.id=?2 OR EXISTS(SELECT 1 FROM moves w WHERE w.conversation_id=c.id AND json_extract(w.payload,'$.ownerAgentId')=?1)) ORDER BY m.created_at DESC LIMIT 400")?;
        let mut rows=q.query_map(params![agent.id,agent.conversation_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?.collect::<Result<Vec<_>,_>>()?.into_iter().filter_map(|(id,text,cid,title)|{
            let score=words(&text).intersection(&terms).count();
            (score>0 && !text.to_lowercase().starts_with("retrouve notre")).then(|| (score,json!({"messageId":id,"quote":bounded(&text,1200),"conversationId":cid,"title":title,"url":format!("/chat/{cid}")})))
        }).collect::<Vec<_>>();
        rows.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        return Ok(json!({"history":rows.into_iter().take(4).map(|(_,v)|v).collect::<Vec<_>>()}));
    }
    if kind == "sources" {
        let goal = args["goalId"].as_str();
        let selected = if let Some(id) = goal {
            owned_goal(db, agent, id)?;
            settings(db, id)?.map(|s| s["sourceIds"].as_array().cloned().unwrap_or_default())
        } else {
            None
        };
        let rows = {
            let c = db.connection();
            let mut q=c.prepare("SELECT id,path,label,project_id FROM moves_sources WHERE agent_id=?1 ORDER BY created_at DESC LIMIT 30")?;
            let values = q
                .query_map([&agent.id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            values
        };
        let terms = words(query);
        let mut docs = vec![];
        let mut unavailable = vec![];
        for (id, path, label, project) in rows {
            if args["sourceId"].as_str().is_some_and(|wanted| wanted != id) {
                continue;
            }
            if selected
                .as_ref()
                .is_some_and(|ids| !ids.iter().any(|v| v.as_str() == Some(&id)))
            {
                continue;
            }
            let path = match super::chat::checked_file(
                db,
                (!project.is_empty()).then_some(project.as_str()),
                &path,
            ) {
                Ok(path) => path,
                Err(_) => {
                    unavailable.push(label);
                    continue;
                }
            };
            let mut bytes = Vec::new();
            if std::fs::File::open(&path)
                .and_then(|f| f.take(150_000).read_to_end(&mut bytes))
                .is_err()
            {
                unavailable.push(label);
                continue;
            }
            let content =
                crate::security::secret_redaction::redact_secrets(&String::from_utf8_lossy(&bytes));
            let hash = format!("{:x}", Sha256::digest(content.as_bytes()));
            db.connection().execute(
                "INSERT OR IGNORE INTO bot_source_snapshots VALUES(?1,?2,?3)",
                params![id, hash, content],
            )?;
            let snapshot_path = if let Some(parent) = db.storage_path().and_then(|p| p.parent()) {
                let directory = parent.join("bot-source-snapshots");
                std::fs::create_dir_all(&directory)?;
                let snapshot = directory.join(format!("{hash}.md"));
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&snapshot)
                {
                    Ok(mut file) => {
                        use std::io::Write;
                        file.write_all(content.as_bytes())?;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error.into()),
                }
                snapshot
            } else {
                path.clone()
            };
            let mut paragraphs = content
                .split("\n\n")
                .enumerate()
                .map(|(i, p)| (words(p).intersection(&terms).count(), i, p))
                .collect::<Vec<_>>();
            paragraphs.sort_by_key(|(score, _, _)| std::cmp::Reverse(*score));
            let score = paragraphs.iter().take(3).map(|p| p.0).sum::<usize>();
            let mut picked = paragraphs.into_iter().take(4).collect::<Vec<_>>();
            picked.sort_by_key(|p| p.1);
            let excerpt = bounded(
                &picked
                    .into_iter()
                    .map(|p| p.2)
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                4200,
            );
            docs.push((score,json!({"sourceId":id,"title":label,"path":snapshot_path,"originalPath":path,"hash":hash,"content":excerpt,"partial":excerpt.len()<content.len()})));
        }
        docs.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        return Ok(
            json!({"documents":docs.into_iter().take(3).map(|(_,d)|d).collect::<Vec<_>>(),"unavailable":unavailable}),
        );
    }
    Err(invalid("Lecture Bot inconnue."))
}
fn next_run(cron: &str, timezone: &str) -> AppResult<String> {
    let zone = timezone
        .parse::<chrono_tz::Tz>()
        .map_err(|_| invalid("Fuseau horaire invalide."))?;
    let fields = cron.split_whitespace().collect::<Vec<_>>();
    if fields.len() != 5 {
        return Err(invalid("L’horaire doit contenir cinq champs cron."));
    }
    let weekday_number = |value: &str| -> Option<u32> {
        match value.to_uppercase().as_str() {
            "SUN" => Some(0),
            "MON" => Some(1),
            "TUE" => Some(2),
            "WED" => Some(3),
            "THU" => Some(4),
            "FRI" => Some(5),
            "SAT" => Some(6),
            v => v.parse::<u32>().ok().filter(|n| *n <= 7),
        }
    };
    let mut days = std::collections::BTreeSet::new();
    for term in fields[4].split(',') {
        let (base, step) = if let Some((b, s)) = term.split_once('/') {
            (
                b,
                s.parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0 && *n <= 7)
                    .ok_or_else(|| invalid("Pas de semaine invalide."))?,
            )
        } else {
            (term, 1)
        };
        let (start, end) = if base == "*" || base == "?" {
            (0, 6)
        } else if let Some((a, b)) = base.split_once('-') {
            (
                weekday_number(a).ok_or_else(|| invalid("Jour invalide."))?,
                weekday_number(b).ok_or_else(|| invalid("Jour invalide."))?,
            )
        } else {
            let n = weekday_number(base).ok_or_else(|| invalid("Jour invalide."))?;
            (n, if term.contains('/') { 6 } else { n })
        };
        if start > end {
            return Err(invalid("Intervalle de jours invalide."));
        }
        for day in (start..=end).step_by(step as usize) {
            days.insert(day % 7 + 1);
        }
    }
    let week = days
        .into_iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let expression = format!(
        "0 {} {} {} {} {}",
        fields[0], fields[1], fields[2], fields[3], week
    );
    let schedule =
        cron::Schedule::from_str(&expression).map_err(|_| invalid("Horaire cron invalide."))?;
    schedule
        .after(&Utc::now().with_timezone(&zone))
        .next()
        .map(|d| d.with_timezone(&Utc).to_rfc3339())
        .ok_or_else(|| invalid("Aucune prochaine échéance."))
}
pub(super) fn watch(db: &Database, agent: &chat::Agent, args: &Value) -> AppResult<Value> {
    ensure(db)?;
    let kind = args["kind"]
        .as_str()
        .ok_or_else(|| invalid("Modification de suivi manquante."))?;
    if !["watch_create", "watch_update", "watch_pause", "watch_resume", "watch_remove", "exclude", "unexclude", "scan_now"].contains(&kind) {
        return Err(invalid("Modification de suivi inconnue."));
    }
    let creating = kind == "watch_create";
    let previous = if creating {
        None
    } else {
        Some(owned_goal(
            db,
            agent,
            args["target_id"]
                .as_str()
                .ok_or_else(|| invalid("Suivi manquant."))?,
        )?)
    };
    let existing = if let Some(g) = &previous {
        settings(db, &g.id)?
    } else {
        None
    };
    let mut cfg=existing.unwrap_or_else(||json!({"instruction":previous.as_ref().map(|g|g.input.instruction.as_str()).unwrap_or(""),"constraints":{},"exclusions":{},"sourceIds":[],"timezone":"Europe/Paris","revision":0}));
    let previous_revision = cfg["revision"].as_u64().unwrap_or(0);
    if let Some(rev) = args["expectedRevision"].as_u64() {
        if cfg["revision"].as_u64().unwrap_or(0) != rev {
            return Err(invalid(
                "Le suivi a changé. Aucune ancienne modification n’a été réappliquée.",
            ));
        }
    }
    if kind == "watch_remove" {
        let goal = previous.as_ref().ok_or_else(|| invalid("Suivi manquant."))?;
        return chat::manage(db, &agent.conversation_id, &json!({"action":"remove_goal","id":goal.id}));
    }
    if kind == "scan_now" {
        let goal = previous
            .as_ref()
            .ok_or_else(|| invalid("Suivi manquant."))?;
        if !goal.input.enabled || agent.paused {
            return Ok(json!({"paused":true,"saved":false}));
        }
        if cfg["sourceIds"].as_array().is_none_or(|a| a.is_empty()) {
            return Ok(json!({"noSources":true,"saved":false}));
        }
        let active:Option<String>=db.connection().query_row("SELECT move_id FROM bot_watch_runs WHERE goal_id=?1 AND state IN ('queued','running')",[&goal.id],|r|r.get(0)).optional()?;
        if let Some(id) = active {
            db.connection()
                .execute("UPDATE bot_watch_runs SET manual=1 WHERE move_id=?1", [&id])?;
            return Ok(json!({"scanQueued":true,"alreadyRunning":true,"saved":true,"id":id}));
        }
        cfg["manualScan"] = json!(true);
        cfg["nextRun"] = json!(Utc::now().to_rfc3339());
        db.connection().execute(
            "UPDATE bot_watch_state SET state=?2 WHERE goal_id=?1",
            params![goal.id, cfg.to_string()],
        )?;
        return Ok(json!({"scanQueued":true,"saved":true,"id":goal.id}));
    }
    let mut enabled = args["enabled"]
        .as_bool()
        .or_else(|| previous.as_ref().map(|g| g.input.enabled))
        .unwrap_or(true);
    if creating {
        cfg["instruction"] = args["text"].clone();
    }
    if kind == "watch_pause" {
        enabled = false;
    }
    if kind == "watch_resume" {
        enabled = true;
    }
    for change in args["changes"].as_array().into_iter().flatten() {
        let key = change["key"]
            .as_str()
            .unwrap_or("")
            .trim()
            .trim_start_matches("constraints.");
        if key.is_empty()
            || key.contains('.')
            || [
                "exclusions",
                "sourceIds",
                "cron",
                "enabled",
                "revision",
                "instruction",
            ]
            .contains(&key)
        {
            return Err(invalid("Ce champ interne n’est pas un critère."));
        }
        cfg["constraints"][key] = change["value"].clone();
    }
    if kind == "exclude" || kind == "unexclude" {
        let entity = args["entity_id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() < 160)
            .ok_or_else(|| invalid("Élément à exclure manquant."))?;
        if kind == "exclude" {
            cfg["exclusions"][entity] = args["text"].clone();
        } else if let Some(m) = cfg["exclusions"].as_object_mut() {
            m.remove(entity);
        }
    }
    for key in ["cron", "timezone"] {
        if !args[key].is_null() {
            cfg[key] = args[key].clone();
        }
    }
    if let Some(ids) = args["sourceIds"].as_array() {
        for id in ids {
            let id = id.as_str().ok_or_else(|| invalid("Source invalide."))?;
            let owned: bool = db.connection().query_row(
                "SELECT EXISTS(SELECT 1 FROM moves_sources WHERE id=?1 AND agent_id=?2)",
                params![id, agent.id],
                |r| r.get(0),
            )?;
            if !owned {
                return Err(invalid("Source non connectée à cet agent."));
            }
        }
        cfg["sourceIds"] = json!(ids);
    }
    let cron = cfg["cron"].as_str().unwrap_or("");
    cfg["nextRun"] = if cron.is_empty() || !enabled {
        Value::Null
    } else {
        json!(next_run(
            cron,
            cfg["timezone"].as_str().unwrap_or("Europe/Paris")
        )?)
    };
    cfg["revision"] = json!(cfg["revision"].as_u64().unwrap_or(0) + 1);
    let title = args["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| previous.as_ref().map(|g| g.input.title.as_str()))
        .ok_or_else(|| invalid("Nom du suivi manquant."))?;
    let instruction = format!(
        "{}\nCritères actuels prioritaires : {}\nExclusions utilisateur obligatoires : {}",
        cfg["instruction"].as_str().unwrap_or(""),
        cfg["constraints"],
        cfg["exclusions"]
    );
    let id = previous
        .as_ref()
        .map(|g| g.id.clone())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let input = MoveGoalInput {
        title: title.trim().to_owned(),
        instruction,
        project_id: previous.as_ref().and_then(|g| g.input.project_id.clone()),
        enabled,
    };
    if input.title.is_empty()
        || input.title.chars().count() > 120
        || input.instruction.chars().count() > 8000
    {
        return Err(invalid("Nom ou critères de suivi trop volumineux."));
    }
    let now = Utc::now().to_rfc3339();
    {
        let mut conn = db.connection();
        let tx = conn.transaction()?;
        if creating {
            let count: u32 = tx.query_row("SELECT count(*) FROM move_goals", [], |r| r.get(0))?;
            if count >= 30 {
                return Err(invalid("La limite de suivis est atteinte."));
            }
            tx.execute("INSERT INTO move_goals(id,config,agent_id,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",params![id,serde_json::to_string(&input)?,agent.id,now])?;
        } else {
            // Source and schedule edits can leave the goal instruction intact.
            // Recheck their revision under the same transaction as the write.
            let current_revision: Option<u64> = tx.query_row(
                "SELECT revision FROM bot_watch_state WHERE goal_id=?1",
                [&id],
                |row| row.get(0),
            ).optional()?;
            if current_revision.unwrap_or(0) != previous_revision {
                return Err(invalid("Le suivi a changé pendant la modification ; aucune ancienne valeur n’a été écrite."));
            }
            let expected = previous
                .as_ref()
                .map(|g| serde_json::to_string(&g.input))
                .transpose()?
                .unwrap_or_default();
            let changed=tx.execute("UPDATE move_goals SET config=?2,updated_at=?3 WHERE id=?1 AND agent_id=?4 AND config=?5",params![id,serde_json::to_string(&input)?,now,agent.id,expected])?;
            if changed != 1 {
                return Err(invalid("Le suivi a changé pendant la modification ; aucune ancienne valeur n’a été écrite."));
            }
        }
        tx.execute("INSERT INTO bot_watch_state(goal_id,state,revision) VALUES(?1,?2,?3) ON CONFLICT(goal_id) DO UPDATE SET state=excluded.state,revision=excluded.revision",params![id,cfg.to_string(),cfg["revision"].as_u64().unwrap_or(1)])?;
        tx.commit()?;
    }
    if enabled && creating {
        let mut global = MovesService::settings(db)?;
        if !global.enabled {
            global.enabled = true;
            MovesService::save_settings(db, global)?;
        }
    }
    Ok(
        json!({"saved":true,"id":id,"kind":kind,"enabled":enabled,"settings":cfg,"sourceCount":cfg["sourceIds"].as_array().map(|a|a.len()).unwrap_or(0)}),
    )
}
pub(super) fn contains_entity(text: &str, id: &str) -> bool {
    regex::Regex::new(&format!(
        r"(?:^|[^[:alnum:]_-]){}(?:$|[^[:alnum:]_-])",
        regex::escape(id)
    ))
    .is_ok_and(|r| r.is_match(text))
}
pub(super) fn is_excluded(db: &Database, item: &Move) -> AppResult<bool> {
    if item.execution_mode.is_some() {return Ok(false)}
    let Some(id) = &item.goal_id else {
        return Ok(false);
    };
    let Some(cfg) = settings(db, id)? else {
        return Ok(false);
    };
    let text = format!("{} {} {}", item.title, item.summary, item.action_prompt);
    Ok(cfg["exclusions"]
        .as_object()
        .is_some_and(|m| m.keys().any(|id| contains_entity(&text, id))))
}
pub(super) fn allows_proposal(conn: &rusqlite::Connection, proposal: &Proposal) -> AppResult<bool> {
    let Some(goal) = &proposal.goal_id else {
        return Ok(true);
    };
    let raw: Option<String> = conn
        .query_row(
            "SELECT state FROM bot_watch_state WHERE goal_id=?1",
            [goal],
            |r| r.get(0),
        )
        .optional()?;
    let Some(raw) = raw else { return Ok(true) };
    let cfg: Value = serde_json::from_str(&raw)?;
    let text = format!(
        "{} {} {} {}",
        proposal.title,
        proposal.summary,
        proposal.action_prompt,
        proposal.source_quote.as_deref().unwrap_or("")
    );
    if cfg["exclusions"]
        .as_object()
        .is_some_and(|m| m.keys().any(|id| contains_entity(&text, id)))
    {
        return Ok(false);
    }
    let allowed = cfg["sourceIds"].as_array().cloned().unwrap_or_default();
    // Structured watches use the typed scanner; generic discovery cannot publish for them.
    let _ = allowed;
    Ok(false)
}
pub(super) fn managed_source(db: &Database, id: &str) -> bool {
    db.connection().query_row("SELECT EXISTS(SELECT 1 FROM bot_watch_state b,json_each(b.state,'$.sourceIds') s WHERE s.value=?1)",[id],|r|r.get(0)).unwrap_or(false)
}
pub(super) fn tick(db: &Database) -> AppResult<()> {
    ensure(db)?;
    let global = MovesService::settings(db)?;
    db.connection().execute("UPDATE bot_watch_runs SET state='failed' WHERE state IN ('queued','running') AND EXISTS(SELECT 1 FROM moves m WHERE m.id=bot_watch_runs.move_id AND m.state IN ('failed','cancelled'))",[])?;
    let rows = {
        let c = db.connection();
        let mut q=c.prepare("SELECT b.goal_id,b.state,g.agent_id,g.config FROM bot_watch_state b JOIN move_goals g ON g.id=b.goal_id WHERE json_extract(g.config,'$.enabled')=1 AND ((json_extract(b.state,'$.nextRun') IS NOT NULL AND json_extract(b.state,'$.nextRun')<=?1) OR coalesce(json_extract(b.state,'$.cron'),'')='')")?;
        let rows = q
            .query_map([Utc::now().to_rfc3339()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    for (id, raw, owner, goal) in rows {
        let mut cfg: Value = serde_json::from_str(&raw)?;
        let goal: MoveGoalInput = serde_json::from_str(&goal)?;
        let manual = cfg["manualScan"].as_bool().unwrap_or(false);
        if !manual && (!global.enabled || super::store::quiet_at(&global, Utc::now())) {
            continue;
        }
        if !manual && MovesService::counts(db, &global)?.1 >= global.daily_move_limit {
            continue;
        }
        let active:bool=db.connection().query_row("SELECT EXISTS(SELECT 1 FROM bot_watch_runs WHERE goal_id=?1 AND state IN ('queued','running'))",[&id],|r|r.get(0))?;
        if active {
            continue;
        }
        if cfg["cron"].as_str().is_none_or(|s| s.is_empty()) && !manual {
            let Some(agent) = chat::agents(db)?
                .into_iter()
                .find(|a| a.id == owner && !a.paused)
            else {
                continue;
            };
            let mut versions = String::new();
            for source_id in cfg["sourceIds"].as_array().into_iter().flatten() {
                let docs = context(
                    db,
                    &agent,
                    &json!({"kind":"sources","goalId":id,"sourceId":source_id,"query":""}),
                )?;
                for doc in docs["documents"].as_array().into_iter().flatten() {
                    versions.push_str(doc["hash"].as_str().unwrap_or(""));
                }
            }
            if versions.is_empty() {
                continue;
            }
            let fingerprint = format!(
                "{:x}",
                Sha256::digest(format!("{}:{versions}", cfg["revision"]).as_bytes())
            );
            if cfg["lastFingerprint"].as_str() == Some(fingerprint.as_str()) {
                continue;
            }
            cfg["lastFingerprint"] = json!(fingerprint);
        }
        cfg["nextRun"] = if cfg["cron"].as_str().is_none_or(|s| s.is_empty()) {
            Value::Null
        } else {
            json!(next_run(
                cfg["cron"].as_str().unwrap_or(""),
                cfg["timezone"].as_str().unwrap_or("Europe/Paris")
            )?)
        };
        cfg["manualScan"] = json!(false);
        let changed = db.connection().execute(
            "UPDATE bot_watch_state SET state=?2 WHERE goal_id=?1 AND state=?3",
            params![id, cfg.to_string(), raw],
        )?;
        if changed != 1 {
            continue;
        }
        if cfg["sourceIds"].as_array().is_none_or(|a| a.is_empty()) {
            continue;
        }
        let Some(agent) = chat::agents(db)?
            .into_iter()
            .find(|a| a.id == owner && !a.paused)
        else {
            continue;
        };
        let work = chat::manage(
            db,
            &agent.conversation_id,
            &json!({"action":"launch","goalId":id,"title":format!("Vérification — {}",goal.title),"instruction":format!("Vérifie les nouvelles informations selon ce suivi. Préserve les exclusions, réserves et identifiants.\n{}",goal.instruction),"mode":"ask"}),
        )?;
        db.connection().execute(
            "INSERT INTO bot_watch_runs(move_id,goal_id,manual,created_at) VALUES(?1,?2,?3,?4)",
            params![
                work["id"].as_str().unwrap_or(""),
                id,
                manual,
                Utc::now().to_rfc3339()
            ],
        )?;
    }
    Ok(())
}
