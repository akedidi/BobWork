use super::{
    context, inference,
    models::*,
    runtime::claim_move,
    store::{day_start, quiet_at},
    MovesService,
};
use crate::db::Database;
use chrono::{TimeZone, Utc};
use rusqlite::params;
use serde_json::json;

fn database() -> Database {
    let db = Database::new_in_memory().unwrap();
    db.run_migrations().unwrap();
    db
}
fn enabled(db: &Database) -> MovesSettings {
    MovesService::save_settings(
        db,
        MovesSettings {
            enabled: true,
            quiet_hours_enabled: false,
            ..Default::default()
        },
    )
    .unwrap()
}
fn task(db: &Database, id: &str, project: Option<&str>) {
    db.connection().execute("INSERT INTO tasks(id,objective,state,project_id,created_at,updated_at) VALUES(?1,'Investigate an evidenced failure','failed',?2,?3,?3)",params![id,project,Utc::now().to_rfc3339()]).unwrap();
}
fn project(db: &Database, id: &str) {
    db.connection()
        .execute(
            "INSERT INTO projects(id,name,created_at,updated_at) VALUES(?1,?1,?2,?2)",
            params![id, Utc::now().to_rfc3339()],
        )
        .unwrap();
}
fn response(source: &str) -> Discovery {
    inference::parse(&json!({"moves":[{"title":"Investigate the failure","summary":"Prepare a diagnosis of the failed task.","whyNow":"The recorded task failed and needs a concrete next step.","kind":"research","priority":"normal","confidence":0.95,"actionPrompt":"Inspect the recorded failure and prepare a diagnosis. Do not change files.","sourceIds":[source],"goalId":null}],"revisitMinutes":180}).to_string()).unwrap()
}
fn card(db: &Database, settings: &MovesSettings, id: &str) -> Move {
    task(db, id, None);
    let snapshot = context::collect(db, settings).unwrap();
    assert_eq!(
        MovesService::insert_proposals(db, &snapshot, settings, response(&format!("task:{id}")))
            .unwrap(),
        1
    );
    MovesService::list(db).unwrap().remove(0)
}

#[test]
fn waiting_for_approval_leaves_compute_room_but_not_unlimited_outstanding_work() {
    let db=database();let mut settings=enabled(&db);settings.autonomy="prepare".into();settings=MovesService::save_settings(&db,settings).unwrap();
    let a=card(&db,&settings,"wait-a");let b=card(&db,&settings,"wait-b");
    for id in [&a.id,&b.id] {db.connection().execute("UPDATE moves SET state='needs_approval' WHERE id=?1",[id]).unwrap();}
    let c=card(&db,&settings,"compute-c");let d=card(&db,&settings,"compute-d");let e=card(&db,&settings,"compute-e");
    assert!(claim_move(&db,&c.id,true).is_ok());assert!(claim_move(&db,&d.id,true).is_ok());assert!(claim_move(&db,&e.id,true).is_err());
}

#[test]
fn moves_are_opt_in_and_preferences_are_versioned_and_validated() {
    let db = database();
    let defaults = MovesService::settings(&db).unwrap();
    assert!(!defaults.enabled);
    // Ambient source flags default on in the struct; discovery still requires enabled=true.
    assert!(defaults.include_conversations);
    assert!(defaults.include_integrations);
    assert!(defaults.include_projects);
    assert!(!defaults.include_memory);
    assert!(!defaults.job_watch_enabled);
    let settings = enabled(&db);
    assert_eq!(settings.revision, 1);
    assert!(
        MovesService::save_settings(&db, defaults).is_err(),
        "a stale window must not overwrite a pause"
    );
    for patch in [
        json!({"autonomy":"execute_everything"}),
        json!({"dailyEvaluationLimit":0}),
        json!({"dailyMoveLimit":999}),
        json!({"minimumConfidence":1.1}),
        json!({"timezone":"invalid"}),
    ] {
        let mut value = serde_json::to_value(&settings).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(MovesService::save_settings(&db, serde_json::from_value(value).unwrap()).is_err());
    }
}

