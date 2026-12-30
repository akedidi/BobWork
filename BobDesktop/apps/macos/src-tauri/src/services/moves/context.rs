use super::{models::*, store::bounded, MovesService};
use crate::{db::Database, error::AppResult};
use rusqlite::params;
use serde_json::json;
use sha2::{Digest, Sha256};

fn in_scope(settings: &MovesSettings, project: &Option<String>) -> bool {
    settings.project_ids.is_empty()
        || project
            .as_ref()
            .is_some_and(|id| settings.project_ids.contains(id))
}

fn history_allowed(
    item: &Move,
    all: &[Move],
    source_ids: &std::collections::BTreeSet<String>,
    depth: usize,
) -> bool {
    if depth > 8 || item.sources.is_empty() {
        return false;
    }
    item.sources.iter().all(|source| {
        if source.kind == "move_result" {
            source
                .id
                .strip_prefix("move:")
                .and_then(|id| all.iter().find(|parent| parent.id == id))
                .is_some_and(|parent| history_allowed(parent, all, source_ids, depth + 1))
        } else {
            source_ids.contains(&canonical_source_id(&source.id))
        }
    })
}

fn canonical_source_id(id: &str) -> String {
    id.strip_prefix("blocked_work:").map(|task| format!("task:{task}")).unwrap_or_else(|| id.to_string())
}

