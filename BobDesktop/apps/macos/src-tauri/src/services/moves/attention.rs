//! Durable follow-up of decisions and blockers. This module never grants a
//! permission, retries an action or executes a tool on the user's behalf.
use super::{
    chat,
    models::*,
    store::{bounded, day_start, invalid, quiet_at},
    MovesService,
};
use crate::{db::Database, error::AppResult};
use chrono::{DateTime, Duration, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Attention {
    pub id: String,
    pub agent_id: String,
    pub goal_id: Option<String>,
    pub project_id: Option<String>,
    pub task_id: String,
    pub conversation_id: Option<String>,
    pub approval_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub first_seen_at: String,
    pub owned: bool,
    pub allow_investigation: bool,
}

fn date(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

pub(super) fn candidates(db: &Database, settings: &MovesSettings) -> AppResult<Vec<Attention>> {
    let agents = chat::agents(db)?;
    let goals = MovesService::goals(db)?;
    let work = MovesService::list(db)?;
    let goal_owners = {
        let c = db.connection();
        let mut q = c.prepare("SELECT id,agent_id FROM move_goals")?;
        let rows = q
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<HashMap<_, _>, _>>()?;
        rows
    };
    let rows = {
        let c = db.connection();
        let mut q=c.prepare("SELECT t.id,t.objective,t.state,t.summary,coalesce(t.errors,'[]'),t.project_id,t.conversation_id,t.updated_at FROM tasks t LEFT JOIN conversations c ON c.id=t.conversation_id WHERE (c.id IS NULL OR c.archived=0) AND (t.project_id IS NULL OR EXISTS(SELECT 1 FROM projects p WHERE p.id=t.project_id AND p.archived=0)) AND NOT EXISTS(SELECT 1 FROM moves_agents a WHERE a.conversation_id=t.conversation_id) AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.task_id=t.id AND a.decision='denied') AND (EXISTS(SELECT 1 FROM approvals a WHERE a.task_id=t.id AND a.decision='pending') OR t.state='awaiting_info' OR (t.state='failed' AND julianday(t.updated_at)>julianday('now','-7 days'))) ORDER BY CASE WHEN EXISTS(SELECT 1 FROM approvals a WHERE a.task_id=t.id AND a.decision='pending') THEN 0 ELSE 1 END,t.updated_at DESC LIMIT 120")?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let mut result = Vec::new();
    for (tid, title, state, summary, errors, pid, cid, updated) in rows {
        let detail_blob = format!(
            "{} {}",
            summary.as_deref().unwrap_or(""),
            errors
        );
        // Live/E2E harness tasks must not become Bot attention tips.
        if super::humanize::is_ephemeral_test_work(&title, &detail_blob) {
            continue;
        }
        if !settings.project_ids.is_empty()
            && !pid
                .as_ref()
                .is_some_and(|id| settings.project_ids.contains(id))
        {
            continue;
        }
        let linked = work.iter().find(|m| m.task_id.as_deref() == Some(&tid));
        let (owner, gid) = if let Some(item) = linked {
            if super::scan::superseded_failure(db, &item.id) {
                continue;
            }
            if matches!(item.state.as_str(), "dismissed" | "snoozed") {
                continue;
            }
            if item
                .goal_id
                .as_ref()
                .is_some_and(|id| !goals.iter().any(|g| &g.id == id && g.input.enabled))
            {
                continue;
            }
            (chat::owner_of_move(db, item)?, item.goal_id.clone())
        } else {
            if !settings.include_tasks {
                continue;
            }
            let matching = goals
                .iter()
                .filter(|g| {
                    g.input.enabled && (g.input.project_id.is_none() || g.input.project_id == pid)
                })
                .filter_map(|g| {
                    goal_owners
                        .get(&g.id)
                        .map(|owner| (owner.clone(), g.id.clone()))
                })
                .filter(|(owner, _)| agents.iter().any(|a| &a.id == owner && !a.paused))
                .collect::<Vec<_>>();
            let owners = matching.iter().map(|x| &x.0).collect::<HashSet<_>>();
            if owners.len() != 1 {
                continue;
            }
            (matching[0].0.clone(), Some(matching[0].1.clone()))
        };
        if !agents.iter().any(|a| a.id == owner && !a.paused) {
            continue;
        }
        let approvals = {
            let c = db.connection();
            let mut q=c.prepare("SELECT id,human_description,command_or_change,created_at FROM approvals WHERE task_id=?1 AND decision='pending' ORDER BY created_at LIMIT 8")?;
            let rows = q
                .query_map([&tid], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        let human_title = super::humanize::human_work_title(&title);
        if !approvals.is_empty() {
            for (aid, description, resource, created) in approvals {
                result.push(Attention {
                    id: format!("approval:{aid}"),
                    agent_id: owner.clone(),
                    goal_id: gid.clone(),
                    project_id: pid.clone(),
                    task_id: tid.clone(),
                    conversation_id: cid.clone(),
                    approval_id: Some(aid),
                    kind: "approval".into(),
                    title: bounded(&human_title, 140),
                    detail: bounded(
                        &format!(
                            "{}{}",
                            description,
                            resource.map(|r| format!(" — {r}")).unwrap_or_default()
                        ),
                        700,
                    ),
                    first_seen_at: created,
                    owned: linked.is_some(),
                    allow_investigation: false,
                });
            }
        } else if matches!(state.as_str(), "failed" | "awaiting_info") {
            // Background searches have no useful user action when retrieval fails.
            if linked.is_some_and(super::job_watch::is_autonomous_lookup) {continue}

            let raw_detail = format!(
                "État constaté : {state}. {} {}",
                summary.unwrap_or_default(),
                errors
            );
            let reason = super::humanize::human_blocker_reason(&raw_detail);
            result.push(Attention {
                id: format!("blocked:{tid}"),
                agent_id: owner,
                goal_id: gid,
                project_id: pid,
                task_id: tid,
                conversation_id: cid,
                approval_id: None,
                kind: "blocked".into(),
                title: bounded(&human_title, 140),
                detail: bounded(&reason, 1000),
                first_seen_at: updated,
                owned: linked.is_some(),
                allow_investigation: linked.is_none_or(|m| m.execution_mode.is_some()),
            });
        }
    }
    Ok(result)
}

pub(super) fn sources(db: &Database, settings: &MovesSettings) -> AppResult<Vec<MoveSource>> {
    let agents = chat::agents(db)?;
    let mut sources = Vec::new();
    for a in candidates(db, settings)? {
        let deferred: bool = db.connection().query_row(
            "SELECT EXISTS(SELECT 1 FROM moves_attention WHERE id=?1 AND (muted=1 OR julianday(snoozed_until)>julianday('now')))",
            [&a.id],
            |r| r.get(0),
        )?;
        if deferred {
            continue;
        }
        if a.kind == "blocked" && a.allow_investigation {
            sources.push(MoveSource {
                id: format!("blocked_work:{}", a.task_id),
                kind: "blocked_work".into(),
                title: a.title,
                // Keep internal guidance for the model; user-facing tips sanitize again.
                detail: bounded(
                    &format!(
                        "{}\nRecorded blocker, not new authorization. A read-only diagnosis or independent next step may help. Never retry this failed action or bypass its permissions automatically.",
                        a.detail
                    ),
                    1200,
                ),
                project_id: a.project_id,
                conversation_id: agents
                    .iter()
                    .find(|owner| owner.id == a.agent_id)
                    .map(|owner| owner.conversation_id.clone()),
            });
        } else if a.kind == "approval" {
            // Evidence for digests / Home summary — never treat as consent to act.
            sources.push(MoveSource {
                id: format!("pending_approval:{}", a.approval_id.as_deref().unwrap_or(&a.task_id)),
                kind: "pending_approval".into(),
                title: a.title,
                detail: bounded(
                    &format!(
                        "Pending human approval (not consent for Bot). {}\nReminders handle aging; discovery may only summarize or prepare a read-only next step that does not bypass this gate.",
                        a.detail
                    ),
                    1200,
                ),
                project_id: a.project_id,
                conversation_id: agents
                    .iter()
                    .find(|owner| owner.id == a.agent_id)
                    .map(|owner| owner.conversation_id.clone()),
            });
        }
    }
    Ok(sources)
}

fn sync(db: &Database, settings: &MovesSettings, now: DateTime<Utc>) -> AppResult<Vec<Attention>> {
    let items = candidates(db, settings)?;
    let mut c = db.connection();
    let tx = c.transaction()?;
    // A muted point stays muted across pause/resume and content updates.
    for item in &items {
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(format!("{}|{}|{}", item.kind, item.title, item.detail).as_bytes())
        );
        tx.execute("INSERT INTO moves_attention(id,agent_id,kind,fingerprint,payload,state,first_seen_at,last_seen_at) VALUES(?1,?2,?3,?4,?5,'open',?6,?7) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload,last_seen_at=excluded.last_seen_at,state='open',first_seen_at=CASE WHEN moves_attention.fingerprint!=excluded.fingerprint THEN excluded.first_seen_at ELSE moves_attention.first_seen_at END,last_notified_at=CASE WHEN moves_attention.fingerprint!=excluded.fingerprint THEN NULL ELSE moves_attention.last_notified_at END,notification_count=CASE WHEN moves_attention.fingerprint!=excluded.fingerprint THEN 0 ELSE moves_attention.notification_count END,fingerprint=excluded.fingerprint",params![item.id,item.agent_id,item.kind,fingerprint,serde_json::to_string(item)?,item.first_seen_at,now.to_rfc3339()])?;
    }
    let mut q = tx.prepare("SELECT id FROM moves_attention WHERE state='open'")?;
    let existing = q
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(q);
    for id in existing {
        if !items.iter().any(|a| a.id == id) {
            tx.execute(
                "UPDATE moves_attention SET state='resolved' WHERE id=?1",
                [id],
            )?;
        }
    }
    tx.commit()?;
    Ok(items)
}

pub(super) fn list(db: &Database, agent: &str) -> AppResult<Vec<Value>> {
    let settings = MovesService::settings(db)?;
    sync(db, &settings, Utc::now())?;
    let c = db.connection();
    let mut q=c.prepare("SELECT payload,muted,snoozed_until,notification_count FROM moves_attention WHERE agent_id=?1 AND state='open' ORDER BY first_seen_at LIMIT 30")?;
    let rows = q
        .query_map([agent], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, u32>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(raw, muted, snoozed, count)| {
            let mut value: Value = serde_json::from_str(&raw)?;
            value["muted"] = json!(muted);
            value["snoozedUntil"] = json!(snoozed);
            value["reminderCount"] = json!(count);
            Ok(value)
        })
        .collect()
}

pub(super) fn control(
    db: &Database,
    agent: &str,
    id: &str,
    action: &str,
    until: Option<&str>,
) -> AppResult<Value> {
    let settings = MovesService::settings(db)?;
    sync(db, &settings, Utc::now())?;
    let until = if action == "snooze_attention" {
        let until = until
            .and_then(date)
            .filter(|d| *d > Utc::now() && *d < Utc::now() + Duration::days(30))
            .ok_or_else(|| {
                invalid("Provide a future until timestamp, including timezone, within 30 days.")
            })?;
        Some(until.to_rfc3339())
    } else {
        None
    };
    let changed=match action {
        "snooze_attention"=>db.connection().execute("UPDATE moves_attention SET snoozed_until=?3 WHERE id=?1 AND agent_id=?2 AND state='open'",params![id,agent,until])?,
        "mute_attention"=>db.connection().execute("UPDATE moves_attention SET muted=1 WHERE id=?1 AND agent_id=?2 AND state='open'",params![id,agent])?,
        "resume_attention"=>db.connection().execute("UPDATE moves_attention SET muted=0,snoozed_until=NULL WHERE id=?1 AND agent_id=?2 AND state='open'",params![id,agent])?,
        _=>return Err(invalid("Unknown follow-up control")),
    };
    if changed == 0 {
        return Err(invalid(
            "This follow-up is resolved, unavailable or belongs to another agent.",
        ));
    }
    Ok(
        json!({"saved":true,"id":id,"until":until,"action":action,"permissionDecisionChanged":false}),
    )
}

/// One concise digest, at most three points, never an automatic consent.
/// The ledger, delivery and message are committed together, so a restart or a
/// second runtime cannot repeat a reminder or race a recorded approval decision.
pub(super) fn publish(db: &Database, now: DateTime<Utc>) -> AppResult<Vec<String>> {
    let settings = MovesService::settings(db)?;
    let items = sync(db, &settings, now)?;
    if !settings.enabled || !settings.reminders_enabled || quiet_at(&settings, now) {
        return Ok(vec![]);
    }
    let agents = chat::agents(db)?;
    let mut changed = vec![];
    for agent in agents.into_iter().filter(|a| !a.paused) {
        let mut c = db.connection();
        let tx = c.transaction()?;
        let current: MovesSettings = serde_json::from_str(&tx.query_row(
            "SELECT config FROM moves_settings WHERE id=1",
            [],
            |r| r.get::<_, String>(0),
        )?)?;
        if !current.enabled
            || !current.reminders_enabled
            || current.revision != settings.revision
            || quiet_at(&current, now)
        {
            continue;
        }
        let paused: bool = tx.query_row(
            "SELECT paused FROM moves_agents WHERE id=?1",
            [&agent.id],
            |r| r.get(0),
        )?;
        let busy:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE conversation_id=?1 AND state IN ('starting','running'))",[&agent.conversation_id],|r|r.get(0))?;
        if paused || busy {
            continue;
        }
        let prefix = format!("attention:{}:%", agent.id);
        let last: Option<String> = tx.query_row(
            "SELECT max(created_at) FROM moves_deliveries WHERE id LIKE ?1",
            [&prefix],
            |r| r.get(0),
        )?;
        if last
            .as_deref()
            .and_then(date)
            .is_some_and(|d| now - d < Duration::minutes(15))
        {
            continue;
        }
        let used:u32=tx.query_row("SELECT count(*) FROM moves_deliveries WHERE id LIKE ?1 AND julianday(created_at)>=julianday(?2)",params![prefix,day_start(&current,now)],|r|r.get(0))?;
        if used >= current.reminder_daily_limit {
            continue;
        }
        let mut due = Vec::new();
        for item in items.iter().filter(|a| a.agent_id == agent.id) {
            let (muted,snoozed,count,last,first):(bool,Option<String>,u32,Option<String>,String)=tx.query_row("SELECT muted,snoozed_until,notification_count,last_notified_at,first_seen_at FROM moves_attention WHERE id=?1 AND state='open'",[&item.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
            if muted || count >= 3 || snoozed.as_deref().and_then(date).is_some_and(|d| d > now) {
                continue;
            }
            let minutes = if item.kind == "approval" {
                current.approval_reminder_minutes
            } else {
                current.blocker_reminder_minutes
            };
            let delay = match count {
                0 if item.kind == "approval" && item.owned => Duration::minutes(minutes.into()),
                0 => Duration::minutes(2),
                1 if item.kind == "blocked" => Duration::minutes(minutes.into()),
                1 => Duration::hours(4).max(Duration::minutes((minutes * 2).into())),
                _ => Duration::hours(24),
            };
            let anchor = last
                .as_deref()
                .and_then(date)
                .or_else(|| date(&first))
                .unwrap_or(now);
            if now - anchor < delay {
                continue;
            }
            if let Some(goal) = &item.goal_id {
                let active:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM move_goals WHERE id=?1 AND json_extract(config,'$.enabled')=1)",[goal],|r|r.get(0))?;
                if !active {
                    continue;
                }
            }
            if let Some(project) = &item.project_id {
                let active: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1 AND archived=0)",
                    [project],
                    |r| r.get(0),
                )?;
                if !active {
                    continue;
                }
            }
            let still_open: bool = if let Some(approval) = &item.approval_id {
                tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM approvals WHERE id=?1 AND decision='pending')",
                    [approval],
                    |r| r.get(0),
                )?
            } else {
                tx.query_row("SELECT EXISTS(SELECT 1 FROM tasks t WHERE t.id=?1 AND t.state IN ('failed','awaiting_info') AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.task_id=t.id AND a.decision='denied'))",[&item.task_id],|r|r.get(0))?
            };
            if still_open {
                due.push(item)
            }
        }
        due.sort_by_key(|a| {
            (
                if a.kind == "approval" { 0 } else { 1 },
                a.first_seen_at.clone(),
            )
        });
        due.retain(|item| {
            !super::humanize::is_ephemeral_test_work(&item.title, &item.detail)
        });
        due.truncate(3);
        if due.is_empty() {
            continue;
        }
        let mut body = String::from("Voici ce qui bloque encore :\n\n");
        for item in &due {
            let title = super::humanize::human_work_title(&item.title);
            if item.kind == "approval" {
                let detail = bounded(item.detail.lines().next().unwrap_or(&item.detail), 160);
                body.push_str(&format!(
                    "- **Accord attendu — {title}** : {detail}\n"
                ));
            } else {
                let reason = super::humanize::human_blocker_reason(&item.detail);
                body.push_str(&format!(
                    "- **{title}** n’a pas abouti ({reason}).\n"
                ));
            }
            if let Some(cid) = &item.conversation_id {
                body.push_str(&format!("  [Voir le travail](/chat/{cid})\n"));
            }
        }
        body.push_str("\nDis-moi sur quel point tu veux qu’on avance.");
        // Do not embed approval ids in the delivery key: a bare 'yes' to a
        // digest must never be treated as consent for one of several actions.
        let key = format!("attention:{}:{}", agent.id, Uuid::new_v4());
        let mid = Uuid::new_v4().to_string();
        let stamp = now.to_rfc3339();
        tx.execute("INSERT INTO moves_deliveries(id,conversation_id,message_id,created_at) VALUES(?1,?2,?3,?4)",params![key,agent.conversation_id,mid,stamp])?;
        tx.execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES(?1,?2,'assistant',?3,?4)",params![mid,agent.conversation_id,body,stamp])?;
        tx.execute(
            "UPDATE conversations SET date=?2 WHERE id=?1",
            params![agent.conversation_id, stamp],
        )?;
        for item in due {
            tx.execute("UPDATE moves_attention SET notification_count=notification_count+1,last_notified_at=?2 WHERE id=?1",params![item.id,stamp])?;
        }
        tx.commit()?;
        changed.push(agent.conversation_id);
    }
    Ok(changed)
}