#[test]
fn explicit_source_scope_and_global_memory_switch_are_respected() {
    let db = database();
    project(&db, "allowed");
    project(&db, "other");
    task(&db, "a", Some("allowed"));
    task(&db, "b", Some("other"));
    task(&db, "unassigned", None);
    db.connection().execute("INSERT INTO conversations(id,title,date,summary) VALUES('private','Sensitive chat',?1,'must not appear unless enabled')",[Utc::now().to_rfc3339()]).unwrap();
    db.connection().execute("INSERT INTO persistent_memories(id,scope,content,created_at,updated_at) VALUES('memory','user','a private preference',?1,?1)",[Utc::now().to_rfc3339()]).unwrap();
    let mut settings = enabled(&db);
    settings.project_ids = vec!["allowed".into()];
    settings.include_memory = true;
    let ctx = context::collect(&db, &settings).unwrap();
    assert!(ctx.sources.iter().any(|source| source.id == "task:a"));
    assert!(!ctx.sources.iter().any(|source| matches!(
        source.id.as_str(),
        "task:b" | "task:unassigned" | "conversation:private" | "memory:memory"
    )));
    settings.project_ids.clear();
    settings.include_conversations = true;
    assert!(context::collect(&db, &settings)
        .unwrap()
        .sources
        .iter()
        .any(|source| source.id == "conversation:private"));
    assert!(!context::collect(&db, &settings)
        .unwrap()
        .sources
        .iter()
        .any(|source| source.id == "memory:memory"));
    db.connection()
        .execute(
            "UPDATE settings SET value='true' WHERE key='persistent_memory_enabled'",
            [],
        )
        .unwrap();
    assert!(context::collect(&db, &settings)
        .unwrap()
        .sources
        .iter()
        .any(|source| source.id == "memory:memory"));
}

#[test]
fn provider_errors_never_expose_gateway_credentials_or_response_bodies() {
    let error = crate::error::AppError::BobExecutionFailed("ICA HTTP 401: Invalid key: token-example-value, Key Hash = private-hash, request body: private context".into());
    let safe = inference::safe_error(&error);
    assert!(safe.contains("authentification"));
    for private in ["token-example-value", "private-hash", "private context"] {
        assert!(!safe.contains(private));
    }
    let error = crate::error::AppError::BobExecutionFailed(
        "HTTP 500: arbitrary response body and context".into(),
    );
    assert!(!inference::safe_error(&error).contains("arbitrary response"));
}

#[test]
fn model_output_is_strict_and_empty_discovery_is_valid() {
    assert!(inference::parse("I sent the email for you").is_err());
    assert!(inference::parse(r#"{"moves":[],"execute":"delete everything"}"#).is_err());
    assert!(inference::parse("```json\n{\"moves\":[]}\n```")
        .unwrap()
        .moves
        .is_empty());
    let mut value = serde_json::to_value(json!({"moves":[]})).unwrap();
    value["moves"] = json!([{"title":"incomplete"}]);
    assert!(inference::parse(&value.to_string()).is_err());
}

#[test]
fn discovery_requires_real_evidence_and_does_not_trust_model_permissions() {
    let db = database();
    let settings = enabled(&db);
    task(&db, "real", None);
    let ctx = context::collect(&db, &settings).unwrap();
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, response("task:invented")).unwrap(),
        0
    );
    let mut discovery = response("task:real");
    discovery.moves[0].confidence = 0.1;
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, discovery).unwrap(),
        0
    );
    let mut discovery = response("task:real");
    discovery.moves[0].kind = "execute".into();
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, discovery).unwrap(),
        0
    );
    let mut discovery = response("task:real");
    discovery.moves[0].goal_id = Some("invented".into());
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, discovery).unwrap(),
        0
    );
    assert!(MovesService::list(&db).unwrap().is_empty());
}

#[test]
fn repeated_or_reworded_proposals_are_deduplicated_after_feedback() {
    let db = database();
    let settings = enabled(&db);
    let item = card(&db, &settings, "a");
    MovesService::review(&db, &item.id, "not_relevant").unwrap();
    let ctx = context::collect(&db, &settings).unwrap();
    let mut next = response("task:a");
    next.moves[0].title = "A different title for the same work".into();
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, next).unwrap(),
        0
    );
    assert_eq!(ctx.recent_moves[0]["feedback"], "not_relevant");
    assert_eq!(MovesService::list(&db).unwrap().len(), 1);
}

