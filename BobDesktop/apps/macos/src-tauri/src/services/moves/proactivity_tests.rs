use super::{
    attention, chat, context, history, inference, integrations, job_watch, models::*,
    runtime::claim_move, MovesService,
};
use crate::db::Database;
use chrono::{Duration, Utc};
use rusqlite::params;
use serde_json::json;

fn db() -> Database {
    let d = Database::new_in_memory().unwrap();
    d.run_migrations().unwrap();
    d
}
fn enable(d: &Database) -> MovesSettings {
    MovesService::save_settings(
        d,
        MovesSettings {
            enabled: true,
            quiet_hours_enabled: false,
            ..Default::default()
        },
    )
    .unwrap()
}
fn job(d: &Database, approval: bool) -> (chat::Agent, String) {
    let a = chat::ensure_primary(d).unwrap();
    let w = chat::manage(
        d,
        &a.conversation_id,
        &json!({"action":"launch","instruction":"Préparer le fichier budget.md","mode":"agent"}),
    )
    .unwrap();
    let mid = w["id"].as_str().unwrap().to_string();
    let old = (Utc::now() - Duration::minutes(20)).to_rfc3339();
    let c = d.connection();
    c.execute(
        "INSERT INTO conversations(id,title,date) VALUES('worker-chat','Worker',?1)",
        [&old],
    )
    .unwrap();
    c.execute("INSERT INTO tasks(id,objective,state,conversation_id,summary,created_at,updated_at) VALUES('task','Budget',?1,'worker-chat','Il manque le taux de conversion',?2,?2)",params![if approval{"cancelled"}else{"awaiting_info"},old]).unwrap();
    c.execute("UPDATE moves SET task_id='task',conversation_id='worker-chat',state='needs_approval' WHERE id=?1",[&mid]).unwrap();
    if approval {
        c.execute("INSERT INTO approvals(id,task_id,action_type,human_description,command_or_change,decision,created_at) VALUES('permission','task','edit','Créer budget.md','budget.md','pending',?1)",[&old]).unwrap();
    }
    (a, mid)
}

#[test]
fn reminder_never_approves_and_a_yes_to_a_digest_is_not_consent() {
    let d = db();
    enable(&d);
    let (a, _) = job(&d, true);
    chat::publish(&d).unwrap();
    let now = Utc::now();
    assert_eq!(
        attention::publish(&d, now).unwrap(),
        vec![a.conversation_id.clone()]
    );
    assert!(attention::publish(&d, now + Duration::minutes(1))
        .unwrap()
        .is_empty());
    let c = d.connection();
    assert_eq!(
        c.query_row(
            "SELECT decision FROM approvals WHERE id='permission'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "pending"
    );
    c.execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES('yes',?1,'user','Oui',?2)",params![a.conversation_id,(now+Duration::seconds(1)).to_rfc3339()]).unwrap();
    drop(c);
    assert!(chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"approve","id":"permission"})
    )
    .is_err());
    assert_eq!(
        d.connection()
            .query_row(
                "SELECT count(*) FROM moves_requests WHERE operation='approve'",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
        0
    );
    d.connection()
        .execute(
            "UPDATE approvals SET decision='approved' WHERE id='permission'",
            [],
        )
        .unwrap();
    assert!(attention::publish(&d, now + Duration::hours(5))
        .unwrap()
        .is_empty());
    assert!(attention::list(&d, &a.id).unwrap().is_empty());
}

#[test]
fn followups_are_spaced_bounded_and_durable() {
    let d = db();
    enable(&d);
    let (_, _) = job(&d, true);
    let now = Utc::now();
    assert_eq!(attention::publish(&d, now).unwrap().len(), 1);
    assert!(attention::publish(&d, now + Duration::hours(1))
        .unwrap()
        .is_empty());
    assert_eq!(
        attention::publish(&d, now + Duration::hours(4))
            .unwrap()
            .len(),
        1
    );
    assert!(attention::publish(&d, now + Duration::hours(5))
        .unwrap()
        .is_empty());
    assert_eq!(
        attention::publish(&d, now + Duration::hours(28))
            .unwrap()
            .len(),
        1
    );
    assert!(attention::publish(&d, now + Duration::hours(60))
        .unwrap()
        .is_empty());
    assert_eq!(
        d.connection()
            .query_row(
                "SELECT notification_count FROM moves_attention WHERE id='approval:permission'",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
        3
    );
}

#[test]
fn snooze_mute_and_pause_do_not_change_the_permission_or_job() {
    let d = db();
    enable(&d);
    let (a, mid) = job(&d, true);
    let now = Utc::now();
    attention::control(
        &d,
        &a.id,
        "approval:permission",
        "snooze_attention",
        Some(&(now + Duration::hours(2)).to_rfc3339()),
    )
    .unwrap();
    assert!(attention::publish(&d, now + Duration::minutes(30))
        .unwrap()
        .is_empty());
    assert_eq!(
        attention::publish(&d, now + Duration::hours(3))
            .unwrap()
            .len(),
        1
    );
    attention::control(&d, &a.id, "approval:permission", "mute_attention", None).unwrap();
    assert!(attention::publish(&d, now + Duration::hours(30))
        .unwrap()
        .is_empty());
    assert_eq!(MovesService::get(&d, &mid).unwrap().state, "needs_approval");
    assert_eq!(
        d.connection()
            .query_row(
                "SELECT decision FROM approvals WHERE id='permission'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "pending"
    );
    assert!(attention::control(
        &d,
        "someone-else",
        "approval:permission",
        "resume_attention",
        None
    )
    .is_err());
    attention::control(&d, &a.id, "approval:permission", "resume_attention", None).unwrap();
    chat::manage(&d, &a.conversation_id, &json!({"action":"pause"})).unwrap();
    assert!(attention::publish(&d, now + Duration::hours(50))
        .unwrap()
        .is_empty());
}

#[test]
fn quiet_hours_and_foreground_work_defer_reminders() {
    let d = db();
    let mut s = enable(&d);
    let (a, _) = job(&d, true);
    let now = Utc::now();
    s.quiet_hours_enabled = true;
    s.quiet_start_hour = 0;
    s.quiet_end_hour = 0;
    s = MovesService::save_settings(&d, s).unwrap();
    assert!(attention::publish(&d, now).unwrap().is_empty());
    s.quiet_hours_enabled = false;
    MovesService::save_settings(&d, s).unwrap();
    d.connection().execute("INSERT INTO tasks(id,objective,state,conversation_id,created_at,updated_at) VALUES('owner-turn','Reply','running',?1,?2,?2)",params![a.conversation_id,now.to_rfc3339()]).unwrap();
    assert!(attention::publish(&d, now).unwrap().is_empty());
    d.connection()
        .execute(
            "UPDATE tasks SET state='completed' WHERE id='owner-turn'",
            [],
        )
        .unwrap();
    assert_eq!(attention::publish(&d, now).unwrap().len(), 1);
}

#[test]
fn reminders_are_grouped_and_the_daily_digest_budget_is_enforced() {
    let d = db();
    let mut s = enable(&d);
    s.reminder_daily_limit = 1;
    MovesService::save_settings(&d, s).unwrap();
    let (a, _) = job(&d, true);
    let now = Utc::now();
    for id in ["two", "three", "four"] {
        d.connection().execute("INSERT INTO approvals(id,task_id,action_type,human_description,command_or_change,decision,created_at) VALUES(?1,'task','edit',?1,'budget.md','pending',?2)",params![id,(now-Duration::minutes(20)).to_rfc3339()]).unwrap();
    }
    assert_eq!(attention::publish(&d, now).unwrap().len(), 1);
    assert_eq!(
        d.connection()
            .query_row(
                "SELECT count(*) FROM moves_attention WHERE notification_count=1",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
        3
    );
    assert!(attention::publish(&d, now + Duration::minutes(30))
        .unwrap()
        .is_empty());
    assert_eq!(attention::list(&d, &a.id).unwrap().len(), 4);
}

#[test]
fn muting_a_blocker_also_stops_background_investigations_of_that_point() {
    let d = db();
    let s = enable(&d);
    let (a, _) = job(&d, false);
    assert!(context::collect(&d, &s)
        .unwrap()
        .sources
        .iter()
        .any(|s| s.id == "blocked_work:task"));
    attention::control(&d, &a.id, "blocked:task", "mute_attention", None).unwrap();
    assert!(!context::collect(&d, &s)
        .unwrap()
        .sources
        .iter()
        .any(|s| s.id == "blocked_work:task" || s.id == "task:task"));
}

#[test]
fn external_blockers_require_an_active_authorized_responsibility() {
    let d = db();
    let (a, s, gid) = history_setup(&d);
    let old = (Utc::now() - Duration::minutes(5)).to_rfc3339();
    d.connection().execute("INSERT INTO tasks(id,objective,state,project_id,summary,created_at,updated_at) VALUES('external','Publication','awaiting_info','p','Il manque la date du lancement',?1,?1)",[old]).unwrap();
    assert!(attention::candidates(&d, &s)
        .unwrap()
        .iter()
        .any(|a| a.task_id == "external"));
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"pause_goal","id":gid}),
    )
    .unwrap();
    assert!(attention::candidates(&d, &s).unwrap().is_empty());
    assert!(attention::publish(&d, Utc::now()).unwrap().is_empty());
}

#[test]
fn paused_specialist_work_cannot_be_reassigned_to_the_primary_agent() {
    let d = db();
    let s = enable(&d);
    let parent = chat::ensure_primary(&d).unwrap();
    let child = chat::manage(
        &d,
        &parent.conversation_id,
        &json!({"action":"create_agent","name":"Focus","instruction":"Suivi"}),
    )
    .unwrap();
    let cid = child["agent"]["conversationId"].as_str().unwrap();
    let work = chat::manage(
        &d,
        cid,
        &json!({"action":"launch","instruction":"Analyser le devis","mode":"ask"}),
    )
    .unwrap();
    let mid = work["id"].as_str().unwrap();
    let now = Utc::now().to_rfc3339();
    d.connection().execute("INSERT INTO tasks(id,objective,state,summary,created_at,updated_at) VALUES('specialist','Devis','awaiting_info','Il manque le tarif',?1,?1)",[now]).unwrap();
    d.connection()
        .execute(
            "UPDATE moves SET task_id='specialist',state='needs_approval' WHERE id=?1",
            [mid],
        )
        .unwrap();
    let snapshot = context::collect(&d, &s).unwrap();
    assert!(snapshot
        .sources
        .iter()
        .any(|s| s.id == "blocked_work:specialist"));
    chat::manage(&d, cid, &json!({"action":"pause"})).unwrap();
    let proposal=inference::parse(&json!({"moves":[{"title":"Diagnostiquer le devis","summary":"Identifier le tarif manquant","whyNow":"Le travail attend une information","kind":"research","priority":"normal","confidence":0.95,"actionPrompt":"Lire le devis sans modifier","sourceIds":["blocked_work:specialist"],"goalId":null}],"revisitMinutes":60}).to_string()).unwrap();
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, proposal).unwrap(),
        0
    );
}

