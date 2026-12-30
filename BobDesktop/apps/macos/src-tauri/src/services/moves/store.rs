use super::models::*;
use crate::{
    db::Database,
    error::{AppError, AppResult},
};
use chrono::{DateTime, Timelike, Utc};
use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub struct MovesService;

fn idea_words(text: &str) -> std::collections::BTreeSet<String> {
    text.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|w|w.chars().count()>3).map(str::to_owned).collect()
}

fn evidence_ids(sources: &[MoveSource]) -> std::collections::BTreeSet<String> {
    // `goal` is ownership metadata (see is_soft_tip) — never treat it as concrete
    // evidence. Otherwise a dismissed github/project tip that merely carried
    // `goal:<job-watch>` permanently blocks the standing job-watch tip.
    let primary: std::collections::BTreeSet<_> = sources
        .iter()
        .filter(|source| {
            matches!(
                source.kind.as_str(),
                "task"
                    | "conversation"
                    | "move_result"
                    | "file"
                    | "blocked_work"
                    | "pending_approval"
                    | "project"
                    | "conversation_idea"
                    | "mcp"
                    | "integration"
                    | "job_watch"
            )
        })
        .map(|source| {
            format!(
                "{}:{:x}",
                source.id,
                Sha256::digest(source.detail.as_bytes())
            )
        })
        .collect();
    if primary.is_empty() {
        sources
            .iter()
            .filter(|source| source.kind != "goal")
            .map(|source| {
                format!(
                    "{}:{:x}",
                    source.id,
                    Sha256::digest(source.detail.as_bytes())
                )
            })
            .collect()
    } else {
        primary
    }
}

fn current_evidence_keys(conn: &rusqlite::Connection, sources: &[MoveSource]) -> AppResult<std::collections::BTreeSet<String>> {
    let mut keys = evidence_ids(sources);
    for source in sources {
        let task = source.id.strip_prefix("task:")
            .or_else(|| source.id.strip_prefix("blocked_work:"))
            .map(str::to_owned)
            .or_else(|| source.id.strip_prefix("pending_approval:").and_then(|id| {
                conn.query_row("SELECT task_id FROM approvals WHERE id=?1", [id], |row| row.get::<_, String>(0)).optional().ok().flatten()
            }));
        let Some(task) = task else { continue };
        let state: Option<String> = conn.query_row(
            "SELECT json_array(objective,state,summary,errors,project_id) FROM tasks WHERE id=?1", [&task], |row| row.get(0)
        ).optional()?;
        let Some(state) = state else { continue };
        let mut stmt = conn.prepare("SELECT id,action_type,human_description,command_or_change,decision FROM approvals WHERE task_id=?1 ORDER BY id")?;
        let decisions = stmt.query_map([&task], |row| Ok(serde_json::json!([
            row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?, row.get::<_, String>(4)?
        ])))?.collect::<Result<Vec<_>, _>>()?;
        // Replace only this source's presentation key. Other independent
        // evidence (files, projects, results) keeps its original version.
        keys.retain(|key| !key.starts_with(&format!("{}:", source.id)));
        keys.insert(format!("task:{task}:{:x}", Sha256::digest(format!("{state}|{}", serde_json::to_string(&decisions)?).as_bytes())));
    }
    Ok(keys)
}

pub(super) fn invalid(message: &str) -> AppError {
    AppError::ValidationFailed(message.into())
}

pub(super) fn bounded(value: &str, limit: usize) -> String {
    crate::security::secret_redaction::redact_secrets(value)
        .chars()
        .take(limit)
        .collect()
}