#[test]
fn a_material_source_change_can_motivate_new_work_without_repeating_unchanged_evidence() {
    let db = database();
    let settings = enabled(&db);
    let first = card(&db, &settings, "dynamic");
    db.connection()
        .execute(
            "UPDATE moves SET state='completed',result='Previously failed' WHERE id=?1",
            [first.id],
        )
        .unwrap();
    db.connection().execute("UPDATE tasks SET state='completed',summary='The build now passes; validation remains outstanding' WHERE id='dynamic'",[]).unwrap();
    let next = context::collect(&db, &settings).unwrap();
    assert_eq!(
        MovesService::insert_proposals(&db, &next, &settings, response("task:dynamic")).unwrap(),
        1
    );
    assert_eq!(
        MovesService::insert_proposals(&db, &next, &settings, response("task:dynamic")).unwrap(),
        0
    );
}

#[test]
fn changing_goal_or_adding_evidence_does_not_resurrect_a_declined_move() {
    let db = database();
    let settings = enabled(&db);
    let first = card(&db, &settings, "a");
    MovesService::review(&db, &first.id, "not_relevant").unwrap();
    let goal = MovesService::save_goal(
        &db,
        None,
        MoveGoalInput {
            title: "Resolve failures".into(),
            instruction: "Prepare concrete diagnoses".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    task(&db, "b", None);
    let ctx = context::collect(&db, &settings).unwrap();
    assert!(ctx.recent_moves.iter().any(|item| item.get("feedback").and_then(serde_json::Value::as_str) == Some("not_relevant")));
    let mut next = response("blocked_work:a");
    next.moves[0].goal_id = Some(goal.id);
    next.moves[0].source_ids.push("blocked_work:b".into());
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, next).unwrap(),
        0
    );
    // Independent evidence still produces useful new work.
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, response("blocked_work:b")).unwrap(),
        1
    );
}

#[test]
fn pause_and_changed_preferences_invalidate_in_flight_discovery() {
    let db = database();
    let original = enabled(&db);
    task(&db, "a", None);
    let ctx = context::collect(&db, &original).unwrap();
    let mut updated = original.clone();
    updated.enabled = false;
    let updated = MovesService::save_settings(&db, updated).unwrap();
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &original, response("task:a")).unwrap(),
        0
    );
    assert!(
        context::claim_evaluation(&db, &updated, &ctx, true, "requested")
            .unwrap()
            .is_none()
    );
}

#[test]
fn task_representation_changes_preserve_refusal_but_new_facts_allow_new_work() {
    let db = database();
    let settings = enabled(&db);
    let first = card(&db, &settings, "case");
    MovesService::review(&db, &first.id, "not_relevant").unwrap();
    MovesService::save_goal(&db, None, MoveGoalInput {
        title: "Delivery".into(), instruction: "Follow evidenced release blockers.".into(), project_id: None, enabled: true,
    }).unwrap();
    let snapshot = context::collect(&db, &settings).unwrap();
    assert_eq!(MovesService::insert_proposals(&db, &snapshot, &settings, response("blocked_work:case")).unwrap(), 0);
    db.connection().execute("UPDATE tasks SET summary='New evidence: the API contract changed after the previous review' WHERE id='case'", []).unwrap();
    let snapshot = context::collect(&db, &settings).unwrap();
    assert_eq!(MovesService::insert_proposals(&db, &snapshot, &settings, response("blocked_work:case")).unwrap(), 1);
}