#[test]
fn owned_blockers_are_visible_without_general_task_access_but_cannot_create_diagnosis_loops() {
    let d = db();
    let mut s = enable(&d);
    let (a, mid) = job(&d, false);
    s.include_tasks = false;
    s = MovesService::save_settings(&d, s).unwrap();
    let snapshot = context::collect(&d, &s).unwrap();
    let source = snapshot
        .sources
        .iter()
        .find(|s| s.id == "blocked_work:task")
        .unwrap();
    assert_eq!(
        source.conversation_id.as_deref(),
        Some(a.conversation_id.as_str())
    );
    let response=inference::parse(&json!({"moves":[{"title":"Identifier l’information manquante","summary":"Préparer les questions à trancher","whyNow":"Le travail attend une information enregistrée","kind":"research","priority":"high","confidence":0.95,"actionPrompt":"Relire le contexte en lecture seule, sans réexécuter l’opération initiale.","sourceIds":[source.id],"goalId":null}],"revisitMinutes":60}).to_string()).unwrap();
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, response).unwrap(),
        1
    );
    let follow = MovesService::list(&d)
        .unwrap()
        .into_iter()
        .find(|m| m.id != mid)
        .unwrap();
    assert_eq!(follow.owner_agent_id.as_deref(), Some(a.id.as_str()));
    d.connection().execute("INSERT INTO tasks(id,objective,state,created_at,updated_at) VALUES('diagnosis','Diagnose','failed',?1,?1)",[Utc::now().to_rfc3339()]).unwrap();
    d.connection()
        .execute(
            "UPDATE moves SET task_id='diagnosis',state='failed' WHERE id=?1",
            [follow.id],
        )
        .unwrap();
    let next = context::collect(&d, &s).unwrap();
    assert!(!next
        .sources
        .iter()
        .any(|s| s.id == "blocked_work:diagnosis"));
    d.connection().execute("INSERT INTO approvals(id,task_id,action_type,human_description,decision,created_at) VALUES('denied','task','edit','Do not retry','denied',?1)",[Utc::now().to_rfc3339()]).unwrap();
    assert!(!context::collect(&d, &s)
        .unwrap()
        .sources
        .iter()
        .any(|s| s.id == "blocked_work:task"));
}

fn history_setup(d: &Database) -> (chat::Agent, MovesSettings, String) {
    let a = chat::ensure_primary(d).unwrap();
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','Projet',?1,?1)",
            [&now],
        )
        .unwrap();
    d.connection().execute("INSERT INTO conversations(id,title,project_id,summary,date) VALUES('origin','Discussion produit','p','Pistes non validées',?1)",[&now]).unwrap();
    for (id, content) in [
        (
            "idea-one",
            "Une idée pour plus tard : exporter le budget en CSV pour la comptabilité.",
        ),
        (
            "idea-two",
            "Une autre piste : comparer les versions du devis pour repérer les changements.",
        ),
    ] {
        d.connection().execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES(?1,'origin','user',?2,'2025-01-01T12:00:00+00:00')",params![id,content]).unwrap();
    }
    let g=chat::manage(d,&a.conversation_id,&json!({"action":"set_goal","title":"Retrouver les pistes","instruction":"Retrouver les idées de l’historique et vérifier leur pertinence, sans les mettre en œuvre","projectId":"p"})).unwrap();
    let mut s = MovesService::settings(d).unwrap();
    s.include_conversations = true;
    s.project_ideas_enabled = true;
    s.quiet_hours_enabled = false;
    s.project_ids = vec!["p".into()];
    s = MovesService::save_settings(d, s).unwrap();
    (a, s, g["goal"]["id"].as_str().unwrap().to_string())
}

fn idea(source: &MoveSource, goal: &str, quote: &str, action: &str) -> Discovery {
    inference::parse(&json!({"moves":[{"title":"Une piste de la discussion","summary":format!("Je peux {}. Tu veux que je prépare cette analyse ?",action.to_lowercase()),"whyNow":"Elle se rapporte à l’objectif enregistré du projet","kind":"idea","priority":"normal","confidence":0.95,"actionPrompt":action,"sourceIds":[source.id],"goalId":goal,"sourceQuote":quote}],"revisitMinutes":180}).to_string()).unwrap()
}

#[test]
fn historical_ideas_require_a_real_quote_link_and_user_acceptance() {
    let d = db();
    let (a, s, gid) = history_setup(&d);
    let ctx = context::collect(&d, &s).unwrap();
    let source = ctx
        .sources
        .iter()
        .find(|s| s.id == "history:idea-one")
        .unwrap();
    assert_eq!(
        MovesService::insert_proposals(
            &d,
            &ctx,
            &s,
            idea(
                source,
                &gid,
                "Une fonctionnalité qui n’a jamais été discutée",
                "Évaluer une nouvelle fonctionnalité"
            )
        )
        .unwrap(),
        0
    );
    assert_eq!(
        MovesService::insert_proposals(
            &d,
            &ctx,
            &s,
            idea(
                source,
                &gid,
                "exporter le budget en CSV pour la comptabilité",
                "Évaluer la faisabilité de l’export CSV en lecture seule"
            )
        )
        .unwrap(),
        1
    );
    let work = MovesService::list(&d).unwrap().remove(0);
    assert_eq!(work.kind, "idea");
    assert!(claim_move(&d, &work.id, true).is_err());
    assert!(work.task_id.is_none());
    chat::publish(&d).unwrap();
    let body:String=d.connection().query_row("SELECT content FROM messages WHERE conversation_id=?1 ORDER BY created_at DESC LIMIT 1",[a.conversation_id],|r|r.get(0)).unwrap();
    assert!(
        body.contains("/chat/origin") && body.contains("Discussion produit"),
        "human idea tip should link the origin chat without dumping the raw quote: {body}"
    );
    assert!(
        !body.contains("pas une invention") && !body.contains('>'),
        "must not dump meta filler or blockquotes: {body}"
    );
    assert_eq!(body.matches('?').count(), 1, "one ask only: {body}");
}

#[test]
fn ideas_have_a_project_cooldown_and_used_excerpts_do_not_feed_themselves() {
    let d = db();
    let (_, s, gid) = history_setup(&d);
    let ctx = context::collect(&d, &s).unwrap();
    let one = ctx
        .sources
        .iter()
        .find(|s| s.id == "history:idea-one")
        .unwrap();
    let two = ctx
        .sources
        .iter()
        .find(|s| s.id == "history:idea-two")
        .unwrap();
    assert_eq!(
        MovesService::insert_proposals(
            &d,
            &ctx,
            &s,
            idea(
                one,
                &gid,
                "exporter le budget en CSV pour la comptabilité",
                "Évaluer l’export CSV pour les comptables"
            )
        )
        .unwrap(),
        1
    );
    assert_eq!(
        MovesService::insert_proposals(
            &d,
            &ctx,
            &s,
            idea(
                two,
                &gid,
                "comparer les versions du devis",
                "Évaluer une comparaison des versions du devis"
            )
        )
        .unwrap(),
        0
    );
    assert!(!history::collect(&d, &s, Utc::now())
        .unwrap()
        .iter()
        .any(|s| s.id == "history:idea-one"));
    d.connection()
        .execute(
            "UPDATE moves SET created_at=?1,payload=json_set(payload,'$.createdAt',?1)",
            [(Utc::now() - Duration::hours(25)).to_rfc3339()],
        )
        .unwrap();
    let fresh = context::collect(&d, &s).unwrap();
    let source = fresh
        .sources
        .iter()
        .find(|s| s.id == "history:idea-two")
        .unwrap();
    assert_eq!(
        MovesService::insert_proposals(
            &d,
            &fresh,
            &s,
            idea(
                source,
                &gid,
                "comparer les versions du devis",
                "Évaluer une comparaison des versions du devis"
            )
        )
        .unwrap(),
        1
    );
}

#[test]
fn history_is_opt_in_scoped_and_carries_recent_resolution_context() {
    let d = db();
    let (_, mut s, _) = history_setup(&d);
    let now = Utc::now();
    d.connection().execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES('closed','origin','user','Ce point est déjà réalisé et validé, ne plus le proposer.',?1)",[now.to_rfc3339()]).unwrap();
    let sources = history::collect(&d, &s, now).unwrap();
    assert!(sources.iter().all(|s| s.project_id.as_deref() == Some("p")));
    assert!(sources.iter().any(|s| s.detail.contains("déjà réalisé")));
    s.include_conversations = false;
    assert!(history::collect(&d, &s, now).unwrap().is_empty());
    s.include_conversations = true;
    s.project_ids = vec!["not-allowed".into()];
    assert!(history::collect(&d, &s, now).unwrap().is_empty());
}

#[test]
fn pausing_a_specialist_does_not_resume_its_individually_paused_goals() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let child = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"create_agent","name":"Projet","instruction":"Suivi"}),
    )
    .unwrap();
    let cid = child["agent"]["conversationId"].as_str().unwrap();
    let g = chat::manage(
        &d,
        cid,
        &json!({"action":"set_goal","instruction":"Surveiller les blocages"}),
    )
    .unwrap();
    let id = g["goal"]["id"].as_str().unwrap();
    chat::manage(&d, cid, &json!({"action":"pause_goal","id":id})).unwrap();
    chat::manage(&d, cid, &json!({"action":"pause"})).unwrap();
    chat::manage(&d, cid, &json!({"action":"resume"})).unwrap();
    assert!(!MovesService::goals(&d).unwrap()[0].input.enabled);
}

#[test]
fn bot_history_uses_user_ideas_but_not_its_own_suggestions_or_paused_chats() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let mut s = enable(&d);
    s.include_conversations = true;
    for (id, role, text) in [
        (
            "human",
            "user",
            "Une idée : rapprocher les devis et les factures.",
        ),
        (
            "self",
            "assistant",
            "Une idée : construire un autre tableau de bord.",
        ),
    ] {
        d.connection().execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES(?1,?2,?3,?4,?5)",params![id,a.conversation_id,role,text,Utc::now().to_rfc3339()]).unwrap();
    }
    let sources = history::collect(&d, &s, Utc::now()).unwrap();
    assert!(sources.iter().any(|s| s.id == "history:human"));
    assert!(!sources.iter().any(|s| s.id == "history:self"));
    chat::manage(&d, &a.conversation_id, &json!({"action":"pause"})).unwrap();
    assert!(history::collect(&d, &s, Utc::now()).unwrap().is_empty());
}

#[test]
fn primary_pause_with_an_id_targets_the_specialist_and_rejects_unknown_agents() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    enable(&d);
    let child = chat::manage(&d, &a.conversation_id,
        &json!({"action":"create_agent","name":"Projet","instruction":"Suivi"})).unwrap();
    let id = child["agent"]["id"].as_str().unwrap();
    let result = chat::manage(&d, &a.conversation_id, &json!({"action":"pause","id":id})).unwrap();
    assert_eq!(result["agentId"], id);
    assert!(MovesService::settings(&d).unwrap().enabled);
    assert!(!chat::agents(&d).unwrap().iter().find(|a|a.id=="primary").unwrap().paused);
    assert!(chat::agents(&d).unwrap().iter().find(|a|a.id==id).unwrap().paused);
    assert!(chat::manage(&d, &a.conversation_id, &json!({"action":"pause","id":"missing"})).is_err());
    assert!(chat::manage(&d, &a.conversation_id, &json!({"action":"pause","id":id,"agentId":"primary"})).is_err());
    let cid = child["agent"]["conversationId"].as_str().unwrap();
    assert!(chat::manage(&d, cid, &json!({"action":"resume","id":"primary"})).is_err());
}