pub(super) fn quiet_at(settings: &MovesSettings, now: DateTime<Utc>) -> bool {
    if !settings.quiet_hours_enabled {
        return false;
    }
    let zone = settings
        .timezone
        .parse::<chrono_tz::Tz>()
        .unwrap_or(chrono_tz::UTC);
    let hour = now.with_timezone(&zone).hour();
    let (start, end) = (settings.quiet_start_hour, settings.quiet_end_hour);
    if start == end {
        return true;
    }
    if start < end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

pub(super) fn day_start(settings: &MovesSettings, now: DateTime<Utc>) -> String {
    use chrono::TimeZone;
    let zone = settings
        .timezone
        .parse::<chrono_tz::Tz>()
        .unwrap_or(chrono_tz::UTC);
    let date = now.with_timezone(&zone).date_naive();
    // Some time zones skip midnight. UTC is a conservative fallback for that day.
    zone.from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .map(|date| date.with_timezone(&Utc))
        .unwrap_or_else(|| date.and_hms_opt(0, 0, 0).unwrap().and_utc())
        .to_rfc3339()
}

impl MovesService {
    /// Withdraw background Bot activity without deleting its history or touching
    /// ordinary tasks, schedules, integrations, or provider settings. Do not use
    /// save_settings here: its opt-in hooks can enable job watch and onboarding.
    pub fn disable_background(db: &Database) -> AppResult<()> {
        let mut conn = db.connection();
        let tx = conn.transaction()?;
        let raw: Option<String> = tx.query_row(
            "SELECT config FROM moves_settings WHERE id=1", [], |row| row.get(0)
        ).optional()?;
        let mut settings: MovesSettings = match &raw {
            Some(raw) => serde_json::from_str(raw)?,
            None => MovesSettings::default(),
        };
        let before = settings.clone();
        settings.enabled = false;
        settings.reminders_enabled = false;
        settings.notifications = false;
        settings.job_watch_enabled = false;
        settings.cloud_always_on_opt_in = false;
        settings.project_ideas_enabled = false;
        settings.autonomy = "suggest".into();
        if raw.is_none() || settings != before {
            settings.revision += 1;
            tx.execute(
                "INSERT INTO moves_settings(id,config) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET config=excluded.config",
                [serde_json::to_string(&settings)?],
            )?;
        }
        tx.execute("UPDATE moves_agents SET paused=1 WHERE paused=0", [])?;
        tx.execute(
            "UPDATE move_goals SET config=json_set(config,'$.enabled',json('false')),updated_at=?1 WHERE json_extract(config,'$.enabled')=1",
            [Utc::now().to_rfc3339()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Clamp historically out-of-range persisted knobs so pause/resume and other
    /// settings writes are not blocked by values older builds allowed.
    fn clamp_settings(mut value: MovesSettings) -> MovesSettings {
        value.daily_evaluation_limit = value.daily_evaluation_limit.clamp(1, 48);
        value.daily_move_limit = value.daily_move_limit.clamp(1, 20);
        value.tip_daily_limit = value.tip_daily_limit.clamp(1, 6);
        if value.minimum_confidence.is_finite() {
            value.minimum_confidence = value.minimum_confidence.clamp(0.5, 1.0);
        }
        value.quiet_start_hour = value.quiet_start_hour.min(23);
        value.quiet_end_hour = value.quiet_end_hour.min(23);
        value.approval_reminder_minutes = value.approval_reminder_minutes.clamp(5, 1440);
        value.blocker_reminder_minutes = value.blocker_reminder_minutes.clamp(5, 1440);
        value.reminder_daily_limit = value.reminder_daily_limit.clamp(1, 12);
        value
    }

    pub fn settings(db: &Database) -> AppResult<MovesSettings> {
        let raw: Option<String> = db
            .connection()
            .query_row("SELECT config FROM moves_settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let loaded = match raw {
            Some(raw) => serde_json::from_str(&raw)?,
            None => MovesSettings::default(),
        };
        Ok(Self::clamp_settings(loaded))
    }

    pub fn save_settings(db: &Database, mut value: MovesSettings) -> AppResult<MovesSettings> {
        // Do not clamp here: explicit out-of-range patches must still fail validation.
        // Callers that load via `settings()` already receive clamped values.
        if !matches!(value.autonomy.as_str(), "suggest" | "prepare")
            || !(1..=48).contains(&value.daily_evaluation_limit)
            || !(1..=20).contains(&value.daily_move_limit)
            || !(1..=6).contains(&value.tip_daily_limit)
            || !value.minimum_confidence.is_finite()
            || !(0.5..=1.0).contains(&value.minimum_confidence)
            || value.quiet_start_hour > 23
            || value.quiet_end_hour > 23
            || value.instructions.chars().count() > 8000
            || value.project_ids.len() > 50
            || !(5..=1440).contains(&value.approval_reminder_minutes)
            || !(5..=1440).contains(&value.blocker_reminder_minutes)
            || !(1..=12).contains(&value.reminder_daily_limit)
            || value.timezone.parse::<chrono_tz::Tz>().is_err()
        {
            return Err(invalid("Invalid Bot preferences."));
        }
        value.project_ids.sort();
        value.project_ids.dedup();
        for id in &value.project_ids {
            let found: bool = db.connection().query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1 AND archived=0)",
                [id],
                |row| row.get(0),
            )?;
            if !found {
                return Err(invalid("A selected project is unavailable."));
            }
        }
        let mut conn = db.connection();
        let tx = conn.transaction()?;
        let current: Option<String> = tx
            .query_row("SELECT config FROM moves_settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let current: MovesSettings = current
            .map(|raw| serde_json::from_str(&raw))
            .transpose()?
            .unwrap_or_default();
        if current.revision != value.revision {
            return Err(invalid("Bot preferences changed. Refresh before saving."));
        }
        // Job watch implies master proactivity so discovery can run, and
        // opted-in research should auto-prepare (no confirm-to-search gate).
        if value.job_watch_enabled {
            value.enabled = true;
            value.autonomy = "prepare".into();
        }
        // Master ON → ambient intelligence defaults (history, integrations, projects).
        // Per-source toggles remain as pause/fine-tune, not mandatory setup gates.
        let just_enabled = value.enabled && !current.enabled;
        if just_enabled {
            Self::apply_ambient_autonomy_defaults(&mut value);
        }
        value.revision = current.revision + 1;
        tx.execute("INSERT INTO moves_settings(id,config) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET config=excluded.config", [serde_json::to_string(&value)?])?;
        // Settings master switch: turning proactivity on again should wake the
        // primary agent so suggestions can be delivered (matches chat configure).
        let job_watch_on = value.job_watch_enabled && !current.job_watch_enabled;
        let job_watch_off = !value.job_watch_enabled && current.job_watch_enabled;
        if just_enabled || job_watch_on {
            let _ = tx.execute("UPDATE moves_agents SET paused=0 WHERE id='primary'", []);
        }
        tx.commit()?;
        // Release the DB mutex before onboarding / goal sync (they take their own connections).
        drop(conn);
        if just_enabled {
            let _ = super::chat::deliver_onboarding(db);
            // Soft career watch from history intent (skip if user already paused/removed).
            let _ = super::chat::maybe_soft_enable_job_watch_from_history(db);
        }
        if job_watch_on || (value.job_watch_enabled && just_enabled) {
            let _ = super::chat::ensure_job_watch_enabled(db);
        }
        if job_watch_off {
            let _ = super::chat::disable_job_watch_goal(db);
        }
        Ok(value)
    }

    /// When master proactivity turns on, include history + integrations + projects
    /// by default — ChatGPT Dot–style ambient suggestions without a settings maze.
    pub(super) fn apply_ambient_autonomy_defaults(value: &mut MovesSettings) {
        value.include_conversations = true;
        value.project_ideas_enabled = true;
        value.include_integrations = true;
        value.include_projects = true;
        value.include_tasks = true;
    }

    pub fn goals(db: &Database) -> AppResult<Vec<MoveGoal>> {
        let conn = db.connection();
        let mut stmt =
            conn.prepare("SELECT id,config,created_at FROM move_goals ORDER BY created_at DESC")?;
        let values = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        values
            .into_iter()
            .map(|(id, raw, created_at)| {
                Ok(MoveGoal {
                    id,
                    input: serde_json::from_str(&raw)?,
                    created_at,
                })
            })
            .collect()
    }

    pub fn save_goal(
        db: &Database,
        id: Option<String>,
        mut input: MoveGoalInput,
    ) -> AppResult<MoveGoal> {
        input.title = input.title.trim().into();
        input.instruction = input.instruction.trim().into();
        if input.title.is_empty()
            || input.title.chars().count() > 120
            || input.instruction.is_empty()
            || input.instruction.chars().count() > 8000
        {
            return Err(invalid("A title and an ongoing objective are required."));
        }
        if let Some(project) = &input.project_id {
            if !db.connection().query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1 AND archived=0)",
                [project],
                |row| row.get::<_, bool>(0),
            )? {
                return Err(invalid("The goal's project is unavailable."));
            }
        }
        let now = Utc::now().to_rfc3339();
        let id = match id {
            Some(id) => {
                if db.connection().execute(
                    "UPDATE move_goals SET config=?2,updated_at=?3 WHERE id=?1",
                    params![id, serde_json::to_string(&input)?, now],
                )? == 0
                {
                    return Err(AppError::NotFound("Move goal".into()));
                }
                id
            }
            None => {
                let id = Uuid::new_v4().to_string();
                if Self::goals(db)?.len() >= 30 {
                    return Err(invalid("Keep at most 30 ongoing goals."));
                }
                db.connection().execute(
                    "INSERT INTO move_goals(id,config,created_at,updated_at) VALUES(?1,?2,?3,?3)",
                    params![id, serde_json::to_string(&input)?, now],
                )?;
                id
            }
        };
        Self::goals(db)?
            .into_iter()
            .find(|goal| goal.id == id)
            .ok_or_else(|| AppError::NotFound("Move goal".into()))
    }

    pub fn delete_goal(db: &Database, id: &str) -> AppResult<()> {
        db.connection()
            .execute("DELETE FROM move_goals WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn list(db: &Database) -> AppResult<Vec<Move>> {
        let conn = db.connection();
        let mut stmt = conn.prepare("SELECT payload,state,feedback,snoozed_until,conversation_id,task_id,result,error,updated_at FROM moves ORDER BY created_at DESC LIMIT 200")?;
        let values = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        values
            .into_iter()
            .map(
                |(
                    raw,
                    state,
                    feedback,
                    snoozed_until,
                    conversation_id,
                    task_id,
                    result,
                    error,
                    updated_at,
                )| {
                    let mut item: Move = serde_json::from_str(&raw)?;
                    item.state = state;
                    item.feedback = feedback;
                    item.snoozed_until = snoozed_until;
                    item.conversation_id = conversation_id;
                    item.task_id = task_id;
                    item.result = result;
                    item.error = error;
                    item.updated_at = updated_at;
                    Ok(item)
                },
            )
            .collect()
    }

    pub fn get(db: &Database, id: &str) -> AppResult<Move> {
        Self::list(db)?
            .into_iter()
            .find(|item| item.id == id)
            .ok_or_else(|| AppError::NotFound("Move".into()))
    }

    pub fn review(db: &Database, id: &str, action: &str) -> AppResult<()> {
        let item = Self::get(db, id)?;
        let now = Utc::now();
        let (state, feedback, until) = match action {
            "useful" => (
                item.state.as_str(),
                Some("useful"),
                item.snoozed_until.clone(),
            ),
            "not_relevant" | "already_done" | "too_often" => {
                if !matches!(
                    item.state.as_str(),
                    "suggested" | "snoozed" | "failed" | "completed"
                ) {
                    return Err(invalid("Manage running work from its conversation."));
                }
                ("dismissed", Some(action), None)
            }
            "snooze" if item.state == "suggested" => (
                "snoozed",
                None,
                Some((now + chrono::Duration::hours(24)).to_rfc3339()),
            ),
            "restore" if matches!(item.state.as_str(), "snoozed" | "dismissed" | "failed") => {
                ("suggested", None, None)
            }
            _ => return Err(invalid("Invalid Move review action.")),
        };
        let changed = if action == "useful" {
            // Feedback must never overwrite a concurrent task launch/status.
            db.connection().execute(
                "UPDATE moves SET feedback=?2,updated_at=?3 WHERE id=?1",
                params![id, feedback, now.to_rfc3339()],
            )?
        } else {
            db.connection().execute(
                "UPDATE moves SET state=?2,feedback=?3,snoozed_until=?4,updated_at=?5 WHERE id=?1 AND state=?6",
                params![id, state, feedback, until, now.to_rfc3339(), item.state],
            )?
        };
        if changed != 1 {
            return Err(invalid("This Move changed. Refresh before reviewing it."));
        }
        Ok(())
    }

    pub fn evaluations(db: &Database) -> AppResult<Vec<MoveEvaluation>> {
        let conn = db.connection();
        let mut stmt = conn.prepare("SELECT id,state,reason,created_at,ended_at,produced,error FROM move_evaluations ORDER BY created_at DESC LIMIT 30")?;
        let items = stmt
            .query_map([], |row| {
                Ok(MoveEvaluation {
                    id: row.get(0)?,
                    state: row.get(1)?,
                    reason: row.get(2)?,
                    created_at: row.get(3)?,
                    ended_at: row.get(4)?,
                    produced: row.get(5)?,
                    error: row.get(6)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(items)
    }

    pub(super) fn counts(db: &Database, settings: &MovesSettings) -> AppResult<(u32, u32)> {
        let start = day_start(settings, Utc::now());
        let conn = db.connection();
        Ok((
            // Failed/superseded/interrupted retries must not burn the daily budget:
            // a morning model blip previously locked Bot silent until midnight.
            conn.query_row(
                "SELECT count(*) FROM move_evaluations WHERE julianday(created_at)>=julianday(?1) AND state IN ('quiet','completed','running')",
                [&start],
                |row| row.get(0),
            )?,
            conn.query_row(
                "SELECT count(*) FROM moves WHERE julianday(created_at)>=julianday(?1)",
                [&start],
                |row| row.get(0),
            )?,
        ))
    }

    pub fn snapshot(db: &Database) -> AppResult<MovesSnapshot> {
        Self::reconcile(db, false)?;
        let settings = Self::settings(db)?;
        let (evaluations_today, moves_today) = Self::counts(db, &settings)?;
        Ok(MovesSnapshot {
            quiet_now: quiet_at(&settings, Utc::now()),
            settings,
            goals: Self::goals(db)?,
            moves: Self::list(db)?,
            evaluations: Self::evaluations(db)?,
            evaluations_today,
            moves_today,
            local_runtime: true,
            cloud_always_on_available: false,
            telemetry_today: Self::telemetry_today(db)?,
        })
    }

    fn telemetry_day_key(settings: &MovesSettings, now: DateTime<Utc>) -> String {
        let zone = settings
            .timezone
            .parse::<chrono_tz::Tz>()
            .unwrap_or(chrono_tz::UTC);
        now.with_timezone(&zone).date_naive().to_string()
    }

    pub(super) fn telemetry_today(db: &Database) -> AppResult<MovesTelemetryDay> {
        let settings = Self::settings(db)?;
        let day_key = Self::telemetry_day_key(&settings, Utc::now());
        let row = db.connection().query_row(
            "SELECT quiet_evaluations,proposals,tips,digests,silences FROM moves_telemetry WHERE day=?1",
            [&day_key],
            |r| {
                Ok(MovesTelemetryDay {
                    day: day_key.clone(),
                    quiet_evaluations: r.get(0)?,
                    proposals: r.get(1)?,
                    tips: r.get(2)?,
                    digests: r.get(3)?,
                    silences: r.get(4)?,
                })
            },
        );
        Ok(row.unwrap_or(MovesTelemetryDay {
            day: day_key,
            ..MovesTelemetryDay::default()
        }))
    }

    pub(super) fn record_telemetry(db: &Database, field: &str, amount: u32) -> AppResult<()> {
        if amount == 0
            || !matches!(
                field,
                "quiet_evaluations" | "proposals" | "tips" | "digests" | "silences"
            )
        {
            return Ok(());
        }
        let settings = Self::settings(db)?;
        let day_key = Self::telemetry_day_key(&settings, Utc::now());
        // First insert must carry the amount — ON CONFLICT alone would leave a 0 row.
        let (quiet, proposals, tips, digests, silences) = match field {
            "quiet_evaluations" => (amount, 0, 0, 0, 0),
            "proposals" => (0, amount, 0, 0, 0),
            "tips" => (0, 0, amount, 0, 0),
            "digests" => (0, 0, 0, amount, 0),
            "silences" => (0, 0, 0, 0, amount),
            _ => return Ok(()),
        };
        let sql = format!(
            "INSERT INTO moves_telemetry(day,quiet_evaluations,proposals,tips,digests,silences) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(day) DO UPDATE SET {field}={field}+excluded.{field}"
        );
        db.connection().execute(
            &sql,
            params![day_key, quiet, proposals, tips, digests, silences],
        )?;
        Ok(())
    }

    fn is_soft_tip(sources: &[MoveSource]) -> bool {
        // Goal linkage is metadata — ignore it when classifying MCP/project/job tips.
        let evidence: Vec<_> = sources
            .iter()
            .filter(|source| source.kind != "goal")
            .collect();
        !evidence.is_empty()
            && evidence.iter().all(|source| {
                matches!(
                    source.kind.as_str(),
                    "mcp" | "integration" | "project" | "job_watch"
                )
            })
    }

    fn tips_used_today(db: &Database, settings: &MovesSettings) -> AppResult<u32> {
        Ok(Self::telemetry_today(db)?.tips.min(settings.tip_daily_limit))
    }

    pub(super) fn reconcile(db: &Database, restart: bool) -> AppResult<()> {
        let conn = db.connection();
        let now = Utc::now().to_rfc3339();
        conn.execute("UPDATE moves SET state='suggested',snoozed_until=NULL,updated_at=?1 WHERE state='snoozed' AND julianday(snoozed_until)<=julianday(?1)", [&now])?;
        // Link a task even if the app stopped between send_message and saving its id.
        conn.execute("UPDATE moves SET task_id=(SELECT id FROM tasks WHERE conversation_id=moves.conversation_id ORDER BY created_at DESC LIMIT 1) WHERE state='starting' AND task_id IS NULL", [])?;
        conn.execute("UPDATE moves SET state=CASE
            WHEN EXISTS(SELECT 1 FROM approvals a WHERE a.task_id=moves.task_id AND a.decision='pending') THEN 'needs_approval'
            ELSE CASE (SELECT state FROM tasks WHERE id=moves.task_id)
                WHEN 'completed' THEN 'completed' WHEN 'failed' THEN 'failed'
                WHEN 'cancelled' THEN 'cancelled' WHEN 'expired' THEN 'failed'
                WHEN 'awaiting_approval' THEN 'needs_approval' WHEN 'awaiting_info' THEN 'needs_approval'
                WHEN 'paused' THEN 'needs_approval' ELSE 'running' END END,
            result=(SELECT summary FROM tasks WHERE id=moves.task_id),
            error=(SELECT json_extract(errors,'$[0]') FROM tasks WHERE id=moves.task_id),updated_at=?1
            WHERE task_id IS NOT NULL AND (state IN ('starting','running','needs_approval') OR
                (state='cancelled' AND (EXISTS(SELECT 1 FROM approvals a WHERE a.task_id=moves.task_id AND a.decision='pending')
                OR EXISTS(SELECT 1 FROM tasks t WHERE t.id=moves.task_id AND t.state!='cancelled'))))", [&now])?;
        if restart {
            conn.execute("UPDATE move_evaluations SET state='interrupted',ended_at=?1,error='Discovery interrupted; no action was replayed.' WHERE state='running'", [&now])?;
            conn.execute("UPDATE moves SET state='failed',error='Launch interrupted. Open the conversation before retrying.',updated_at=?1 WHERE state='starting' AND task_id IS NULL", [&now])?;
        }
        Ok(())
    }

    pub(super) fn insert_proposals(
        db: &Database,
        snapshot: &ContextSnapshot,
        settings: &MovesSettings,
        discovery: Discovery,
    ) -> AppResult<u32> {
        super::native::ensure(db)?;
        let current = Self::settings(db)?;
        if !current.enabled
            || current.revision != settings.revision
            || quiet_at(&current, Utc::now())
        {
            return Ok(0);
        }
        let (_, used) = Self::counts(db, &current)?;
        let available = current.daily_move_limit.saturating_sub(used).min(3) as usize;
        let mut tips_remaining = current
            .tip_daily_limit
            .saturating_sub(Self::tips_used_today(db, &current)?);
        let now = Utc::now().to_rfc3339();
        let cutoff = (Utc::now() - chrono::Duration::days(14)).to_rfc3339();
        let mut conn = db.connection();
        let tx = conn.transaction()?;
        // Serialize the final consent check with persistence, not merely with
        // the HTTP callback: a pause in another window must win the race.
        let saved: Option<String> = tx
            .query_row("SELECT config FROM moves_settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let latest: MovesSettings = saved
            .map(|raw| serde_json::from_str(&raw))
            .transpose()?
            .unwrap_or_default();
        if !latest.enabled || latest.revision != settings.revision || quiet_at(&latest, Utc::now())
        {
            return Ok(0);
        }
        let mut recent: Vec<Move> = {
            let mut statement = tx.prepare("SELECT payload,state FROM moves WHERE julianday(created_at)>=julianday(?1) OR state IN ('suggested','snoozed','starting','running','needs_approval')")?;
            let payloads = statement
                .query_map([&cutoff], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            payloads
                .into_iter()
                .map(|(raw, state)| {
                    let mut item: Move = serde_json::from_str(&raw)?;
                    item.state = state;
                    Ok(item)
                })
                .collect::<Result<_, serde_json::Error>>()?
        };
        let mut produced = 0u32;
        let mut tips_produced = 0u32;
        for mut proposal in discovery.moves.into_iter().take(6) {
            if !super::native::allows_proposal(&tx, &proposal)? { continue; }
            if (produced as usize) >= available {
                break;
            }
            if !proposal.confidence.is_finite()
                || proposal.confidence < current.minimum_confidence
                || proposal.confidence > 1.0
                || !matches!(
                    proposal.kind.as_str(),
                    "research" | "draft" | "follow_up" | "decision" | "idea"
                )
                || !matches!(proposal.priority.as_str(), "low" | "normal" | "high")
                || proposal.title.trim().is_empty()
                || proposal.title.chars().count() > 160
                || proposal.summary.trim().is_empty()
                || proposal.summary.chars().count() > 2500
                || proposal.why_now.trim().is_empty()
                || proposal.why_now.chars().count() > 2000
                || proposal.action_prompt.trim().is_empty()
                || proposal.action_prompt.chars().count() > 8000
                || proposal.source_ids.is_empty()
                || proposal.source_ids.len() > 8
            {
                continue;
            }
            let mut ids = proposal.source_ids.clone();
            ids.sort();
            ids.dedup();
            let mut sources: Vec<MoveSource> = ids
                .iter()
                .filter_map(|id| {
                    snapshot
                        .sources
                        .iter()
                        .find(|source| &source.id == id)
                        .cloned()
                })
                .collect();
            if sources.len() != ids.len() {
                continue;
            }
            // Hard exclusion: E2E / Telegram / geocode smoke / junk history never become tips.
            let proposal_blob = format!(
                "{}\n{}\n{}",
                proposal.title,
                proposal.summary,
                proposal.action_prompt
            );
            if super::humanize::is_ephemeral_test_work(&proposal.title, &proposal_blob)
                || super::humanize::is_connector_setup_nag(&proposal.title, &proposal_blob)
                || super::humanize::is_product_meta_work(&proposal.title, &proposal_blob)
                || sources.iter().any(|s| {
                    // Ban empty-catalog bait, Dot/Bot product scaffolding, and smoke.
                    s.id == "mcp:catalog"
                        || super::humanize::is_ephemeral_test_work(&s.title, &s.detail)
                        || super::humanize::is_product_meta_work(&s.title, &s.detail)
                        || (s.kind == "conversation_idea"
                            && super::humanize::is_low_quality_history_idea(
                                &s.title,
                                proposal.source_quote.as_deref().unwrap_or(""),
                            ))
                })
                || (proposal.kind == "idea"
                    && super::humanize::is_low_quality_history_idea(
                        &proposal.title,
                        proposal.source_quote.as_deref().unwrap_or(&proposal.summary),
                    ))
            {
                continue;
            }
            let mut source_owners=std::collections::BTreeSet::new();
            let mut source_owner_missing=false;
            for source in sources.iter().filter(|s|s.kind=="blocked_work") {
                if let Some(cid)=&source.conversation_id {
                    if let Some(owner)=tx.query_row("SELECT id FROM moves_agents WHERE conversation_id=?1 AND paused=0",[cid],|r|r.get::<_,String>(0)).optional()? {source_owners.insert(owner);}else{source_owner_missing=true;}
                }else{source_owner_missing=true;}
            }
            if source_owner_missing||source_owners.len()>1 {continue}
            let mut owner_agent_id=source_owners.into_iter().next();
            // Every automatic initiative belongs to an active responsibility.
            // Infer an omitted id only when its project scope is unambiguous;
            // never silently route a specialist's result to the primary owner.
            if proposal.goal_id.is_none() && !snapshot.goals.is_empty() {
                let matching = snapshot
                    .goals
                    .iter()
                    .filter(|goal| {
                        if let Some(owner)=&owner_agent_id {
                            let actual=tx.query_row("SELECT agent_id FROM move_goals WHERE id=?1",[&goal.id],|r|r.get::<_,String>(0)).unwrap_or_default();
                            if &actual!=owner {return false}
                        }
                        goal.input.project_id.as_ref().is_none_or(|project| {
                            sources
                                .iter()
                                .filter_map(|source| source.project_id.as_ref())
                                .all(|id| id == project)
                        })
                    })
                    .collect::<Vec<_>>();
                if matching.len() != 1 {
                    continue;
                }
                proposal.goal_id = Some(matching[0].id.clone());
            }
            let goal = proposal
                .goal_id
                .as_ref()
                .and_then(|id| snapshot.goals.iter().find(|goal| &goal.id == id));
            if proposal.goal_id.is_some() && goal.is_none() {
                continue;
            }
            if let Some(goal) = goal {
                let owner:String=tx.query_row("SELECT agent_id FROM move_goals WHERE id=?1",[&goal.id],|r|r.get(0))?;
                if owner_agent_id.as_ref().is_some_and(|known|known!=&owner) {continue}
                let paused:bool=tx.query_row("SELECT coalesce((SELECT paused FROM moves_agents WHERE id=?1),0)",[&owner],|r|r.get(0))?;
                if paused {continue}
                owner_agent_id=Some(owner);
                let actual: Option<String> = tx
                    .query_row(
                        "SELECT config FROM move_goals WHERE id=?1",
                        [&goal.id],
                        |row| row.get(0),
                    )
                    .optional()?;
                let actual: Option<MoveGoalInput> =
                    actual.map(|raw| serde_json::from_str(&raw)).transpose()?;
                if !actual.as_ref().is_some_and(|actual| {
                    actual.enabled
                        && actual.project_id == goal.input.project_id
                        && bounded(&actual.instruction, goal.input.instruction.chars().count())
                            == goal.input.instruction
                }) {
                    continue;
                }
                let goal_source = format!("goal:{}", goal.id);
                if !ids.contains(&goal_source) {
                    let Some(source) = snapshot
                        .sources
                        .iter()
                        .find(|source| source.id == goal_source)
                    else {
                        continue;
                    };
                    sources.push(source.clone());
                    ids.push(goal_source);
                    ids.sort();
                }
            }
            let project_id = goal
                .and_then(|goal| goal.input.project_id.clone())
                .or_else(|| {
                    let values: std::collections::BTreeSet<_> = sources
                        .iter()
                        .filter_map(|source| source.project_id.clone())
                        .collect();
                    if values.len() == 1 {
                        values.into_iter().next()
                    } else {
                        None
                    }
                });
            if let Some(project) = goal.and_then(|goal| goal.input.project_id.as_ref()) {
                if sources
                    .iter()
                    .any(|source| source.project_id.as_ref().is_some_and(|id| id != project))
                {
                    continue;
                }
            }
            if proposal.kind=="idea" {
                let quote=proposal.source_quote.as_deref().unwrap_or("").trim();
                if !current.project_ideas_enabled || !current.include_conversations || goal.is_none()
                    || !sources.iter().any(|s|super::history::supports_quote(s,quote)) {continue}
                let origins=sources.iter().filter(|s|s.kind=="conversation_idea").filter_map(|s|s.conversation_id.as_ref()).collect::<std::collections::BTreeSet<_>>();
                if origins.len()!=1 {continue}
                let same_scope=|m:&Move|m.kind=="idea" && if project_id.is_some() {m.project_id==project_id}else{m.sources.iter().any(|s|s.kind=="conversation_idea"&&s.conversation_id.as_ref().is_some_and(|id|origins.contains(id)))};
                // New angles are allowed on a project's existing evidence, but
                // not a stream of reworded ideas or several ideas every scan.
                if recent.iter().filter(|m|same_scope(m)).any(|m| {
                    chrono::DateTime::parse_from_rfc3339(&m.created_at).is_ok_and(|d|Utc::now().signed_duration_since(d).num_hours()<24)
                        || idea_words(&m.action_prompt)==idea_words(&proposal.action_prompt)
                }) {continue}
            }
            // Goal assignment and extra metadata must not resurrect work the
            // owner already declined. Suppress the same kind of action on any
            // overlapping concrete evidence, including proposals in this batch.
            let evidence = current_evidence_keys(&tx, &sources)?;
            if proposal.kind!="idea" && recent.iter().filter(|item|item.kind!="idea").any(|item| {
                let previous = if item.evidence_keys.is_empty() { evidence_ids(&item.sources) } else { item.evidence_keys.iter().cloned().collect() };
                !evidence.is_disjoint(&previous)
                    && (item.kind == proposal.kind
                        || evidence.is_subset(&previous)
                        || matches!(
                            item.state.as_str(),
                            "suggested" | "snoozed" | "starting" | "running" | "needs_approval"
                        ))
            }) {
                continue;
            }
            let key = if proposal.kind=="idea" { format!("idea:{:x}",Sha256::digest(format!("{:?}|{:?}",project_id,idea_words(&proposal.action_prompt)).as_bytes())) } else { format!(
                "{:x}",
                Sha256::digest(
                    format!(
                        "{}|{}",
                        proposal.kind,
                        evidence.iter().cloned().collect::<Vec<_>>().join("|")
                    )
                    .as_bytes()
                )
            ) };
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM moves WHERE dedupe_key=?1 AND (julianday(created_at)>=julianday(?2) OR state IN ('suggested','snoozed','starting','running','needs_approval')))",params![key,cutoff],|row|row.get(0))?;
            if exists {
                continue;
            }
            let soft_tip = Self::is_soft_tip(&sources);
            if soft_tip {
                if tips_remaining == 0 {
                    continue;
                }
                tips_remaining = tips_remaining.saturating_sub(1);
            }
            let item = Move {
                id: Uuid::new_v4().to_string(),
                title: bounded(&proposal.title, 160),
                summary: bounded(&proposal.summary, 2500),
                why_now: bounded(&proposal.why_now, 2000),
                kind: proposal.kind.clone(),
                priority: proposal.priority,
                confidence: proposal.confidence,
                action_prompt: bounded(&proposal.action_prompt, 8000),
                execution_mode: None,
                owner_agent_id,
                source_quote: if proposal.kind=="idea" {proposal.source_quote.map(|q|bounded(q.trim(),260))}else{None},
                goal_id: proposal.goal_id,
                project_id,
                sources,
                evidence_keys: evidence.into_iter().collect(),
                scope_label: super::chat::infer_named_scope(&proposal.action_prompt)
                    .or_else(|| goal.and_then(|goal| super::chat::infer_named_scope(&goal.input.instruction))),
                state: "suggested".into(),
                feedback: None,
                snoozed_until: None,
                conversation_id: None,
                task_id: None,
                result: None,
                error: None,
                created_at: now.clone(),
                updated_at: now.clone(),
            };
            tx.execute("INSERT INTO moves(id,dedupe_key,payload,state,created_at,updated_at) VALUES(?1,?2,?3,'suggested',?4,?4)",params![item.id,key,serde_json::to_string(&item)?,now])?;
            recent.push(item);
            produced += 1;
            if soft_tip {
                tips_produced += 1;
            }
        }
        tx.commit()?;
        // Release mutex before nested telemetry writes.
        drop(conn);
        if tips_produced > 0 {
            let _ = Self::record_telemetry(db, "tips", tips_produced);
        }
        if produced > 0 {
            let _ = Self::record_telemetry(db, "proposals", produced);
        }
        Ok(produced)
    }
}