pub(super) fn collect(db: &Database, settings: &MovesSettings) -> AppResult<ContextSnapshot> {
    let active_projects = crate::services::project::ProjectService::new().get_all(db)?;
    let mut goal_budget = 6_000usize;
    let all_goals = MovesService::goals(db)?;
    let paused_goals = {
        let c=db.connection(); let mut q=c.prepare("SELECT g.id FROM move_goals g JOIN moves_agents a ON a.id=g.agent_id WHERE a.paused=1")?;
        let rows=q.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<std::collections::HashSet<_>,_>>()?;rows
    };
    let has_responsibilities = !all_goals.is_empty();
    let goals: Vec<_> = all_goals
        .into_iter()
        .filter(|goal| goal.input.enabled && !paused_goals.contains(&goal.id) && in_scope(settings, &goal.input.project_id))
        .filter(|goal| {
            goal.input
                .project_id
                .as_ref()
                .is_none_or(|id| active_projects.iter().any(|project| &project.id == id))
        })
        .take(20)
        .filter_map(|mut goal| {
            if goal_budget < 100 {
                return None;
            }
            goal.input.instruction = bounded(&goal.input.instruction, goal_budget.min(1200));
            goal_budget = goal_budget.saturating_sub(
                goal.input.instruction.chars().count() + goal.input.title.chars().count(),
            );
            Some(goal)
        })
        .collect();
    let mut sources = super::chat::watched_context(db, settings)?;
    {
        let conn = db.connection();
        if settings.include_tasks {
            let mut stmt = conn.prepare("SELECT t.id,t.objective,t.state,t.summary,t.project_id,t.conversation_id FROM tasks t LEFT JOIN conversations c ON c.id=t.conversation_id WHERE (c.id IS NULL OR c.archived=0) AND (t.project_id IS NULL OR EXISTS(SELECT 1 FROM projects p WHERE p.id=t.project_id AND p.archived=0)) AND NOT EXISTS(SELECT 1 FROM moves_agents a WHERE a.conversation_id=t.conversation_id) AND NOT EXISTS(SELECT 1 FROM moves m WHERE m.conversation_id=t.conversation_id) AND (t.state NOT IN ('completed','cancelled','expired') OR julianday(t.updated_at)>julianday('now','-7 days')) ORDER BY t.updated_at DESC LIMIT 80")?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (id, title, state, summary, project_id, conversation_id) in rows
                .into_iter()
                .filter(|row| in_scope(settings, &row.4))
                .take(20)
            {
                sources.push(MoveSource {
                    id: format!("task:{id}"),
                    kind: "task".into(),
                    title: bounded(&title, 180),
                    detail: bounded(
                        &format!("State: {state}. {}", summary.unwrap_or_default()),
                        900,
                    ),
                    project_id,
                    conversation_id,
                });
            }
        }
        if settings.include_conversations {
            let mut stmt = conn.prepare("SELECT id,title,summary,project_id FROM conversations c WHERE archived=0 AND (c.project_id IS NULL OR EXISTS(SELECT 1 FROM projects p WHERE p.id=c.project_id AND p.archived=0)) AND NOT EXISTS(SELECT 1 FROM moves_agents a WHERE a.conversation_id=c.id) AND NOT EXISTS(SELECT 1 FROM moves m WHERE m.conversation_id=c.id) ORDER BY date DESC LIMIT 60")?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (id, title, summary, project_id) in rows
                .into_iter()
                .filter(|row| in_scope(settings, &row.3))
                .take(10)
            {
                let mut messages = conn.prepare("SELECT author,content FROM messages WHERE conversation_id=?1 AND author IN ('user','assistant') AND send_state='sent' ORDER BY created_at DESC LIMIT 2")?;
                let excerpts = messages
                    .query_map([&id], |row| {
                        Ok(format!(
                            "{}: {}",
                            row.get::<_, String>(0)?,
                            bounded(&row.get::<_, String>(1)?, 900)
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                sources.push(MoveSource {
                    id: format!("conversation:{id}"),
                    kind: "conversation".into(),
                    title: bounded(&title, 180),
                    detail: bounded(
                        &format!("{}\n{}", summary.unwrap_or_default(), excerpts.join("\n")),
                        2200,
                    ),
                    project_id,
                    conversation_id: Some(id),
                });
            }
        }
        if settings.include_projects {
            let mut stmt = conn.prepare("SELECT id,name,objective,description FROM projects WHERE archived=0 ORDER BY updated_at DESC LIMIT 60")?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (id, title, objective, description) in rows
                .into_iter()
                .filter(|row| in_scope(settings, &Some(row.0.clone())))
                .filter(|row| {
                    let detail = format!(
                        "{}\n{}",
                        row.2.as_deref().unwrap_or(""),
                        row.3.as_deref().unwrap_or("")
                    );
                    !super::humanize::is_product_meta_work(&row.1, &detail)
                })
                .take(10)
            {
                sources.push(MoveSource {
                    id: format!("project:{id}"),
                    kind: "project".into(),
                    title: bounded(&title, 180),
                    detail: bounded(
                        &format!(
                            "{}\n{}",
                            objective.unwrap_or_default(),
                            description.unwrap_or_default()
                        ),
                        1200,
                    ),
                    project_id: Some(id),
                    conversation_id: None,
                });
            }
        }
        // Respect the global memory switch as well as the feature-specific opt-in.
        // Read on this connection: SettingsService would acquire the same mutex.
        if settings.include_memory {
            let enabled: bool = conn.query_row("SELECT coalesce((SELECT value IN ('true','1') FROM settings WHERE key='persistent_memory_enabled'),0)",[],|row|row.get(0))?;
            if enabled {
                let mut stmt=conn.prepare("SELECT id,content,project_id FROM persistent_memories m WHERE invalidated_at IS NULL AND (m.project_id IS NULL OR EXISTS(SELECT 1 FROM projects p WHERE p.id=m.project_id AND p.archived=0)) ORDER BY updated_at DESC LIMIT 60")?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                for (id, content, project_id) in rows
                    .into_iter()
                    .filter(|row| in_scope(settings, &row.2))
                    .take(12)
                {
                    sources.push(MoveSource {
                        id: format!("memory:{id}"),
                        kind: "memory".into(),
                        title: "Saved preference".into(),
                        detail: bounded(&content, 900),
                        project_id,
                        conversation_id: None,
                    });
                }
            }
        }
    }
    let attention_tasks=super::attention::candidates(db,settings)?.into_iter().map(|a|format!("task:{}",a.task_id)).collect::<std::collections::HashSet<_>>();
    sources.retain(|s|s.kind!="task"||!attention_tasks.contains(&s.id));
    sources.extend(super::attention::sources(db,settings)?);
    sources.extend(super::history::collect(db,settings,chrono::Utc::now())?);
    sources.extend(super::integrations::collect(settings)?);
    for goal in &goals {
        sources.push(MoveSource {
            id: format!("goal:{}", goal.id),
            kind: "goal".into(),
            title: bounded(&goal.input.title, 120),
            detail: bounded(&goal.input.instruction, 1600),
            project_id: goal.input.project_id.clone(),
            conversation_id: None,
        });
    }
    if settings.job_watch_enabled || super::job_watch::find_job_watch_goal(&goals).is_some() {
        let criteria = super::job_watch::find_job_watch_goal(&goals)
            .map(|g| super::job_watch::criteria_from_instruction(&g.input.instruction))
            .unwrap_or_default();
        sources.push(MoveSource {
            id: super::job_watch::SOURCE_ID.into(),
            kind: "job_watch".into(),
            title: "Veille offres — client final".into(),
            detail: bounded(
                &format!(
                    "{}\nHard exclude: ESN / SSII / staffing / prestation. Remote 100% is a plus, not a hard filter. Propose at most 1–2 offers when useful; never invent listings.",
                    format!("{}\nRecheck slot: {}",criteria.criteria_summary(),chrono::Utc::now().timestamp()/(super::job_watch::RESEARCH_INTERVAL_HOURS*3600))
                ),
                1200,
            ),
            project_id: None,
            conversation_id: None,
        });
    }
    // Pausing one project responsibility must stop discovery from its files,
    // tasks and metadata while unrelated responsibilities remain active.
    if has_responsibilities {
        sources.retain(|source| {
            (source.kind == "note" && source.project_id.is_none())
                || matches!(
                    source.kind.as_str(),
                    "blocked_work" | "pending_approval" | "mcp" | "integration" | "job_watch"
                )
                || goals.iter().any(|goal| {
                    goal.input.project_id.is_none() || goal.input.project_id == source.project_id
                })
        });
    }
    let all_previous_moves = MovesService::list(db)?;
    let allowed_source_ids = sources.iter().map(|source| canonical_source_id(&source.id)).collect();
    // Revoking a source also revokes derived summaries/results. Do not leak it
    // back to the model indirectly through feedback or a chain of past Bot.
    let previous_moves: Vec<_> = all_previous_moves
        .iter()
        .filter(|item| {
            in_scope(settings, &item.project_id)
                && history_allowed(item, &all_previous_moves, &allowed_source_ids, 0)
        })
        .cloned()
        .collect();
    // Carry work forward using actual results, without re-reading generated
    // conversations as if they were independent user instructions.
    for item in previous_moves
        .iter()
        .filter(|item| {
            item.state == "completed"
                && in_scope(settings, &item.project_id)
                && item
                    .goal_id
                    .as_ref()
                    .is_some_and(|id| goals.iter().any(|goal| &goal.id == id))
                && item
                    .result
                    .as_ref()
                    .is_some_and(|text| !text.trim().is_empty())
        })
        .take(5)
    {
        sources.push(MoveSource {
            id: format!("move:{}", item.id),
            kind: "move_result".into(),
            title: bounded(&item.title, 160),
            detail: bounded(item.result.as_deref().unwrap_or_default(), 1200),
            project_id: item.project_id.clone(),
            conversation_id: item.conversation_id.clone(),
        });
    }
    sources.sort_by_key(|source| match source.kind.as_str() {
        // An opted-in standing watch must survive a busy history/source budget.
        "job_watch" => 0,
        "blocked_work" | "pending_approval" => 1,
        "goal" => 1,
        "move_result" => 2,
        "task" => 3,
        "project" => 4,
        "mcp" | "integration" => 4,
        "memory" | "conversation_idea" => 5,
        "conversation" => 5,
        "file" | "note" => 6,
        _ => 7,
    });
    // A bounded context window, rather than an ever-growing transcript. Preserve
    // recent failures first, then conversation/project/memory evidence and goals.
    let mut source_budget = 20_000usize;
    let mut history_budget = 6_000usize;
    let mut other_budget = if settings.include_conversations {14_000usize}else{20_000usize};
    sources.retain_mut(|source| {
        let category=if source.kind=="conversation_idea" {&mut history_budget}else{&mut other_budget};
        let overhead = source.id.chars().count() + source.title.chars().count() + 100;
        let available=source_budget.min(*category);
        if available < overhead + 40 {
            return false;
        }
        let limit=(available-overhead).min(1200);
        if source.kind=="conversation_idea" && source.detail.chars().count()>limit {return false}
        source.detail = bounded(&source.detail, limit);
        source_budget = source_budget.saturating_sub(overhead + source.detail.chars().count());
        *category=category.saturating_sub(overhead+source.detail.chars().count());
        true
    });
    let recent_moves: Vec<_> = previous_moves.into_iter().take(15).map(|item| json!({"title":bounded(&item.title,160),"summary":bounded(&item.summary,300),"kind":item.kind,"state":item.state,"updatedAt":(matches!(item.state.as_str(),"completed"|"failed"|"cancelled")&&item.sources.iter().any(|s|s.id==super::job_watch::SOURCE_ID)).then_some(&item.updated_at),"jobWatchCriteria":item.sources.iter().find(|s|s.id==super::job_watch::SOURCE_ID).and_then(|s|s.detail.lines().next()),"feedback":item.feedback,"result":item.result.as_deref().map(|value|bounded(value,700)),"error":item.error.as_deref().map(|value|bounded(value,300)),"sourceIds":item.sources.iter().map(|source|source.id.clone()).collect::<Vec<_>>() })).collect();
    sources.sort_by(|left, right| left.id.cmp(&right.id));
    // Feedback and goals are context; volatile task progress / timestamps are not.
    let fingerprint = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(
            &json!({"sources":sources,"goals":goals,"feedback":recent_moves,"settingsRevision":settings.revision})
        )?)
    );
    Ok(ContextSnapshot {
        sources,
        goals,
        recent_moves,
        fingerprint,
    })
}

/// Bound how long a discovery can silence the same context.
/// Quiet (0 proposals) must stay short so Bot feels alive; completed work can wait longer.
pub(super) fn clamp_revisit(minutes: u32, quiet: bool) -> u32 {
    if quiet {
        minutes.clamp(30, 60)
    } else {
        minutes.clamp(30, 180)
    }
}

pub(super) fn claim_evaluation(
    db: &Database,
    settings: &MovesSettings,
    snapshot: &ContextSnapshot,
    manual: bool,
    reason: &str,
) -> AppResult<Option<String>> {
    use chrono::Utc;
    if !settings.enabled
        || super::store::quiet_at(settings, Utc::now())
        || snapshot.sources.is_empty()
    {
        return Ok(None);
    }
    let (calls, cards) = MovesService::counts(db, settings)?;
    if calls >= settings.daily_evaluation_limit || cards >= settings.daily_move_limit {
        return Ok(None);
    }
    let now = Utc::now();
    let mut conn = db.connection();
    let tx = conn.transaction()?;
    let running: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM move_evaluations WHERE state='running')",
        [],
        |row| row.get(0),
    )?;
    if running {
        return Ok(None);
    }
    let previous=tx.query_row(
        "SELECT fingerprint,created_at,revisit_minutes,state FROM move_evaluations ORDER BY created_at DESC LIMIT 1",
        [],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, u32>(2)?,
                row.get::<_, String>(3)?,
            ))
        },
    );
    if let Ok((fingerprint, created, revisit, state)) = previous {
        let elapsed = chrono::DateTime::parse_from_rfc3339(&created)
            .map(|date| now.signed_duration_since(date).num_seconds())
            .unwrap_or(0);
        // Manual requests still coalesce double-clicks. Automatic checks debounce change storms.
        // Failed/superseded discoveries must not inherit the long quiet revisit: otherwise a
        // transient model outage locks the same fingerprint for hours with no retry.
        // Also clamp legacy quiet/completed rows that stored 1440 before the aliveness cap.
        let revisit_applies = matches!(state.as_str(), "quiet" | "completed");
        let revisit = clamp_revisit(revisit, state == "quiet");
        if elapsed < if manual { 15 } else { 30 }
            || (!manual
                && fingerprint == snapshot.fingerprint
                && revisit_applies
                && elapsed < (revisit as i64) * 60)
        {
            return Ok(None);
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    tx.execute("INSERT INTO move_evaluations(id,state,reason,fingerprint,revision,created_at) VALUES(?1,'running',?2,?3,?4,?5)",params![id,reason,snapshot.fingerprint,settings.revision,now.to_rfc3339()])?;
    // Bound diagnostic history without weakening today's budget accounting.
    tx.execute("DELETE FROM move_evaluations WHERE state!='running' AND julianday(created_at)<julianday('now','-30 days')",[])?;
    tx.commit()?;
    Ok(Some(id))
}