#[test]
fn watched_file_change_fallback_forces_a_follow_up_when_discovery_is_silent() {
    let snapshot = ContextSnapshot {
        sources: vec![MoveSource {
            id: "file:signal".into(),
            kind: "file".into(),
            title: "signal.txt".into(),
            detail: "Observed file: /tmp/signal.txt\nPROACTIVE_TRIGGER_42".into(),
            project_id: Some("proj".into()),
            conversation_id: None,
        }],
        goals: vec![MoveGoal {
            id: "goal-watch".into(),
            input: MoveGoalInput {
                title: "Surveiller signal.txt".into(),
                instruction: "Surveille signal.txt et signale chaque changement.".into(),
                project_id: Some("proj".into()),
                enabled: true,
            },
            created_at: Utc::now().to_rfc3339(),
        }],
        recent_moves: vec![],
        fingerprint: "changed".into(),
    };
    assert!(inference::fallback_watched_file_updates(&snapshot, false).is_empty());
    let proposals = inference::fallback_watched_file_updates(&snapshot, true);
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].kind, "follow_up");
    assert_eq!(proposals[0].source_ids, vec!["file:signal"]);
    assert_eq!(proposals[0].goal_id.as_deref(), Some("goal-watch"));
    assert!(proposals[0].summary.contains("PROACTIVE_TRIGGER_42"));
    assert!(proposals[0].summary.contains("J’ai remarqué"));
}

#[test]
fn watched_file_fallback_still_fires_after_earlier_title_for_same_file() {
    // A prior suggestion titled with the file name must not block a later content change.
    let snapshot = ContextSnapshot {
        sources: vec![MoveSource {
            id: "file:signal".into(),
            kind: "file".into(),
            title: "signal.txt".into(),
            detail: "Observed file: /tmp/signal.txt\nDOT_LIVE_TEST2 new-body".into(),
            project_id: None,
            conversation_id: None,
        }],
        goals: vec![MoveGoal {
            id: "goal-watch".into(),
            input: MoveGoalInput {
                title: "Surveiller signal Dot".into(),
                instruction: "Surveille signal.txt et signale chaque changement.".into(),
                project_id: None,
                enabled: true,
            },
            created_at: Utc::now().to_rfc3339(),
        }],
        recent_moves: vec![json!({
            "title":"Changement signal.txt — round 2",
            "summary":"Ancien contenu DOT_ROUND2",
            "kind":"follow_up",
            "state":"suggested",
            "sourceIds":["file:signal"]
        })],
        fingerprint: "changed-again".into(),
    };
    let proposals = inference::fallback_watched_file_updates(&snapshot, true);
    assert_eq!(proposals.len(), 1, "new file body must still produce a follow-up");
    assert!(proposals[0].summary.contains("new-body"));
    assert!(
        !proposals[0].summary.contains("DOT_LIVE_TEST2"),
        "user-facing summary must not dump DOT_* test tokens: {}",
        proposals[0].summary
    );
    // Exact prior body already reported → stay silent.
    let mut same = snapshot.clone();
    same.sources[0].detail =
        "Observed file: /tmp/signal.txt\nAncien contenu DOT_ROUND2".into();
    assert!(inference::fallback_watched_file_updates(&same, true).is_empty());
}

#[test]
fn ensure_follow_ups_replaces_stale_model_summaries_that_ignore_new_file_body() {
    let snapshot = ContextSnapshot {
        sources: vec![MoveSource {
            id: "file:signal".into(),
            kind: "file".into(),
            title: "signal.txt".into(),
            detail: "Observed file: /tmp/signal.txt\nDOT_EXACT_NOW".into(),
            project_id: None,
            conversation_id: None,
        }],
        goals: vec![MoveGoal {
            id: "goal-watch".into(),
            input: MoveGoalInput {
                title: "Surveiller signal Dot".into(),
                instruction: "Surveille signal.txt et signale chaque changement.".into(),
                project_id: None,
                enabled: true,
            },
            created_at: Utc::now().to_rfc3339(),
        }],
        recent_moves: vec![],
        fingerprint: "fp".into(),
    };
    let mut discovery = inference::parse(
        &json!({
            "moves":[{
                "title":"Signaler le nouveau contenu",
                "summary":"Le fichier contient DOT_ROUND2 ancien",
                "whyNow":"changement",
                "kind":"follow_up",
                "priority":"normal",
                "confidence":1.0,
                "actionPrompt":"Dire DOT_ROUND2",
                "sourceIds":["file:signal"],
                "goalId":"goal-watch"
            }],
            "revisitMinutes":30
        })
        .to_string(),
    )
    .unwrap();
    inference::ensure_watched_file_follow_ups(&mut discovery, &snapshot, true);
    assert_eq!(discovery.moves.len(), 1);
    assert!(
        discovery.moves[0].summary.contains("un nouveau contenu")
            || discovery.moves[0].summary.contains("J’ai remarqué"),
        "expected humanized file update, got: {}",
        discovery.moves[0].summary
    );
    assert!(!discovery.moves[0].summary.contains("DOT_EXACT_NOW"));
    assert!(!discovery.moves[0].summary.contains("DOT_ROUND2"));
}