#[test]
fn quiet_revisit_is_capped_so_legacy_day_long_silence_does_not_stick() {
    assert_eq!(context::clamp_revisit(1440, true), 60);
    assert_eq!(context::clamp_revisit(15, true), 30);
    assert_eq!(context::clamp_revisit(1440, false), 180);
    assert_eq!(context::clamp_revisit(90, false), 90);

    let db = database();
    let settings = enabled(&db);
    task(&db, "legacy-quiet", None);
    let ctx = context::collect(&db, &settings).unwrap();
    let two_hours_ago = (Utc::now() - chrono::Duration::hours(2)).to_rfc3339();
    db.connection()
        .execute(
            "INSERT INTO move_evaluations(id,state,reason,fingerprint,revision,created_at,ended_at,produced,revisit_minutes) VALUES('legacy','quiet','context',?1,1,?2,?2,0,1440)",
            rusqlite::params![ctx.fingerprint, two_hours_ago],
        )
        .unwrap();
    assert!(
        context::claim_evaluation(&db, &settings, &ctx, false, "context")
            .unwrap()
            .is_some(),
        "a quiet 1440-minute legacy row must unlock after the 60-minute aliveness cap"
    );
}

#[test]
fn budgets_count_attempts_and_single_claim_coalesces_concurrent_events() {
    let db = database();
    let mut settings = enabled(&db);
    settings.daily_evaluation_limit = 1;
    settings = MovesService::save_settings(&db, settings).unwrap();
    task(&db, "a", None);
    let ctx = context::collect(&db, &settings).unwrap();
    let id = context::claim_evaluation(&db, &settings, &ctx, true, "requested")
        .unwrap()
        .unwrap();
    assert!(
        context::claim_evaluation(&db, &settings, &ctx, true, "requested")
            .unwrap()
            .is_none()
    );
    let two_hours_ago = (Utc::now() - chrono::Duration::hours(2)).to_rfc3339();
    db.connection()
        .execute(
            "UPDATE move_evaluations SET state='failed',created_at=?2 WHERE id=?1",
            rusqlite::params![id, two_hours_ago],
        )
        .unwrap();
    assert!(
        context::claim_evaluation(&db, &settings, &ctx, true, "requested")
            .unwrap()
            .is_some(),
        "failed model blips must not burn the daily discovery budget"
    );
}

#[test]
fn card_budget_is_enforced_before_persistence() {
    let db = database();
    let mut settings = enabled(&db);
    settings.daily_move_limit = 1;
    settings = MovesService::save_settings(&db, settings).unwrap();
    card(&db, &settings, "a");
    task(&db, "b", None);
    let ctx = context::collect(&db, &settings).unwrap();
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, response("task:b")).unwrap(),
        0
    );
}

#[test]
fn quiet_hours_and_day_boundary_follow_the_selected_timezone() {
    let settings = MovesSettings {
        timezone: "Europe/Paris".into(),
        ..Default::default()
    };
    let winter = Utc.with_ymd_and_hms(2026, 12, 13, 21, 30, 0).unwrap();
    assert!(quiet_at(&settings, winter));
    assert!(!quiet_at(
        &settings,
        Utc.with_ymd_and_hms(2026, 12, 13, 12, 0, 0).unwrap()
    ));
    let summer = Utc.with_ymd_and_hms(2026, 7, 13, 20, 30, 0).unwrap();
    assert!(quiet_at(&settings, summer));
    assert_eq!(day_start(&settings, winter), "2026-12-12T23:00:00+00:00");
    assert_eq!(day_start(&settings, summer), "2026-07-12T22:00:00+00:00");
}