#[test]
fn idle_presence_nudges_unanswered_suggestions_after_two_hours() {
    let d = db();
    let s = enable(&d);
    let a = chat::ensure_primary(&d).unwrap();
    MovesService::save_goal(
        &d,
        None,
        MoveGoalInput {
            title: "Veille".into(),
            instruction: "Surveille signal.txt".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    let old = (Utc::now() - Duration::hours(5)).to_rfc3339();
    let mid = "move-idle-nudge";
    let payload = json!({
        "id": mid,
        "title": "Changement détecté — signal.txt",
        "summary": "Le fichier surveillé a changé. Le délai de réponse passe du 12 au 15 février",
        "whyNow": "source changed",
        "kind": "follow_up",
        "priority": "normal",
        "confidence": 0.95,
        "actionPrompt": "Informe l’utilisateur",
        "executionMode": null,
        "ownerAgentId": "primary",
        "sourceQuote": null,
        "goalId": null,
        "projectId": null,
        "sources": [],
        "state": "suggested",
        "feedback": null,
        "snoozedUntil": null,
        "conversationId": null,
        "taskId": null,
        "result": null,
        "error": null,
        "createdAt": old,
        "updatedAt": old
    });
    d.connection()
        .execute(
            "INSERT INTO moves(id,dedupe_key,payload,state,created_at,updated_at) VALUES(?1,?1,?2,'suggested',?3,?3)",
            params![mid, payload.to_string(), old],
        )
        .unwrap();
    d.connection()
        .execute(
            "INSERT INTO moves_deliveries(id,conversation_id,move_id,message_id,created_at) VALUES(?1,?2,?3,?4,?5)",
            params![
                format!("{mid}:suggested:primary:"),
                a.conversation_id,
                mid,
                "msg-first",
                old
            ],
        )
        .unwrap();
    d.connection()
        .execute(
            "INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES('msg-first',?1,'assistant','suggestion',?2)",
            params![a.conversation_id, old],
        )
        .unwrap();
    let now = Utc::now();
    assert_eq!(
        chat::idle_presence(&d, now).unwrap(),
        vec![a.conversation_id.clone()]
    );
    assert!(chat::idle_presence(&d, now + Duration::minutes(1))
        .unwrap()
        .is_empty());
    let _ = s;
}

#[test]
fn idle_presence_stays_silent_when_only_file_watch_and_nothing_useful() {
    let d = db();
    let mut s = enable(&d);
    s.include_integrations = false;
    s.include_projects = false;
    MovesService::save_settings(&d, s).unwrap();
    let a = chat::ensure_primary(&d).unwrap();
    MovesService::save_goal(
        &d,
        None,
        MoveGoalInput {
            title: "Veille".into(),
            instruction: "Surveille signal.txt".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    let old = (Utc::now() - Duration::hours(5)).to_rfc3339();
    d.connection()
        .execute(
            "UPDATE messages SET created_at=?1 WHERE conversation_id=?2",
            params![old, a.conversation_id],
        )
        .unwrap();
    // File watch alone, no projects/MCP/approvals → silence beats a cheap heartbeat.
    assert!(
        chat::idle_presence(&d, Utc::now()).unwrap().is_empty(),
        "must not emit empty « rien de nouveau / je reste actif » digests"
    );
}

#[test]
fn idle_presence_stays_silent_instead_of_mcp_setup_nag_when_only_file_watch() {
    let d = db();
    enable(&d);
    let a = chat::ensure_primary(&d).unwrap();
    MovesService::save_goal(
        &d,
        None,
        MoveGoalInput {
            title: "Veille".into(),
            instruction: "Surveille signal.txt".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    let old = (Utc::now() - Duration::hours(5)).to_rfc3339();
    d.connection()
        .execute(
            "UPDATE messages SET created_at=?1 WHERE conversation_id=?2",
            params![old, a.conversation_id],
        )
        .unwrap();
    // No projects / approvals / history tip → silence beats MCP setup nagware.
    assert!(
        chat::idle_presence(&d, Utc::now()).unwrap().is_empty(),
        "must not lecture about configuring MCP / Intégrations"
    );
}

#[test]
fn idle_presence_stays_silent_when_projects_have_no_new_information() {
    let d = db();
    enable(&d);
    let a = chat::ensure_primary(&d).unwrap();
    MovesService::save_goal(
        &d,
        None,
        MoveGoalInput {
            title: "Veille".into(),
            instruction: "Surveille signal.txt".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    let now_stamp = Utc::now().to_rfc3339();
    // Meta Dot scaffolding must be ignored…
    d.connection()
        .execute(
            "INSERT INTO projects(id,name,objective,archived,created_at,updated_at) VALUES('proj-meta','Bob level 3','Préparer la démo Dot : suggestions ambiantes',0,?1,?1)",
            [&now_stamp],
        )
        .unwrap();
    // …in favor of a real user project.
    d.connection()
        .execute(
            "INSERT INTO projects(id,name,objective,archived,created_at,updated_at) VALUES('proj-real','Dossier déménagement','Visite samedi + checklist cartons',0,?1,?1)",
            [&now_stamp],
        )
        .unwrap();
    d.connection()
        .execute(
            "INSERT INTO mcp_servers(id,name,transport,command_or_url,enabled,status,created_at,updated_at) VALUES('mcp-github','github','stdio','npx',0,'configured',?1,?1)",
            [&now_stamp],
        )
        .unwrap();
    let old = (Utc::now() - Duration::hours(5)).to_rfc3339();
    d.connection()
        .execute(
            "UPDATE messages SET created_at=?1 WHERE conversation_id=?2",
            params![old, a.conversation_id],
        )
        .unwrap();
    assert!(chat::idle_presence(&d,Utc::now()).unwrap().is_empty(),"a project name alone is not an insight");
}

#[test]
fn idle_presence_stays_silent_when_only_dot_meta_project_exists() {
    let d = db();
    enable(&d);
    let a = chat::ensure_primary(&d).unwrap();
    let now_stamp = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO projects(id,name,objective,archived,created_at,updated_at) VALUES('proj-meta','Bob level 3','Préparer la démo Dot : suggestions ambiantes, maze de veilles',0,?1,?1)",
            [&now_stamp],
        )
        .unwrap();
    let old = (Utc::now() - Duration::hours(5)).to_rfc3339();
    d.connection()
        .execute(
            "UPDATE messages SET created_at=?1 WHERE conversation_id=?2",
            params![old, a.conversation_id],
        )
        .unwrap();
    assert!(
        chat::idle_presence(&d, Utc::now()).unwrap().is_empty(),
        "Dot meta projects must yield silence, not a tip"
    );
}

#[test]
fn compose_idle_insight_never_leaks_absolute_paths() {
    let d = db();
    let s = enable(&d);
    let _ = job(&d, true);
    let body = chat::compose_idle_insight(&d, &s, true, 2)
        .unwrap()
        .expect("pending approval should yield an insight");
    assert!(body.contains("accord") || body.contains("Accord") || body.contains("décision"));
    assert!(!body.contains("/Users/") && !body.contains("/tmp/") && !body.contains('`'));
}

#[test]
fn default_activity_fallback_skips_mcp_setup_nags_and_prefers_projects() {
    let file_and_empty_mcp = ContextSnapshot {
        sources: vec![
            MoveSource {
                id: "file:signal".into(),
                kind: "file".into(),
                title: "signal.txt".into(),
                detail: "Observed file: /tmp/signal.txt\nold".into(),
                project_id: None,
                conversation_id: None,
            },
            MoveSource {
                id: "mcp:github".into(),
                kind: "mcp".into(),
                title: "MCP · github".into(),
                detail: "MCP connector « github ». State: disabled. Config status: configured.".into(),
                project_id: None,
                conversation_id: None,
            },
        ],
        goals: vec![],
        recent_moves: vec![],
        fingerprint: "fp".into(),
    };
    // Disabled/empty MCP must not become « configure Integrations » nagware.
    let quiet = inference::fallback_default_activity_tips(&file_and_empty_mcp);
    assert!(
        quiet.iter().all(|t| !t.source_ids.iter().any(|id| id.starts_with("mcp:"))),
        "MCP setup tips banned: {quiet:?}"
    );

    let meta_only = ContextSnapshot {
        sources: vec![MoveSource {
            id: "project:meta".into(),
            kind: "project".into(),
            title: "Bob level 3".into(),
            detail: "Préparer la démo Dot : suggestions ambiantes".into(),
            project_id: Some("meta".into()),
            conversation_id: None,
        }],
        goals: vec![],
        recent_moves: vec![],
        fingerprint: "fp-meta".into(),
    };
    assert!(
        inference::fallback_default_activity_tips(&meta_only).is_empty(),
        "Dot meta projects must not become tips"
    );

    let with_project = ContextSnapshot {
        sources: vec![
            MoveSource {
                id: "file:signal".into(),
                kind: "file".into(),
                title: "signal.txt".into(),
                detail: "Observed file: /tmp/signal.txt\nold".into(),
                project_id: None,
                conversation_id: None,
            },
            MoveSource {
                id: "project:p1".into(),
                kind: "project".into(),
                title: "Dossier déménagement".into(),
                detail: "Visite samedi".into(),
                project_id: Some("p1".into()),
                conversation_id: None,
            },
        ],
        goals: vec![],
        recent_moves: vec![],
        fingerprint: "fp2".into(),
    };
    let tips = inference::fallback_default_activity_tips(&with_project);
    assert_eq!(tips.len(), 1);
    assert!(tips[0].source_ids.contains(&"project:p1".into()));
    assert!(tips[0].summary.contains("Petit point"));
    assert!(!tips[0].summary.contains("/tmp/"));
    assert!(!tips[0].summary.to_ascii_lowercase().contains("mcp"));
    assert!(!tips[0].summary.to_ascii_lowercase().contains("ambiantes"));
    let mut discovery = inference::parse(r#"{"moves":[],"revisitMinutes":45}"#).unwrap();
    inference::ensure_default_activity_tips(&mut discovery, &with_project);
    assert_eq!(discovery.moves.len(), 1);
    assert_eq!(discovery.moves[0].source_ids[0], "project:p1");
}

#[test]
fn watched_file_fallback_titles_avoid_absolute_paths() {
    let snapshot = ContextSnapshot {
        sources: vec![MoveSource {
            id: "file:signal".into(),
            kind: "file".into(),
            title: "/Users/anis/Documents/ChatGPT/Bob Work/dots-parity-20261215/watch-noproj/signal.txt"
                .into(),
            detail: "Observed file: /Users/anis/Documents/ChatGPT/Bob Work/dots-parity-20261215/watch-noproj/signal.txt\nNEW_BODY".into(),
            project_id: None,
            conversation_id: None,
        }],
        goals: vec![MoveGoal {
            id: "g1".into(),
            input: MoveGoalInput {
                title: "Veille".into(),
                instruction: "Surveille signal.txt".into(),
                project_id: None,
                enabled: true,
            },
            created_at: Utc::now().to_rfc3339(),
        }],
        recent_moves: vec![],
        fingerprint: "fp".into(),
    };
    let proposals = inference::fallback_watched_file_updates(&snapshot, true);
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].title, "Mise à jour — signal.txt");
    assert!(!proposals[0].summary.contains("/Users/"));
    assert!(!proposals[0].action_prompt.contains("/Users/"));
}

#[test]
fn disabled_proactivity_blocks_discovery_claims_and_idle_presence() {
    let d = db();
    let mut s = enable(&d);
    chat::ensure_primary(&d).unwrap();
    MovesService::save_goal(
        &d,
        None,
        MoveGoalInput {
            title: "Veille".into(),
            instruction: "Surveille signal.txt".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    let snapshot = context::collect(&d, &s).unwrap();
    assert!(!snapshot.sources.is_empty());
    s.enabled = false;
    s = MovesService::save_settings(&d, s).unwrap();
    let snapshot = context::collect(&d, &s).unwrap();
    assert!(context::claim_evaluation(&d, &s, &snapshot, true, "manual")
        .unwrap()
        .is_none());
    assert!(chat::idle_presence(&d, Utc::now()).unwrap().is_empty());
    s.enabled = true;
    s = MovesService::save_settings(&d, s).unwrap();
    assert!(context::claim_evaluation(&d, &s, &snapshot, true, "manual")
        .unwrap()
        .is_some());
}

#[test]
fn discovery_can_surface_mcp_integration_and_history_sources_when_enabled() {
    let d = db();
    let (a, mut s, _) = history_setup(&d);
    s.include_integrations = true;
    s = MovesService::save_settings(&d, s).unwrap();
    let servers = vec![crate::models::workspace::McpServer {
        name: "github".into(),
        transport: "stdio".into(),
        command_or_url: "npx".into(),
        args: vec![],
        enabled: false,
        builtin: false,
        status: "configured".into(),
        raw: json!({}),
        last_test: None,
    }];
    let mcp = integrations::mcp_sources(&servers);
    assert!(mcp.iter().any(|source| source.id == "mcp:github"));
    assert!(mcp[0].detail.contains("disabled"));
    // Empty MCP catalog must not invent a setup-bait mcp:catalog source.
    let empty = integrations::mcp_sources(&[]);
    assert!(empty.is_empty(), "no MCP → silence, not catalog nag evidence");
    let oauth = crate::services::integration_oauth::IntegrationOAuthService::new();
    let integrations = integrations::integration_sources(&oauth);
    // Unconnected OAuth catalog rows are omitted (setup bait).
    assert!(integrations.is_empty() || integrations.iter().all(|s| s.detail.contains("connected")));
    let ctx = context::collect(&d, &s).unwrap();
    assert!(ctx.sources.iter().any(|source| source.kind == "conversation_idea"));
    s.include_integrations = false;
    s.include_conversations = false;
    s = MovesService::save_settings(&d, s).unwrap();
    let quiet = context::collect(&d, &s).unwrap();
    assert!(!quiet.sources.iter().any(|source| source.kind == "integration"));
    assert!(!quiet
        .sources
        .iter()
        .any(|source| source.kind == "conversation_idea"));
    let _ = a;
}

#[test]
fn mcp_proposal_accepts_connector_evidence_when_proactivity_is_on() {
    let d = db();
    let mut s = enable(&d);
    s.include_integrations = true;
    s = MovesService::save_settings(&d, s).unwrap();
    let a = chat::ensure_primary(&d).unwrap();
    let goal = MovesService::save_goal(
        &d,
        None,
        MoveGoalInput {
            title: "Outillage".into(),
            instruction: "Proposer des améliorations utiles sur les connecteurs MCP".into(),
            project_id: None,
            enabled: true,
        },
    )
    .unwrap();
    d.connection()
        .execute(
            "UPDATE move_goals SET agent_id=?2 WHERE id=?1",
            params![goal.id, a.id],
        )
        .unwrap();
    let mut snapshot = context::collect(&d, &s).unwrap();
    snapshot.sources.push(MoveSource {
        id: "mcp:demo".into(),
        kind: "mcp".into(),
        title: "MCP · demo".into(),
        detail: "MCP connector « demo ». Transport: stdio. State: disabled. Built-in: false. Config status: configured.".into(),
        project_id: None,
        conversation_id: None,
    });
    // Setup nag (« réactiver / configure in Intégrations ») must be rejected.
    let nag = inference::parse(
        &json!({
            "moves":[{
                "title":"Réactiver le connecteur demo",
                "summary":"Le connecteur MCP demo est configuré mais désactivé. Veux-tu que je l’active ?",
                "whyNow":"Setup nag.",
                "kind":"follow_up",
                "priority":"normal",
                "confidence":0.92,
                "actionPrompt":"Expliquer comment réactiver le connecteur MCP demo dans Intégrations.",
                "sourceIds":["mcp:demo"],
                "goalId": goal.id,
                "sourceQuote":null
            }],
            "revisitMinutes":60
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, nag).unwrap(),
        0,
        "MCP setup nags must not become tips"
    );
    // Concrete next step that merely cites an existing connector as evidence is OK.
    let useful = inference::parse(
        &json!({
            "moves":[{
                "title":"Lister les PRs ouvertes du dépôt suivi",
                "summary":"Je peux m’appuyer sur le connecteur déjà présent pour te sortir 1–2 PRs prioritaires du projet en cours.",
                "whyNow":"Responsabilité outillage + projet actif.",
                "kind":"research",
                "priority":"normal",
                "confidence":0.92,
                "actionPrompt":"En lecture seule, propose 1–2 prochaines actions concrètes sur le dépôt suivi sans demander de secrets.",
                "sourceIds":["mcp:demo", format!("goal:{}", goal.id)],
                "goalId": goal.id,
                "sourceQuote":null
            }],
            "revisitMinutes":60
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, useful).unwrap(),
        1
    );
}

#[test]
fn enabling_proactivity_delivers_confide_sources_onboarding() {
    let d = db();
    let before = chat::ensure_primary(&d).unwrap();
    assert!(!MovesService::settings(&d).unwrap().enabled);
    MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            quiet_hours_enabled: false,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let body: String = d
        .connection()
        .query_row(
            "SELECT content FROM messages WHERE conversation_id=?1 AND author='assistant' ORDER BY created_at DESC LIMIT 1",
            [&before.conversation_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        (body.contains("avant même") || body.contains("historique"))
            && body.contains("MCP")
            && (body.contains("intégrations") || body.contains("projets"))
            && (body.contains("offres") || body.contains("client final") || body.contains("architecte"))
            && body.contains("sans te faire activer chaque veille")
            && !body.contains("sans spam")
            && !body.contains("scans silencieux")
            && !body.contains("cloud always-on"),
        "expected Dot-style onboarding grounded in ambient history / integrations: {body}"
    );
    let tel = MovesService::telemetry_today(&d).unwrap();
    assert!(
        tel.digests >= 1,
        "onboarding should record a digest in moves_telemetry: {tel:?}"
    );
}

#[test]
fn enabling_proactivity_applies_ambient_source_defaults() {
    let d = db();
    // Simulate a stale paused profile that had sources off.
    MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: false,
            include_conversations: false,
            project_ideas_enabled: false,
            include_integrations: false,
            include_projects: false,
            include_tasks: false,
            quiet_hours_enabled: false,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            include_conversations: false,
            project_ideas_enabled: false,
            include_integrations: false,
            include_projects: false,
            include_tasks: false,
            quiet_hours_enabled: false,
            revision: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(s.enabled);
    assert!(s.include_conversations && s.project_ideas_enabled);
    assert!(s.include_integrations && s.include_projects && s.include_tasks);
}

#[test]
fn soft_enables_job_watch_from_career_history_when_proactivity_turns_on() {
    let d = db();
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES('career-chat','Recherche emploi',?1)",
            [&now],
        )
        .unwrap();
    d.connection()
        .execute(
            "INSERT INTO messages(id,conversation_id,author,content,created_at,send_state) VALUES('m1','career-chat','user','Je cherche un poste d’architecte solution client final en Île-de-France, pas d’ESN',?1,'sent')",
            [&now],
        )
        .unwrap();
    assert!(!MovesService::settings(&d).unwrap().job_watch_enabled);
    MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            quiet_hours_enabled: false,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let s = MovesService::settings(&d).unwrap();
    assert!(s.enabled && s.job_watch_enabled, "career history should soft-enable job watch: {s:?}");
    assert!(
        job_watch::find_job_watch_goal(&MovesService::goals(&d).unwrap()).is_some(),
        "soft enable must create the standing goal"
    );
}

#[test]
fn soft_job_watch_respects_prior_pause_and_does_not_reenable() {
    let d = db();
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES('career-chat','Recherche emploi',?1)",
            [&now],
        )
        .unwrap();
    d.connection()
        .execute(
            "INSERT INTO messages(id,conversation_id,author,content,created_at,send_state) VALUES('m1','career-chat','user','architecte cloud client final remote Île-de-France',?1,'sent')",
            [&now],
        )
        .unwrap();
    // Prior paused job-watch goal — soft enable must not fight the user.
    MovesService::save_goal(
        &d,
        None,
        MoveGoalInput {
            title: job_watch::DEFAULT_GOAL_TITLE.into(),
            instruction: job_watch::JobWatchCriteria::default().default_instruction(),
            project_id: None,
            enabled: false,
        },
    )
    .unwrap();
    // Enable master without job watch (paused goal already exists → no soft re-enable).
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            job_watch_enabled: false,
            quiet_hours_enabled: false,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(s.enabled && !s.job_watch_enabled);
    assert!(!chat::maybe_soft_enable_job_watch_from_history(&d).unwrap());
    assert!(!MovesService::settings(&d).unwrap().job_watch_enabled);
}

#[test]
fn soft_tip_daily_budget_blocks_spam_and_records_telemetry() {
    let d = db();
    // Soft tips are MCP/project-only evidence without an attached goal source.
    let mut s = enable(&d);
    s.tip_daily_limit = 1;
    s.include_integrations = true;
    s = MovesService::save_settings(&d, s).unwrap();
    let mut snapshot = context::collect(&d, &s).unwrap();
    snapshot.goals.clear();
    snapshot.sources.retain(|source| source.kind != "goal");
    snapshot.sources.push(MoveSource {
        id: "mcp:demo".into(),
        kind: "mcp".into(),
        title: "MCP · demo".into(),
        detail: "MCP connector demo configured.".into(),
        project_id: None,
        conversation_id: None,
    });
    let discovery = |title: &str| {
        inference::parse(
            &json!({
                "moves":[{
                    "title": title,
                    "summary":"Connecteur MCP utile.",
                    "whyNow":"Budget tip.",
                    "kind":"follow_up",
                    "priority":"normal",
                    "confidence":0.92,
                    "actionPrompt":"Expliquer le connecteur.",
                    "sourceIds":["mcp:demo"],
                    "goalId":null,
                    "sourceQuote":null
                }],
                "revisitMinutes":60
            })
            .to_string(),
        )
        .unwrap()
    };
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, discovery("Tip A")).unwrap(),
        1
    );
    assert_eq!(MovesService::telemetry_today(&d).unwrap().tips, 1);
    // Same soft tip evidence should hit the 1/day budget.
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, discovery("Tip B")).unwrap(),
        0
    );
    assert_eq!(MovesService::telemetry_today(&d).unwrap().tips, 1);
}

#[test]
fn default_context_includes_projects_pending_approvals_without_signal_file() {
    let d = db();
    let s = enable(&d);
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p1','Alpha',?1,?1)",
            [&now],
        )
        .unwrap();
    let _ = job(&d, true);
    let ctx = context::collect(&d, &s).unwrap();
    assert!(
        ctx.sources.iter().any(|source| source.kind == "project"),
        "active projects must be default evidence"
    );
    assert!(
        ctx.sources
            .iter()
            .any(|source| source.kind == "pending_approval"),
        "pending approvals must be default evidence"
    );
    assert!(
        !ctx.sources
            .iter()
            .any(|source| source.title.contains("signal.txt")),
        "must not require signal.txt alone"
    );
}

#[test]
fn job_watch_settings_creates_goal_criteria_and_discovery_source() {
    let d = db();
    let before = chat::ensure_primary(&d).unwrap();
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            job_watch_enabled: true,
            quiet_hours_enabled: false,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(s.job_watch_enabled && s.enabled);
    assert_eq!(
        s.autonomy, "prepare",
        "enabling job watch must auto-prepare research (no confirm gate)"
    );
    let goals = MovesService::goals(&d).unwrap();
    let goal = job_watch::find_job_watch_goal(&goals).expect("job watch goal");
    assert!(goal.input.enabled);
    assert!(goal.input.instruction.contains("client final") || goal.input.instruction.contains("ESN"));
    let ctx = context::collect(&d, &s).unwrap();
    assert!(
        ctx.sources
            .iter()
            .any(|source| source.kind == "job_watch" && source.id == job_watch::SOURCE_ID),
        "job watch must appear as discovery evidence: {:?}",
        ctx.sources.iter().map(|s| (&s.kind, &s.id)).collect::<Vec<_>>()
    );
    let note: String = d
        .connection()
        .query_row(
            "SELECT content FROM moves_notes WHERE id=?1 AND agent_id=?2",
            params![job_watch::CRITERIA_NOTE_ID, before.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(note.contains("Client final") || note.contains("client final") || note.contains("Rôles"));
}

#[test]
fn job_watch_chat_set_goal_marks_preference_and_tips_format() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({
            "action":"set_goal",
            "title":"Veille offres — client final",
            "instruction":"Surveille des offres architecte cloud / tech lead en Île-de-France chez des clients finaux (pas d’ESN), 100% remote en plus, package ~85k si déjà noté."
        }),
    )
    .unwrap();
    let s = MovesService::settings(&d).unwrap();
    assert!(s.job_watch_enabled);
    assert_eq!(s.autonomy, "prepare");
    let snapshot = context::collect(&d, &s).unwrap();
    let mut discovery = inference::parse(r#"{"moves":[],"revisitMinutes":45}"#).unwrap();
    inference::ensure_job_watch_tips(&mut discovery, &snapshot);
    assert_eq!(discovery.moves.len(), 1);
    assert!(
        discovery.moves[0]
            .source_ids
            .iter()
            .any(|id| id == job_watch::SOURCE_ID)
    );
    assert!(discovery.moves[0]
        .action_prompt
        .contains("Tu veux que je prépare le CV / compare le package ?"));
    assert!(
        discovery.moves[0].action_prompt.contains("déjà autorisée")
            || discovery.moves[0].action_prompt.contains("ne demande pas de confirmer"),
        "actionPrompt must forbid inventing a confirm-to-search gate: {}",
        discovery.moves[0].action_prompt
    );
    assert!(
        !discovery.moves[0].summary.to_lowercase().contains("si tu veux")
            && !discovery.moves[0].summary.contains("confirme"),
        "active watch tip must not re-offer enabling / confirm: {}",
        discovery.moves[0].summary
    );
    assert!(discovery.moves[0].action_prompt.contains("ESN") || discovery.moves[0].summary.contains("ESN"));
    assert!(discovery.moves[0].confidence >= 0.9);
    // Insert as soft tip under tip budget.
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, discovery).unwrap(),
        1
    );
}

#[test]
fn dismissed_goal_linked_nag_does_not_block_job_watch_tip() {
    // Regression: github / Bob-level tips wrongly carried goal:<job-watch>.
    // evidence_ids used to fall back to that goal id and permanently silence
    // the standing watch after dismiss.
    let d = db();
    let _ = chat::ensure_primary(&d).unwrap();
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            job_watch_enabled: true,
            quiet_hours_enabled: false,
            tip_daily_limit: 4,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let goal = job_watch::find_job_watch_goal(&MovesService::goals(&d).unwrap())
        .expect("job watch goal soft-enabled")
        .clone();
    let now = Utc::now().to_rfc3339();
    let nag = Move {
        evidence_keys: vec![],
        scope_label: None,
        id: "nag-github".into(),
        title: "Intégration — github".into(),
        summary: "Veux-tu que je te guide pour la brancher ?".into(),
        why_now: "legacy nag".into(),
        kind: "research".into(),
        priority: "normal".into(),
        confidence: 0.8,
        action_prompt: "Guide github setup.".into(),
        execution_mode: None,
        owner_agent_id: Some("primary".into()),
        source_quote: None,
        goal_id: Some(goal.id.clone()),
        project_id: None,
        sources: vec![
            MoveSource {
                id: "integration:github".into(),
                kind: "integration".into(),
                title: "github".into(),
                detail: "available_not_connected".into(),
                project_id: None,
                conversation_id: None,
            },
            MoveSource {
                id: format!("goal:{}", goal.id),
                kind: "goal".into(),
                title: goal.input.title.clone(),
                detail: goal.input.instruction.clone(),
                project_id: None,
                conversation_id: None,
            },
        ],
        state: "dismissed".into(),
        feedback: Some("not_relevant".into()),
        snoozed_until: None,
        conversation_id: None,
        task_id: None,
        result: None,
        error: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    d.connection()
        .execute(
            "INSERT INTO moves(id,dedupe_key,payload,state,feedback,created_at,updated_at) VALUES(?1,'legacy-nag',?2,'dismissed','not_relevant',?3,?3)",
            params![nag.id, serde_json::to_string(&nag).unwrap(), now],
        )
        .unwrap();

    let snapshot = context::collect(&d, &s).unwrap();
    let mut discovery = inference::parse(r#"{"moves":[],"revisitMinutes":30}"#).unwrap();
    inference::ensure_job_watch_tips(&mut discovery, &snapshot);
    assert_eq!(discovery.moves.len(), 1);
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, discovery).unwrap(),
        1,
        "job watch must insert despite dismissed goal-linked nag"
    );
}

#[test]
fn banned_model_proposals_are_dropped_so_job_watch_fallback_can_run() {
    let d = db();
    let _ = chat::ensure_primary(&d).unwrap();
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            job_watch_enabled: true,
            quiet_hours_enabled: false,
            tip_daily_limit: 4,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let snapshot = context::collect(&d, &s).unwrap();
    let mut discovery = inference::parse(
        r#"{"moves":[{"title":"Projet — Bob level 3","summary":"Préparer la démo Dot : suggestions ambiantes","whyNow":"meta","kind":"research","priority":"normal","confidence":0.9,"actionPrompt":"Suite Bob level 3","sourceIds":["goal:x"]}],"revisitMinutes":30}"#,
    )
    .unwrap();
    // Attach a real goal id so retain logic is realistic.
    if let Some(goal) = job_watch::find_job_watch_goal(&snapshot.goals) {
        discovery.moves[0].source_ids = vec![format!("goal:{}", goal.id)];
    }
    inference::drop_banned_discovery_proposals(&mut discovery);
    assert!(
        discovery.moves.is_empty(),
        "Bob-level meta must be stripped before fallbacks"
    );
    inference::ensure_job_watch_tips(&mut discovery, &snapshot);
    assert_eq!(
        discovery.moves.len(),
        1,
        "job watch fallback must run after banned model output is dropped"
    );
}

#[test]
fn job_watch_fallback_still_runs_when_other_non_file_tips_exist() {
    let d = db();
    let _ = chat::ensure_primary(&d).unwrap();
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            job_watch_enabled: true,
            quiet_hours_enabled: false,
            tip_daily_limit: 4,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let snapshot = context::collect(&d, &s).unwrap();
    let idea_id = snapshot
        .sources
        .iter()
        .find(|s| s.kind == "conversation_idea")
        .map(|s| s.id.clone())
        .unwrap_or_else(|| "history:synthetic".into());
    let mut discovery = inference::parse(&format!(
        r#"{{"moves":[{{"title":"Piste historique","summary":"Une suite possible","whyNow":"history","kind":"idea","priority":"normal","confidence":0.82,"actionPrompt":"Évalue la piste","sourceIds":["{idea_id}"]}}],"revisitMinutes":30}}"#
    ))
    .unwrap();
    assert_eq!(discovery.moves.len(), 1);
    inference::ensure_job_watch_tips(&mut discovery, &snapshot);
    assert!(
        discovery
            .moves
            .iter()
            .any(|m| m.source_ids.iter().any(|id| id == job_watch::SOURCE_ID)),
        "job watch must append even when another non-file tip is already present: {:?}",
        discovery
            .moves
            .iter()
            .map(|m| &m.title)
            .collect::<Vec<_>>()
    );
}

#[test]
fn enabled_job_watch_publishes_no_confirm_gate_and_auto_claims() {
    let d = db();
    let agent = chat::ensure_primary(&d).unwrap();
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            job_watch_enabled: true,
            quiet_hours_enabled: false,
            tip_daily_limit: 4,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let snapshot = context::collect(&d, &s).unwrap();
    let mut discovery = inference::parse(r#"{"moves":[],"revisitMinutes":30}"#).unwrap();
    inference::ensure_job_watch_tips(&mut discovery, &snapshot);
    assert_eq!(discovery.moves.len(), 1);
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &s, discovery).unwrap(),
        1
    );
    let item = MovesService::list(&d).unwrap().remove(0);
    assert!(job_watch::sources_include_job_watch(&item.sources));
    // Suggested job-watch must not surface as « confirme pour lancer »
    // (onboarding may already have spoken when proactivity was first enabled).
    assert!(
        chat::publish(&d).unwrap().is_empty(),
        "enabled job watch must not deliver a confirmation-only tip"
    );
    let confirmish: i64 = d
        .connection()
        .query_row(
            "SELECT count(*) FROM messages WHERE conversation_id=?1 AND author='assistant' AND (
                instr(lower(content), 'dès que vous confirmez')>0
                OR instr(content, 'lance une recherche')>0
                OR instr(content, 'tu veux que je m’en occupe')>0
             )",
            [&agent.conversation_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(confirmish, 0, "no confirm-to-search assistant message");
    // Even if autonomy were still « suggest », opted-in job watch may auto-claim.
    let mut suggest_only = MovesService::settings(&d).unwrap();
    suggest_only.autonomy = "suggest".into();
    d.connection()
        .execute(
            "INSERT INTO moves_settings(id,config) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET config=excluded.config",
            [serde_json::to_string(&suggest_only).unwrap()],
        )
        .unwrap();
    assert!(
        claim_move(&d, &item.id, true).is_ok(),
        "job watch research must auto-start without user confirm"
    );
    let started = MovesService::get(&d, &item.id).unwrap();
    assert_eq!(started.state, "starting");
    // Completed research outcome is what the user should see (offers or honest empty).
    d.connection()
        .execute(
            "UPDATE moves SET state='completed',result=?2,updated_at=?3 WHERE id=?1",
            params![
                item.id,
                "Je n’ai pas trouvé d’offre fiable côté client final pour l’instant (ESN / SSII exclus). Tu veux que je relance la veille plus tard, ou qu’on assouplisse un critère ?",
                Utc::now().to_rfc3339()
            ],
        )
        .unwrap();
    assert!(chat::publish(&d).unwrap().is_empty(), "an unsolicited empty lookup must stay silent");

}

#[test]
fn compose_idle_insight_skips_job_watch_confirm_when_watch_enabled() {
    let d = db();
    let s = MovesService::save_settings(
        &d,
        MovesSettings {
            enabled: true,
            job_watch_enabled: true,
            include_projects: false,
            include_integrations: false,
            quiet_hours_enabled: false,
            revision: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let body = chat::compose_idle_insight(&d, &s, true, 2).unwrap();
    assert!(
        body.is_none(),
        "idle insight must not ask to confirm launching an already-enabled job watch: {body:?}"
    );
}

#[test]
fn job_watch_fallback_rejects_esn_in_criteria_helpers() {
    let c = job_watch::JobWatchCriteria::default();
    let esn = job_watch::JobOfferCandidate {
        title: "Architecte Cloud".into(),
        employer: "Capgemini".into(),
        why_fit: "x".into(),
        remote_note: Some("100% remote".into()),
        link: None,
        location: Some("Paris".into()),
        blurb: "mission ESN".into(),
    };
    let client = job_watch::JobOfferCandidate {
        title: "Architecte Cloud".into(),
        employer: "Veolia".into(),
        why_fit: "Produit interne".into(),
        remote_note: Some("100 % remote".into()),
        link: Some("https://example.com".into()),
        location: Some("Île-de-France".into()),
        blurb: "CDI client final".into(),
    };
    assert!(!job_watch::accepts_offer(&c, &esn));
    assert!(job_watch::accepts_offer(&c, &client));
    let text = job_watch::format_offers_suggestion(&[client], true);
    assert!(text.contains("Veolia"));
    assert!(text.contains("Tu veux que je prépare le CV / compare le package ?"));
}

#[test]
fn low_confidence_career_idea_becomes_the_authorized_read_only_lookup() {
    let d=db();
    let s=MovesService::save_settings(&d,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,tip_daily_limit:4,..Default::default()}).unwrap();
    let snapshot=context::collect(&d,&s).unwrap();
    let goal=job_watch::find_job_watch_goal(&snapshot.goals).unwrap();
    let mut discovery=inference::parse(&json!({"moves":[{"title":"Veille offres — client final","summary":"Confirme pour chercher","whyNow":"Veille","kind":"research","priority":"normal","confidence":0.7,"actionPrompt":"Prépare le CV","sourceIds":[job_watch::SOURCE_ID],"goalId":goal.id}],"revisitMinutes":60}).to_string()).unwrap();
    inference::ensure_job_watch_tips(&mut discovery,&snapshot);
    assert_eq!(discovery.moves.len(),1);
    assert!(discovery.moves[0].confidence>=0.9);
    assert!(discovery.moves[0].action_prompt.contains("web_search"));
    assert!(!discovery.moves[0].action_prompt.starts_with("Prépare le CV"));
    MovesService::insert_proposals(&d,&snapshot,&s,discovery).unwrap();
    let id=MovesService::list(&d).unwrap()[0].id.clone();
    d.connection().execute("UPDATE moves SET payload=json_set(payload,'$.confidence',0.7,'$.actionPrompt','Confirme pour chercher') WHERE id=?1",[&id]).unwrap();
    assert_eq!(job_watch::pending_research(&d).unwrap(),Some(id.clone()));
    assert!(claim_move(&d,&id,true).is_ok());
    assert!(job_watch::pending_research(&d).unwrap().is_none());
}

#[test]
fn a_busy_source_history_cannot_evict_the_opted_in_career_watch() {
    let d=db();
    let s=MovesService::save_settings(&d,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,tip_daily_limit:4,..Default::default()}).unwrap();
    let now=Utc::now().to_rfc3339();
    for i in 0..20 {
        d.connection().execute("INSERT INTO tasks(id,objective,state,summary,created_at,updated_at) VALUES(?1,?2,'completed',?3,?4,?4)",params![format!("commercial-work-{i}"),format!("Compte rendu du partenariat {i}"),"Décisions commerciales à relire pour le partenariat. ".repeat(40),now]).unwrap();
    }
    let snapshot=context::collect(&d,&s).unwrap();
    assert!(snapshot.sources.iter().any(|source|source.id==job_watch::SOURCE_ID));
    let mut discovery=inference::parse(r#"{"moves":[],"revisitMinutes":60}"#).unwrap();
    inference::ensure_job_watch_tips(&mut discovery,&snapshot);
    assert_eq!(MovesService::insert_proposals(&d,&snapshot,&s,discovery).unwrap(),1);
    assert!(job_watch::pending_research(&d).unwrap().is_some());
}

#[test]
fn career_watch_rechecks_after_eight_hours_without_repeating_each_scan() {
    let d=db();
    let s=MovesService::save_settings(&d,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,tip_daily_limit:4,..Default::default()}).unwrap();
    let snap=context::collect(&d,&s).unwrap();
    let mut first=inference::parse(r#"{"moves":[],"revisitMinutes":60}"#).unwrap();
    inference::ensure_job_watch_tips(&mut first,&snap);
    MovesService::insert_proposals(&d,&snap,&s,first).unwrap();
    let mut old=MovesService::list(&d).unwrap().remove(0);
    let then=(Utc::now()-chrono::Duration::hours(9)).to_rfc3339();
    old.state="completed".into();old.created_at=then.clone();old.updated_at=then.clone();old.evidence_keys.clear();
    for source in &mut old.sources {if source.id==job_watch::SOURCE_ID {source.detail=format!("{}\nRecheck slot: older",source.detail.lines().next().unwrap());}}
    d.connection().execute("UPDATE moves SET state='completed',payload=?2,dedupe_key='older-career-slot',created_at=?3,updated_at=?3 WHERE id=?1",params![old.id,serde_json::to_string(&old).unwrap(),then]).unwrap();
    let snap=context::collect(&d,&s).unwrap();
    let source=snap.sources.iter().find(|s|s.id==job_watch::SOURCE_ID).unwrap();
    assert!(!job_watch::lookup_due(&d,old.goal_id.as_deref().unwrap(),source,Utc::now()-chrono::Duration::hours(2)).unwrap());
    assert!(job_watch::lookup_due(&d,old.goal_id.as_deref().unwrap(),source,Utc::now()).unwrap());
    let mut next=inference::parse(r#"{"moves":[],"revisitMinutes":60}"#).unwrap();
    inference::ensure_job_watch_tips(&mut next,&snap);
    assert_eq!(next.moves.len(),1);
    assert_eq!(MovesService::insert_proposals(&d,&snap,&s,next).unwrap(),1);
    let snap=context::collect(&d,&s).unwrap();
    let mut repeated=inference::parse(r#"{"moves":[],"revisitMinutes":60}"#).unwrap();
    inference::ensure_job_watch_tips(&mut repeated,&snap);
    assert!(repeated.moves.is_empty());
}

#[test]
fn scheduled_career_lookup_does_not_need_another_general_discovery_call() {
    let d=db();
    let s=MovesService::save_settings(&d,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,daily_evaluation_limit:1,..Default::default()}).unwrap();
    let now=Utc::now().to_rfc3339();
    d.connection().execute("INSERT INTO move_evaluations(id,state,reason,fingerprint,revision,created_at) VALUES('spent-general-budget','quiet','context','previous',?1,?2)",params![s.revision,now]).unwrap();
    let snap=context::collect(&d,&s).unwrap();
    assert!(context::claim_evaluation(&d,&s,&snap,false,"context").unwrap().is_none());
    let id=job_watch::pending_research(&d).unwrap().unwrap();
    assert!(claim_move(&d,&id,true).is_ok());
    assert!(job_watch::pending_research(&d).unwrap().is_none());
    let limited=db();
    MovesService::save_settings(&limited,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,daily_move_limit:1,..Default::default()}).unwrap();
    let owner=chat::ensure_primary(&limited).unwrap();
    chat::manage(&limited,&owner.conversation_id,&json!({"action":"launch","title":"Travail confié","instruction":"Comparer deux documents en lecture seule.","mode":"ask"})).unwrap();
    assert!(job_watch::pending_research(&limited).unwrap().is_none(),"a scheduled lookup must still respect the daily work budget");
}

#[test]
fn background_career_failures_and_empty_recoveries_stay_silent() {
    let d=db();
    MovesService::save_settings(&d,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,tip_daily_limit:4,..Default::default()}).unwrap();
    let agent=chat::ensure_primary(&d).unwrap();
    let id=job_watch::pending_research(&d).unwrap().unwrap();
    let (_,cid)=claim_move(&d,&id,true).unwrap();
    let baseline:i64=d.connection().query_row("SELECT count(*) FROM messages WHERE conversation_id=?1 AND author='assistant'",[&agent.conversation_id],|r|r.get(0)).unwrap();
    let now=Utc::now();let old=(now-Duration::hours(2)).to_rfc3339();
    d.connection().execute("INSERT INTO tasks(id,objective,conversation_id,state,errors,created_at,updated_at) VALUES('old-career-failure','Recherche d’offres en CDI',?1,'failed','[\"Interruption du modèle\"]',?2,?2)",params![cid,old]).unwrap();
    d.connection().execute("UPDATE moves SET state='failed',task_id='old-career-failure',updated_at=?2 WHERE id=?1",params![id,old]).unwrap();
    assert!(attention::publish(&d,now).unwrap().is_empty());
    assert!(chat::publish(&d).unwrap().is_empty());
    let mut fresh=MovesService::get(&d,&id).unwrap();
    fresh.id="fresh-career-lookup".into();fresh.state="completed".into();fresh.task_id=Some("fresh-career-task".into());fresh.conversation_id=None;
    fresh.created_at=now.to_rfc3339();fresh.updated_at=now.to_rfc3339();fresh.result=Some("Aucune offre vérifiée pour le moment.".into());
    d.connection().execute("INSERT INTO tasks(id,objective,state,created_at,updated_at) VALUES('fresh-career-task','Recherche d’offres en CDI','completed',?1,?1)",[&fresh.created_at]).unwrap();
    d.connection().execute("INSERT INTO task_events(id,task_id,sequence,event_type,tool_name,content,created_at) VALUES('actual-search','fresh-career-task',1,'tool_finished','web_search','{\"ok\":true,\"results\":[]}',?1)",[&fresh.created_at]).unwrap();
    d.connection().execute("INSERT INTO moves(id,dedupe_key,payload,state,task_id,result,created_at,updated_at) VALUES(?1,'fresh-career-lookup',?2,'completed','fresh-career-task',?3,?4,?4)",params![fresh.id,serde_json::to_string(&fresh).unwrap(),fresh.result,fresh.created_at]).unwrap();
    assert!(attention::publish(&d,now+Duration::seconds(3)).unwrap().is_empty());
    assert!(chat::publish(&d).unwrap().is_empty());
    let messages:i64=d.connection().query_row("SELECT count(*) FROM messages WHERE conversation_id=?1 AND author='assistant'",[&agent.conversation_id],|r|r.get(0)).unwrap();
    assert_eq!(messages,baseline);
    assert_eq!(d.connection().query_row("SELECT state FROM tasks WHERE id='old-career-failure'",[],|r|r.get::<_,String>(0)).unwrap(),"failed");
    assert!(attention::publish(&d,now+Duration::minutes(5)).unwrap().is_empty());
}

#[test]
fn spontaneous_career_tip_requires_a_verified_page_and_does_not_repeat_its_link() {
    let d=db();
    let s=MovesService::save_settings(&d,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,tip_daily_limit:4,..Default::default()}).unwrap();
    let snap=context::collect(&d,&s).unwrap();
    let mut discovery=inference::parse(r#"{"moves":[],"revisitMinutes":60}"#).unwrap();
    inference::ensure_job_watch_tips(&mut discovery,&snap);
    MovesService::insert_proposals(&d,&snap,&s,discovery).unwrap();
    let mut item=MovesService::list(&d).unwrap().remove(0);
    item.result=Some("Architecte solutions — Entreprise Exemple, CDI à Paris.\nhttps://careers.example.test/jobs/42?utm_source=test".into());
    item.task_id=Some("career-test-task".into());
    assert!(job_watch::notification(&d,&item).unwrap().is_none());
    let now=Utc::now().to_rfc3339();
    d.connection().execute("INSERT INTO tasks(id,objective,state,created_at,updated_at) VALUES('career-test-task','Lecture seule','completed',?1,?1)",[&now]).unwrap();
    let body=json!({"ok":true,"url":"https://careers.example.test/jobs/42","content":"Architecte solutions. CDI à Paris. Employeur : Entreprise Exemple."});
    d.connection().execute("INSERT INTO task_events(id,task_id,sequence,event_type,tool_name,content,created_at) VALUES('career-fetch','career-test-task',1,'tool_finished','web_fetch',?1,?2)",params![body.to_string(),now]).unwrap();
    assert!(job_watch::notification(&d,&item).unwrap().is_some());
    let internship=json!({"ok":true,"url":"https://careers.example.test/jobs/42","content":"CDI Paris dans le menu.\n# Solution Architect\nStage à Londres."});
    d.connection().execute("UPDATE task_events SET content=?1 WHERE id='career-fetch'",[internship.to_string()]).unwrap();
    assert!(job_watch::notification(&d,&item).unwrap().is_none(),"portal navigation is not vacancy evidence");
    let filled=json!({"ok":true,"url":"https://careers.example.test/jobs/42","content":"# Architecte solutions\nCDI à Paris. Cette offre a été pourvue."});
    d.connection().execute("UPDATE task_events SET content=?1 WHERE id='career-fetch'",[filled.to_string()]).unwrap();
    assert!(job_watch::notification(&d,&item).unwrap().is_none(),"filled vacancies must never become unsolicited offers");
    let permanent=json!({"ok":true,"url":"https://careers.example.test/jobs/42","content":"Menu des stages à Londres.\n# Solution Architect\nContract type: Permanent Contract. City: Paris."});
    d.connection().execute("UPDATE task_events SET content=?1 WHERE id='career-fetch'",[permanent.to_string()]).unwrap();
    assert!(job_watch::notification(&d,&item).unwrap().is_some(),"an English permanent contract is a valid CDI");
    item.result=Some("Budget atteint, je conclus.\n\n**Offre 1 — Entreprise Exemple**\n- **Titre** : Architecte solutions\n- **Employeur** : Entreprise Exemple\n- **Contrat** : CDI\n- **Lieu** : Paris\n- Salaire publié : 70 000 €\n- **Télétravail jusqu’à 50 %**\n- **Lien vérifié** : https://careers.example.test/jobs/42 et https://unverified.example.test/aux\n\n**Offre 2 — Incomplète**\n- **Titre** : Solution Architect\n- **Employeur** : Autre entreprise\n- **Contrat**Île-de-France)\n- **Lieu** : Paris\n- **Lien** : https://unverified.example.test/job/99".into());
    let body=job_watch::notification(&d,&item).unwrap().unwrap();
    assert!(body.contains("Entreprise Exemple") && body.contains("CDI"));
    assert!(body.contains("Salaire : 70 000 €") && body.contains("Télétravail : jusqu’à 50 %"));
    assert!(!body.contains("unverified") && !body.contains("Incomplète") && !body.contains("Budget"));
    d.connection().execute("UPDATE moves SET state='completed',result=?2,task_id=?3 WHERE id=?1",params![item.id,item.result,item.task_id]).unwrap();
    assert!(!chat::publish(&d).unwrap().is_empty());
    item.id="later-career-research".into();
    item.result=Some("Architecte solutions — Entreprise Exemple, CDI à Paris.\nhttps://careers.example.test/jobs/42?utm_source=another".into());
    assert!(job_watch::notification(&d,&item).unwrap().is_none());
}

#[test]
fn map_geocode_and_telegram_smoke_blockers_are_not_tips() {
    for title in [
        "Utilise bob-work-map-tools map_route : itinéraire à pied Tour Eiffel → Louvre",
        "Géocode Tour Eiffel. Une phrase. Pas de sous-agent.",
        "Réponds juste : OK Telegram",
    ] {
        let snapshot = ContextSnapshot {
            sources: vec![MoveSource {
                id: format!("blocked_work:{title}"),
                kind: "blocked_work".into(),
                title: title.into(),
                detail: "État constaté : failed. Bob execution failed: Request aborted because model 'Qwen' is being unloaded [{".into(),
                project_id: None,
                conversation_id: Some("worker".into()),
            }],
            goals: vec![],
            recent_moves: vec![],
            fingerprint: "fp".into(),
        };
        assert!(
            inference::fallback_default_activity_tips(&snapshot).is_empty(),
            "smoke blocker must stay silent: {title}"
        );
    }
}

#[test]
fn real_blocker_fallback_is_human_without_engine_dump_or_stacked_asks() {
    let snapshot = ContextSnapshot {
        sources: vec![MoveSource {
            id: "blocked_work:brief".into(),
            kind: "blocked_work".into(),
            title: "Préparer le brief client Acme pour lundi".into(),
            detail: "État constaté : failed. Bob execution failed: Request aborted because model 'Qwen3.8-27B-4bit' is being unloaded [{\"message\":\"Bob execution failed: Request abor\nRecorded blocker, not new authorization.".into(),
            project_id: None,
            conversation_id: Some("worker".into()),
        }],
        goals: vec![],
        recent_moves: vec![],
        fingerprint: "fp".into(),
    };
    let tips = inference::fallback_default_activity_tips(&snapshot);
    assert_eq!(tips.len(), 1);
    let tip = &tips[0];
    assert!(tip.title.to_ascii_lowercase().contains("brief"));
    assert!(!tip.summary.contains("État constaté"));
    assert!(!tip.summary.contains("Qwen"));
    assert!(!tip.summary.contains("[{"));
    assert!(
        tip.summary.contains("indisponible") || tip.summary.contains("interrompue"),
        "expected human reason: {}",
        tip.summary
    );
    assert_eq!(tip.summary.matches('?').count(), 1);
    let body = super::humanize::suggested_publish_body(&tip.title, &tip.summary);
    assert_eq!(
        body.matches('?').count(),
        1,
        "publish must not stack a second CTA: {body}"
    );
}

#[test]
fn e2e_blocked_work_is_not_surfaced_as_a_tip() {
    let snapshot = ContextSnapshot {
        sources: vec![MoveSource {
            id: "blocked_work:e2e".into(),
            kind: "blocked_work".into(),
            title: "MAPROUTE-E2E-1756 Utilise bob-work-map-tools map_route : itinéraire Tour Eiffel → Louvre".into(),
            detail: "Bob execution failed: model unloaded".into(),
            project_id: None,
            conversation_id: None,
        }],
        goals: vec![],
        recent_moves: vec![],
        fingerprint: "fp".into(),
    };
    assert!(inference::fallback_default_activity_tips(&snapshot).is_empty());
}

#[test]
fn attention_skips_ephemeral_e2e_failed_tasks() {
    let d = db();
    let s = enable(&d);
    let _ = job(&d, false);
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES('e2e-chat','MAPROUTE-E2E',?1)",
            [&now],
        )
        .unwrap();
    d.connection().execute(
        "INSERT INTO tasks(id,objective,state,conversation_id,summary,errors,created_at,updated_at) VALUES('e2e','MAPROUTE-E2E-1756 Utilise bob-work-map-tools map_route : itinéraire','failed','e2e-chat','failed','Bob execution failed: unloaded',?1,?1)",
        [&now],
    ).unwrap();
    d.connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES('tg-chat','Telegram smoke',?1)",
            [&now],
        )
        .unwrap();
    d.connection().execute(
        "INSERT INTO tasks(id,objective,state,conversation_id,summary,errors,created_at,updated_at) VALUES('tg','Réponds juste : OK Telegram','failed','tg-chat','failed','Agno deps',?1,?1)",
        [&now],
    ).unwrap();
    d.connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES('geo-chat','Geocode smoke',?1)",
            [&now],
        )
        .unwrap();
    d.connection().execute(
        "INSERT INTO tasks(id,objective,state,conversation_id,summary,errors,created_at,updated_at) VALUES('geo','Géocode Tour Eiffel. Une phrase. Pas de sous-agent.','failed','geo-chat','failed','NoneType',?1,?1)",
        [&now],
    ).unwrap();
    let cands = attention::candidates(&d, &s).unwrap();
    assert!(!cands.iter().any(|a| a.task_id == "e2e"));
    assert!(!cands.iter().any(|a| a.task_id == "tg"));
    assert!(!cands.iter().any(|a| a.task_id == "geo"));
    let sources = context::collect(&d, &s).unwrap().sources;
    assert!(!sources.iter().any(|s| s.id == "blocked_work:e2e"));
    assert!(!sources.iter().any(|s| s.id == "blocked_work:tg"));
    assert!(!sources.iter().any(|s| s.id == "blocked_work:geo"));
}

#[test]
fn idea_fallback_stays_silent_on_truncated_quotes() {
    let bad = serde_json::json!({
        "speaker":"assistant",
        "excerpt":"Non, pas tout le projet. La checklist demande seulement que vous expliquiez les étapes… Le minimum 1. Faites l’",
        "occurredAt":"2025-01-01T12:00:00+00:00",
        "latestContext":"x",
        "conversationSummary":"y",
        "status":"Past idea"
    })
    .to_string();
    let snapshot = ContextSnapshot {
        sources: vec![MoveSource {
            id: "history:bad".into(),
            kind: "conversation_idea".into(),
            title: "Compléter le cours selon document".into(),
            detail: bad,
            project_id: Some("p".into()),
            conversation_id: Some("origin".into()),
        }],
        goals: vec![],
        recent_moves: vec![],
        fingerprint: "fp".into(),
    };
    assert!(
        inference::fallback_default_activity_tips(&snapshot).is_empty(),
        "truncated idea excerpts must not become tips"
    );
}

#[test]
fn course_lab_idea_is_not_published() {
    let d = db();
    let mut s = enable(&d);
    s.include_conversations = true;
    s.project_ideas_enabled = true;
    MovesService::save_settings(&d, s).unwrap();
    let a = chat::ensure_primary(&d).unwrap();
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES('origin','Compléter le cours selon document',?1)",
            [&now],
        )
        .unwrap();
    let payload = serde_json::json!({
        "id":"idea-move",
        "title":"Piste à reprendre — Compléter le cours selon document",
        "summary":"Une idée déjà évoquée mérite peut‑être une suite : « Non, pas tout le projet. La checklist demande seulement que vous expliquiez les étapes… Le minimum 1. Faites l’ ». Toujours pertinent ? Je peux l’évaluer avant toute mise en œuvre.",
        "whyNow":"Une piste réelle dans l’historique, pas une invention.",
        "kind":"idea",
        "priority":"normal",
        "confidence":0.9,
        "actionPrompt":"Évaluer",
        "executionMode":null,
        "ownerAgentId":a.id,
        "sourceQuote":"Non, pas tout le projet. La checklist demande seulement que vous expliquiez les étapes… Le minimum 1. Faites l’",
        "goalId":null,
        "projectId":null,
        "sources":[{"id":"history:1","kind":"conversation_idea","title":"Compléter le cours selon document","detail":"{}","projectId":null,"conversationId":"origin"}],
        "state":"suggested",
        "feedback":null,
        "snoozedUntil":null,
        "conversationId":null,
        "taskId":null,
        "result":null,
        "error":null,
        "createdAt":now,
        "updatedAt":now
    });
    d.connection()
        .execute(
            "INSERT INTO moves(id,dedupe_key,payload,state,created_at,updated_at) VALUES('idea-move','idea-dedupe',?1,'suggested',?2,?2)",
            params![payload.to_string(), now],
        )
        .unwrap();
    let before: u32 = d
        .connection()
        .query_row(
            "SELECT count(*) FROM messages WHERE conversation_id=?1 AND author='assistant'",
            [&a.conversation_id],
            |r| r.get(0),
        )
        .unwrap();
    let _ = chat::publish(&d).unwrap();
    let after: u32 = d
        .connection()
        .query_row(
            "SELECT count(*) FROM messages WHERE conversation_id=?1 AND author='assistant'",
            [&a.conversation_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        before, after,
        "course/lab junk ideas must stay silent"
    );
}