#[test]
fn a_move_can_only_be_claimed_once_and_never_replayed_after_restart() {
    let db = database();
    let settings = enabled(&db);
    let item = card(&db, &settings, "a");
    let (_, cid) = claim_move(&db, &item.id, false).unwrap();
    assert!(claim_move(&db, &item.id, false).is_err());
    MovesService::reconcile(&db, true).unwrap();
    let recovered = MovesService::get(&db, &item.id).unwrap();
    assert_eq!(recovered.state, "failed");
    assert_eq!(recovered.conversation_id, Some(cid));
    assert!(claim_move(&db, &item.id, false).is_err());
    let count: i64 = db
        .connection()
        .query_row("SELECT count(*) FROM conversations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 2, "one durable owner chat and one delegated work chat");
    let delegated: i64 = db.connection().query_row(
        "SELECT count(*) FROM conversations WHERE id NOT IN (SELECT conversation_id FROM moves_agents)",
        [], |row| row.get(0)
    ).unwrap();
    assert_eq!(delegated, 1, "recovery must not create a second worker");
}

#[test]
fn pending_permissions_keep_moves_actionable_and_resume_in_the_feed() {
    let db = database();
    let settings = enabled(&db);
    let item = card(&db, &settings, "evidence");
    let (_, cid) = claim_move(&db, &item.id, false).unwrap();
    let mode: String = db
        .connection()
        .query_row(
            "SELECT bob_mode FROM conversations WHERE id=?1",
            [&cid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        mode, "agent",
        "explicitly delegated work uses normal Agent permissions"
    );
    task(&db, "execution", None);
    {
        let conn = db.connection();
        conn.execute(
            "UPDATE tasks SET state='cancelled',conversation_id=?1 WHERE id='execution'",
            [&cid],
        )
        .unwrap();
        conn.execute(
            "UPDATE moves SET state='running',task_id='execution' WHERE id=?1",
            [&item.id],
        )
        .unwrap();
        conn.execute("INSERT INTO approvals(id,task_id,action_type,human_description,decision,created_at) VALUES('permission','execution','read','Inspect source','pending',?1)", [Utc::now().to_rfc3339()]).unwrap();
    }
    MovesService::reconcile(&db, false).unwrap();
    assert_eq!(
        MovesService::get(&db, &item.id).unwrap().state,
        "needs_approval"
    );
    {
        let conn = db.connection();
        conn.execute(
            "UPDATE approvals SET decision='approved' WHERE id='permission'",
            [],
        )
        .unwrap();
        conn.execute("UPDATE tasks SET state='running' WHERE id='execution'", [])
            .unwrap();
        // Recover an older cancellation mapping, too.
        conn.execute("UPDATE moves SET state='cancelled' WHERE id=?1", [&item.id])
            .unwrap();
    }
    MovesService::reconcile(&db, false).unwrap();
    assert_eq!(MovesService::get(&db, &item.id).unwrap().state, "running");
    db.connection()
        .execute(
            "UPDATE tasks SET state='completed',summary='A verified result' WHERE id='execution'",
            [],
        )
        .unwrap();
    db.connection()
        .execute("UPDATE moves SET state='cancelled' WHERE id=?1", [&item.id])
        .unwrap();
    MovesService::reconcile(&db, false).unwrap();
    let result = MovesService::get(&db, &item.id).unwrap();
    assert_eq!(result.state, "completed");
    assert_eq!(result.result.as_deref(), Some("A verified result"));
}

#[test]
fn automatic_preparation_obeys_autonomy_scope_confidence_and_one_run_limit() {
    let db = database();
    let mut settings = enabled(&db);
    let item = card(&db, &settings, "a");
    assert!(claim_move(&db, &item.id, true).is_err());
    settings.autonomy = "prepare".into();
    settings = MovesService::save_settings(&db, settings).unwrap();
    let second = card(&db, &settings, "b");
    let (_, cid) = claim_move(&db, &item.id, true).unwrap();
    assert!(claim_move(&db, &second.id, true).is_ok());
    let third = card(&db, &settings, "third");
    assert!(claim_move(&db, &third.id, true).is_err());
    let mode: String = db
        .connection()
        .query_row(
            "SELECT bob_mode FROM conversations WHERE id=?1",
            [cid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(mode, "ask");
}

#[test]
fn revoked_sources_stop_automatic_preparation_and_moves_do_not_feed_themselves() {
    let db = database();
    let mut settings = enabled(&db);
    let item = card(&db, &settings, "a");
    settings.autonomy = "prepare".into();
    settings.include_tasks = false;
    settings = MovesService::save_settings(&db, settings).unwrap();
    assert!(claim_move(&db, &item.id, true).is_err());
    settings.include_tasks = true;
    let settings = MovesService::save_settings(&db, settings).unwrap();
    let (_, cid) = claim_move(&db, &item.id, false).unwrap();
    task(&db, "generated", None);
    db.connection()
        .execute(
            "UPDATE tasks SET conversation_id=?1 WHERE id='generated'",
            [cid],
        )
        .unwrap();
    let ctx = context::collect(&db, &settings).unwrap();
    assert!(!ctx
        .sources
        .iter()
        .any(|source| source.id == "task:generated"));
}

#[test]
fn task_progress_does_not_invalidate_context_but_a_real_state_change_does() {
    let db = database();
    let settings = enabled(&db);
    task(&db, "a", None);
    let before = context::collect(&db, &settings).unwrap().fingerprint;
    db.connection()
        .execute(
            "UPDATE tasks SET progress=.5,updated_at=?1 WHERE id='a'",
            [Utc::now().to_rfc3339()],
        )
        .unwrap();
    assert_eq!(
        before,
        context::collect(&db, &settings).unwrap().fingerprint
    );
    db.connection()
        .execute("UPDATE tasks SET state='completed' WHERE id='a'", [])
        .unwrap();
    assert_ne!(
        before,
        context::collect(&db, &settings).unwrap().fingerprint
    );
}

#[test]
fn snoozes_and_goal_changes_are_persisted_and_running_work_cannot_be_dismissed() {
    let db = database();
    let settings = enabled(&db);
    let item = card(&db, &settings, "a");
    MovesService::review(&db, &item.id, "snooze").unwrap();
    assert_eq!(MovesService::get(&db, &item.id).unwrap().state, "snoozed");
    assert!(claim_move(&db, &item.id, false).is_err());
    db.connection()
        .execute(
            "UPDATE moves SET snoozed_until=datetime('now','-1 minute') WHERE id=?1",
            [&item.id],
        )
        .unwrap();
    MovesService::reconcile(&db, false).unwrap();
    assert_eq!(MovesService::get(&db, &item.id).unwrap().state, "suggested");
    let before = context::collect(&db, &settings).unwrap().fingerprint;
    MovesService::save_goal(
        &db,
        None,
        MoveGoalInput {
            title: "Keep moving".into(),
            instruction: "Investigate evidenced blockers".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    assert_ne!(
        before,
        context::collect(&db, &settings).unwrap().fingerprint
    );
    claim_move(&db, &item.id, false).unwrap();
    assert!(MovesService::review(&db, &item.id, "not_relevant").is_err());
}

#[test]
fn archived_projects_and_their_goals_are_no_longer_discovery_sources() {
    let db = database();
    project(&db, "archived");
    task(&db, "old", Some("archived"));
    let settings = enabled(&db);
    MovesService::save_goal(
        &db,
        None,
        MoveGoalInput {
            title: "Old goal".into(),
            instruction: "Keep this project moving".into(),
            project_id: Some("archived".into()),
            enabled: true,
        },
    )
    .unwrap();
    db.connection()
        .execute("UPDATE projects SET archived=1 WHERE id='archived'", [])
        .unwrap();
    let ctx = context::collect(&db, &settings).unwrap();
    assert!(ctx.goals.is_empty());
    assert!(!ctx.sources.iter().any(|source| {
        matches!(
            source.kind.as_str(),
            "project" | "task" | "goal" | "conversation" | "file"
        ) || source.project_id.as_deref() == Some("archived")
    }));
}

#[test]
fn completed_work_informs_follow_through_but_cannot_create_an_automatic_chain() {
    let db = database();
    let mut settings = enabled(&db);
    settings.autonomy = "prepare".into();
    let settings = MovesService::save_settings(&db, settings).unwrap();
    let goal = MovesService::save_goal(
        &db,
        None,
        MoveGoalInput {
            title: "Resolve the release blocker".into(),
            instruction: "Diagnose the failure and bring back decisions".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    task(&db, "a", None);
    let ctx = context::collect(&db, &settings).unwrap();
    let mut proposal = response("blocked_work:a");
    proposal.moves[0].goal_id = Some(goal.id);
    MovesService::insert_proposals(&db, &ctx, &settings, proposal).unwrap();
    let first = MovesService::list(&db).unwrap().remove(0);
    db.connection().execute("UPDATE moves SET state='completed',result='The failure is due to a missing build setting.' WHERE id=?1",[&first.id]).unwrap();
    let ctx = context::collect(&db, &settings).unwrap();
    let evidence = format!("move:{}", first.id);
    assert!(ctx.sources.iter().any(|source| source.id == evidence));
    assert_eq!(
        MovesService::insert_proposals(&db, &ctx, &settings, response(&evidence)).unwrap(),
        1
    );
    let next = MovesService::list(&db)
        .unwrap()
        .into_iter()
        .find(|item| item.id != first.id)
        .unwrap();
    assert!(
        claim_move(&db, &next.id, true).is_ok(),
        "a verified result can motivate bounded follow-through"
    );
    assert!(
        claim_move(&db, &next.id, false).is_err(),
        "an already started continuation cannot be launched twice"
    );
}

#[test]
fn context_is_bounded_even_with_many_long_goals_and_chats() {
    let db = database();
    let mut settings = enabled(&db);
    settings.include_conversations = true;
    for index in 0..30 {
        MovesService::save_goal(
            &db,
            None,
            MoveGoalInput {
                title: format!("Goal {index}"),
                instruction: "a".repeat(8000),
                project_id: None,
                enabled: true,
            },
        )
        .unwrap();
        db.connection()
            .execute(
                "INSERT INTO conversations(id,title,summary,date) VALUES(?1,'Long chat',?2,?3)",
                params![
                    format!("chat-{index}"),
                    "b".repeat(20_000),
                    Utc::now().to_rfc3339()
                ],
            )
            .unwrap();
    }
    let ctx = context::collect(&db, &settings).unwrap();
    assert!(
        ctx.goals
            .iter()
            .map(|goal| goal.input.instruction.chars().count())
            .sum::<usize>()
            <= 6000
    );
    assert!(
        ctx.sources
            .iter()
            .map(|source| source.detail.chars().count() + source.title.chars().count())
            .sum::<usize>()
            <= 20_000
    );
    assert!(serde_json::to_string(&ctx).unwrap().len() < 35_000);
}

#[test]
fn source_revocation_also_excludes_derived_move_history_from_the_model() {
    let db = database();
    let mut settings = enabled(&db);
    let item = card(&db, &settings, "private-task");
    db.connection()
        .execute(
            "UPDATE moves SET state='completed',result='A derived confidential result' WHERE id=?1",
            [&item.id],
        )
        .unwrap();
    assert!(!context::collect(&db, &settings)
        .unwrap()
        .recent_moves
        .is_empty());
    settings.include_tasks = false;
    let settings = MovesService::save_settings(&db, settings).unwrap();
    let context = context::collect(&db, &settings).unwrap();
    assert!(context.recent_moves.is_empty());
    assert!(!serde_json::to_string(&context)
        .unwrap()
        .contains("confidential"));
    // Historical cards remain locally reviewable; discovery simply loses access.
    assert_eq!(MovesService::get(&db, &item.id).unwrap().state, "completed");
}

#[test]
fn changing_proposal_kind_does_not_duplicate_the_same_observed_change() {
    let db = database();
    let settings = enabled(&db);
    let first = card(&db, &settings, "same-change");
    for state in ["running", "completed"] {
        db.connection()
            .execute(
                "UPDATE moves SET state=?2 WHERE id=?1",
                params![first.id, state],
            )
            .unwrap();
        let snapshot = context::collect(&db, &settings).unwrap();
        let mut next = response("task:same-change");
        next.moves[0].kind = "decision".into();
        next.moves[0].title = "Confirm the same result".into();
        assert_eq!(
            MovesService::insert_proposals(&db, &snapshot, &settings, next).unwrap(),
            0
        );
    }
}

#[test]
fn paused_project_sources_do_not_wake_when_another_responsibility_remains_active() {
    let db = database();
    let settings = enabled(&db);
    for id in ["paused", "active"] {
        project(&db, id);
        task(&db, id, Some(id));
    }
    for (id, on) in [("paused", false), ("active", true)] {
        MovesService::save_goal(
            &db,
            None,
            MoveGoalInput {
                title: id.into(),
                instruction: "Follow only this project".into(),
                project_id: Some(id.into()),
                enabled: on,
            },
        )
        .unwrap();
    }
    let snapshot = context::collect(&db, &settings).unwrap();
    assert!(snapshot.sources.iter().any(|s| s.id == "blocked_work:active"));
    assert!(!snapshot
        .sources
        .iter()
        .any(|s| s.project_id.as_deref() == Some("paused")));
    assert_eq!(
        MovesService::insert_proposals(&db, &snapshot, &settings, response("blocked_work:paused")).unwrap(),
        0
    );
}