#[test]
fn idea_publish_is_one_paragraph_without_meta_or_quote_dump() {
    let d = db();
    let mut s = enable(&d);
    s.include_conversations = true;
    s.project_ideas_enabled = true;
    MovesService::save_settings(&d, s).unwrap();
    let a = chat::ensure_primary(&d).unwrap();
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES('origin','Relancer le devis plomberie cuisine',?1)",
            [&now],
        )
        .unwrap();
    let payload = serde_json::json!({
        "id":"idea-move-ok",
        "title":"Piste à reprendre — Relancer le devis plomberie cuisine",
        "summary":"Je peux préparer la relance du devis plomberie cuisine pour lundi à partir du devis signé. Tu veux que je la prépare ?",
        "whyNow":"Suite utile déjà évoquée.",
        "kind":"idea",
        "priority":"normal",
        "confidence":0.9,
        "actionPrompt":"Évaluer",
        "executionMode":null,
        "ownerAgentId":a.id,
        "sourceQuote":"On pourrait relancer le devis plomberie cuisine lundi prochain avec le devis signé.",
        "goalId":null,
        "projectId":null,
        "sources":[{"id":"history:2","kind":"conversation_idea","title":"Relancer le devis plomberie cuisine","detail":"{}","projectId":null,"conversationId":"origin"}],
        "state":"suggested",
        "feedback":null,
        "snoozedUntil":null,
        "conversationId":null,
        "taskId":null,
        "result":null,
        "error":null,
        "createdAt":now,
        "updatedAt":now
    });
    d.connection()
        .execute(
            "INSERT INTO moves(id,dedupe_key,payload,state,created_at,updated_at) VALUES('idea-move-ok','idea-dedupe-ok',?1,'suggested',?2,?2)",
            params![payload.to_string(), now],
        )
        .unwrap();
    assert!(chat::publish(&d)
        .unwrap()
        .contains(&a.conversation_id));
    let body: String = d
        .connection()
        .query_row(
            "SELECT content FROM messages WHERE conversation_id=?1 AND author='assistant' ORDER BY created_at DESC LIMIT 1",
            [&a.conversation_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        body.contains("devis plomberie"),
        "subject must stay visible: {body}"
    );
    assert!(!body.contains("Une piste évoquée à reprendre — Piste"));
    assert!(!body.contains("pas une invention"));
    assert!(!body.contains('>'));
    assert_eq!(body.matches('?').count(), 1, "one ask only: {body}");
}

#[test]
fn a_manual_career_recheck_still_runs_in_read_only_ask_mode() {
    let d=db();
    MovesService::save_settings(&d,MovesSettings{enabled:true,job_watch_enabled:true,quiet_hours_enabled:false,..Default::default()}).unwrap();
    let id=job_watch::pending_research(&d).unwrap().unwrap();
    let (_,cid)=claim_move(&d,&id,false).unwrap();
    let mode:String=d.connection().query_row("SELECT business_mode FROM conversations WHERE id=?1",[cid],|r|r.get(0)).unwrap();
    assert_eq!(mode,"ask");
}


#[test]
fn withdrawn_bot_disables_persisted_triggers_and_stays_silent_after_restart() {
    let d = db();
    enable(&d);
    let (agent, _) = job(&d, false);
    let mut settings = MovesService::settings(&d).unwrap();
    settings.job_watch_enabled = true;
    settings.cloud_always_on_opt_in = true;
    MovesService::save_settings(&d, settings).unwrap();
    let counts = || {
        let c = d.connection();
        ["conversations", "messages", "tasks", "moves", "move_goals", "schedules", "settings"]
            .map(|table| c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap())
    };
    let before = counts();
    MovesService::disable_background(&d).unwrap();
    let disabled = MovesService::settings(&d).unwrap();
    assert!(!disabled.enabled && !disabled.job_watch_enabled);
    assert!(!disabled.reminders_enabled && !disabled.notifications);
    assert!(!disabled.cloud_always_on_opt_in && !disabled.project_ideas_enabled);
    assert_eq!(disabled.autonomy, "suggest");
    assert!(chat::agents(&d).unwrap().iter().all(|a| a.paused));
    assert!(MovesService::goals(&d).unwrap().iter().all(|g| !g.input.enabled));
    for now in [Utc::now(), Utc::now() + Duration::days(1)] {
        assert!(attention::publish(&d, now).unwrap().is_empty());
        assert!(chat::idle_presence(&d, now).unwrap().is_empty());
        assert!(chat::publish(&d).unwrap().is_empty());
    }
    assert_eq!(counts(), before);
    MovesService::disable_background(&d).unwrap();
    assert_eq!(MovesService::settings(&d).unwrap(), disabled);
    assert!(chat::agents(&d).unwrap().iter().any(|a| a.id == agent.id && a.paused));
}
