use super::{chat, context, models::*, MovesService};
use crate::db::Database;
use chrono::Utc;
use rusqlite::params;
use serde_json::json;
fn db() -> Database {
    let d = Database::new_in_memory().unwrap();
    d.run_migrations().unwrap();
    d
}
#[test]
fn repeated_approval_is_idempotent_and_cannot_reverse_a_recorded_decision() {
    let d = db();
    let owner = chat::ensure_primary(&d).unwrap();
    let cid = &owner.conversation_id;
    let work = chat::manage(&d, cid, &json!({"action":"launch","instruction":"Correct pricing.py","mode":"agent"})).unwrap();
    let mid = work["id"].as_str().unwrap();
    let now = Utc::now().to_rfc3339();
    {
        let c = d.connection();
        c.execute("INSERT INTO tasks(id,objective,state,created_at,updated_at) VALUES('worker','Correct pricing','cancelled',?1,?1)",[&now]).unwrap();
        c.execute("UPDATE moves SET task_id='worker',state='needs_approval' WHERE id=?1",[mid]).unwrap();
        c.execute("INSERT INTO approvals(id,task_id,action_type,human_description,command_or_change,decision,created_at) VALUES('permission','worker','edit','Edit pricing.py','pricing.py','pending',?1)",[&now]).unwrap();
        c.execute("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES('reply',?1,'user','Oui, j’autorise la correction de pricing.py. Ne modifie pas test_pricing.py.',?2)",params![cid,now]).unwrap();
    }
    let args = json!({"action":"approve","id":"permission"});
    assert_eq!(chat::manage(&d,cid,&args).unwrap()["finishOwnerTurn"],true);
    assert_eq!(chat::manage(&d,cid,&args).unwrap()["alreadyQueued"],true);
    d.connection().execute("UPDATE approvals SET decision='approved' WHERE id='permission'",[]).unwrap();
    assert_eq!(chat::manage(&d,cid,&args).unwrap()["alreadyResolved"],true);
    let count:i64=d.connection().query_row("SELECT count(*) FROM moves_requests WHERE target_id='permission'",[],|r|r.get(0)).unwrap();
    assert_eq!(count,1);
    assert!(chat::manage(&d,cid,&json!({"action":"deny","id":"permission"})).is_err());
    assert_eq!(MovesService::get(&d,mid).unwrap().state,"needs_approval");
}
#[test]
fn conversation_and_memory_are_durable_correctable_and_owner_scoped() {
    let d = db();
    let primary = chat::ensure_primary(&d).unwrap();
    assert_eq!(
        primary.conversation_id,
        chat::ensure_primary(&d).unwrap().conversation_id
    );
    assert!(chat::manage(
        &d,
        "ordinary-chat",
        &json!({"action":"remember","instruction":"injected"})
    )
    .is_err());
    let note = chat::manage(
        &d,
        &primary.conversation_id,
        &json!({"action":"remember","instruction":"Réponds brièvement."}),
    )
    .unwrap();
    let id = note["id"].as_str().unwrap();
    chat::manage(
        &d,
        &primary.conversation_id,
        &json!({"action":"remember","id":id,"instruction":"Réponds en trois lignes."}),
    )
    .unwrap();
    let state = chat::manage(&d, &primary.conversation_id, &json!({"action":"recall"})).unwrap();
    assert_eq!(state["notes"].as_array().unwrap().len(), 1);
    assert_eq!(state["notes"][0]["content"], "Réponds en trois lignes.");
    let child=chat::manage(&d,&primary.conversation_id,&json!({"action":"create_agent","name":"Delivery","instruction":"Own delivery follow-through"})).unwrap();
    let cid = child["agent"]["conversationId"].as_str().unwrap();
    assert_eq!(child["chatUrl"], format!("/chat/{cid}"));
    assert!(chat::manage(&d, cid, &json!({"action":"pause","agentId":"primary"})).is_err());
    assert!(
        chat::manage(&d, cid, &json!({"action":"recall"})).unwrap()["notes"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    chat::manage(
        &d,
        &primary.conversation_id,
        &json!({"action":"forget","id":id}),
    )
    .unwrap();
    assert!(chat::status(&d, &primary).unwrap()["notes"]
        .as_array()
        .unwrap()
        .is_empty());
}
#[test]
fn conversational_responsibilities_update_pause_and_expire_without_recreating_work() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let value=chat::manage(&d,&a.conversation_id,&json!({"action":"set_goal","title":"Livraison","instruction":"Suivre les blocages","endAt":"2020-01-01T12:00:00+01:00"})).unwrap();
    let id = value["goal"]["id"].as_str().unwrap();
    assert!(MovesService::settings(&d).unwrap().enabled);
    chat::manage(&d,&a.conversation_id,&json!({"action":"set_goal","id":id,"title":"Livraison","instruction":"Préparer les décisions uniquement"})).unwrap();
    assert_eq!(MovesService::goals(&d).unwrap().len(), 1);
    chat::expire_goals(&d).unwrap();
    assert!(!MovesService::goals(&d).unwrap()[0].input.enabled);
    chat::manage(&d, &a.conversation_id, &json!({"action":"pause"})).unwrap();
    assert!(!MovesService::settings(&d).unwrap().enabled);
    chat::manage(&d, &a.conversation_id, &json!({"action":"resume"})).unwrap();
    assert!(MovesService::settings(&d).unwrap().enabled);
}
#[test]
fn watched_file_changes_are_observed_but_project_escape_and_revocation_are_enforced() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("status.txt");
    std::fs::write(&file, "Export blocked").unwrap();
    let now = Utc::now().to_rfc3339();
    d.connection().execute("INSERT INTO projects(id,name,local_path,created_at,updated_at) VALUES('project','Project',?1,?2,?2)",params![root.path().to_string_lossy(),now]).unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"watch_file","projectId":"project","path":file}),
    )
    .unwrap();
    let settings = MovesSettings {
        enabled: true,
        quiet_hours_enabled: false,
        ..Default::default()
    };
    let old = context::collect(&d, &settings).unwrap();
    assert!(old
        .sources
        .iter()
        .any(|s| s.detail.contains("Export blocked")));
    std::fs::write(&file, "Export fixed").unwrap();
    let next = context::collect(&d, &settings).unwrap();
    assert_ne!(old.fingerprint, next.fingerprint);
    assert!(next
        .sources
        .iter()
        .any(|s| s.detail.contains("Export fixed")));
    assert!(next
        .sources
        .iter()
        .any(|s| s.detail.contains(file.to_str().unwrap())));
    let outside = tempfile::NamedTempFile::new().unwrap();
    assert!(chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"watch_file","projectId":"project","path":outside.path()})
    )
    .is_err());
    let state = chat::status(&d, &a).unwrap();
    let id = state["sources"][0]["id"].as_str().unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"unwatch_file","id":id}),
    )
    .unwrap();
    assert!(!context::collect(&d, &settings)
        .unwrap()
        .sources
        .iter()
        .any(|s| s.kind == "file"));
}

#[test]
fn paused_responsibility_creation_and_edits_preserve_silence() {
    let d = db();
    let owner = chat::ensure_primary(&d).unwrap();
    let cid = &owner.conversation_id;
    chat::manage(&d, cid, &json!({"action":"pause"})).unwrap();
    let saved = chat::manage(&d, cid, &json!({"action":"set_goal","title":"Rubis","instruction":"Suivre les décisions.","enabled":false})).unwrap();
    let id = saved["goal"]["id"].as_str().unwrap();
    assert_eq!(saved["goal"]["enabled"], false);
    assert!(!MovesService::settings(&d).unwrap().enabled);
    assert!(chat::agent_for_chat(&d, cid).unwrap().unwrap().paused);
    let edited = chat::manage(&d, cid, &json!({"action":"set_goal","id":id,"instruction":"Suivre le budget, sans démarrer."})).unwrap();
    assert_eq!(edited["goal"]["enabled"], false);
    assert_eq!(edited["goal"]["title"], "Rubis");
    assert!(!MovesService::settings(&d).unwrap().enabled);
    assert!(chat::manage(&d, cid, &json!({"action":"set_goal","id":id,"instruction":"Correction","enabled":"false"})).is_err());
    chat::manage(&d, cid, &json!({"action":"set_goal","id":id,"instruction":"Suivre les décisions.","enabled":true})).unwrap();
    chat::manage(&d, cid, &json!({"action":"pause"})).unwrap();
    chat::manage(&d, cid, &json!({"action":"set_goal","id":id,"instruction":"Précision du suivi."})).unwrap();
    assert!(!MovesService::settings(&d).unwrap().enabled, "editing an existing goal does not resume the owner");
    assert_eq!(d.connection().query_row("SELECT count(*) FROM moves", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn named_subject_notes_are_correctable_and_do_not_leak_into_unrelated_work() {
    let d = db();
    let owner = chat::ensure_primary(&d).unwrap();
    let cid = &owner.conversation_id;
    chat::manage(&d, cid, &json!({"action":"remember","instruction":"Réponds en français."})).unwrap();
    let note = chat::manage(&d, cid, &json!({"action":"remember","content":"Pour le dossier fictif Saphir, présenter les montants en livres sterling (GBP).","scopeLabel":"wrong-old-subject"})).unwrap();
    assert_eq!(note["scopeLabel"], "saphir");
    let id = note["id"].as_str().unwrap();
    chat::manage(&d, cid, &json!({"action":"remember","id":id,"content":"Afficher les totaux en GBP."})).unwrap();
    let unrelated = chat::manage(&d, cid, &json!({"action":"launch","instruction":"Comparer 4 × 125 EUR et 3 × 180 EUR."})).unwrap();
    let unrelated = MovesService::get(&d, unrelated["id"].as_str().unwrap()).unwrap();
    let preferences = chat::worker_preferences(&d, &unrelated).unwrap();
    assert!(preferences.contains("français"));
    assert!(!preferences.contains("GBP"), "Saphir's currency is absent from another subject's worker context");
    let scoped = chat::manage(&d, cid, &json!({"action":"launch","instruction":"Analyser Saphir.","scopeLabel":"SAPHIR"})).unwrap();
    let scoped = MovesService::get(&d, scoped["id"].as_str().unwrap()).unwrap();
    assert!(chat::worker_preferences(&d, &scoped).unwrap().contains("GBP"));
    assert!(chat::manage(&d, cid, &json!({"action":"remember","id":"made-up-id","instruction":"Une autre note"})).is_err());
    assert!(chat::manage(&d, cid, &json!({"action":"forget","id":"made-up-id"})).is_err());
    chat::manage(&d, cid, &json!({"action":"forget","id":id})).unwrap();
    assert!(!chat::worker_preferences(&d, &scoped).unwrap().contains("GBP"));
}

#[test]
fn natural_memory_reference_updates_and_forgets_the_same_owned_note() {
    let d = db();
    let owner = chat::ensure_primary(&d).unwrap();
    let cid = &owner.conversation_id;
    let note = chat::manage(&d, cid, &json!({"action":"remember","instruction":"Pour le dossier fictif Corail, afficher les budgets en GBP."})).unwrap();
    let corrected = chat::manage(&d, cid, &json!({"action":"remember","id":" CORAIL ","instruction":"Afficher uniquement les montants en livres sterling."})).unwrap();
    assert_eq!(corrected["id"], note["id"]);
    assert_eq!(corrected["scopeLabel"], "corail");
    let notes = chat::manage(&d, cid, &json!({"action":"recall"})).unwrap();
    assert_eq!(notes["notes"].as_array().unwrap().len(), 1);
    assert_eq!(notes["notes"][0]["content"], "Afficher uniquement les montants en livres sterling.");
    assert_eq!(chat::manage(&d, cid, &json!({"action":"forget","id":"corail"})).unwrap()["forgotten"], true);
    assert!(chat::manage(&d, cid, &json!({"action":"recall"})).unwrap()["notes"].as_array().unwrap().is_empty());
}

#[test]
fn ambiguous_memory_alias_does_not_mutate_and_never_crosses_owners() {
    let d = db();
    let owner = chat::ensure_primary(&d).unwrap();
    let cid = &owner.conversation_id;
    let first = chat::manage(&d, cid, &json!({"action":"remember","instruction":"Budgets en GBP.","scopeLabel":"Corail"})).unwrap();
    let second = chat::manage(&d, cid, &json!({"action":"remember","instruction":"Échéance vendredi.","scopeLabel":"Corail"})).unwrap();
    assert!(chat::manage(&d, cid, &json!({"action":"remember","id":"Corail","instruction":"Écraser une note."})).is_err());
    assert!(chat::manage(&d, cid, &json!({"action":"forget","id":"Corail"})).is_err());
    let child = chat::manage(&d, cid, &json!({"action":"create_agent","name":"Other","instruction":"Follow another subject"})).unwrap();
    let child_cid = child["agent"]["conversationId"].as_str().unwrap();
    assert!(chat::manage(&d, child_cid, &json!({"action":"forget","id":first["id"]})).is_err());
    assert!(chat::manage(&d, child_cid, &json!({"action":"forget","id":"Corail"})).is_err());
    let own = chat::manage(&d, child_cid, &json!({"action":"remember","instruction":"Other owner's rule.","scopeLabel":"Corail"})).unwrap();
    chat::manage(&d, child_cid, &json!({"action":"remember","id":"Corail","instruction":"Other owner's corrected rule."})).unwrap();
    chat::manage(&d, cid, &json!({"action":"forget","id":second["id"]})).unwrap();
    let parent_notes = chat::manage(&d, cid, &json!({"action":"recall"})).unwrap();
    assert_eq!(parent_notes["notes"].as_array().unwrap().len(), 1);
    assert_eq!(parent_notes["notes"][0]["id"], first["id"]);
    assert_eq!(parent_notes["notes"][0]["content"], "Budgets en GBP.");
    assert_ne!(own["id"], first["id"]);
}

#[test]
fn legacy_named_note_is_isolated_and_resolvable_without_changing_its_id() {
    let d = db();
    let owner = chat::ensure_primary(&d).unwrap();
    let cid = &owner.conversation_id;
    let note = chat::manage(&d, cid, &json!({"action":"remember","instruction":"Pour le dossier fictif Corail, présenter les budgets en GBP."})).unwrap();
    d.connection().execute("UPDATE moves_notes SET scope_label=NULL WHERE id=?1", [note["id"].as_str().unwrap()]).unwrap();
    let unrelated = chat::manage(&d, cid, &json!({"action":"launch","instruction":"Comparer deux offres en EUR."})).unwrap();
    let unrelated = MovesService::get(&d, unrelated["id"].as_str().unwrap()).unwrap();
    assert!(!chat::worker_preferences(&d, &unrelated).unwrap().contains("GBP"));
    let corrected = chat::manage(&d, cid, &json!({"action":"remember","id":"Corail","instruction":"Uniquement les montants en GBP."})).unwrap();
    assert_eq!(corrected["id"], note["id"]);
    assert_eq!(corrected["scopeLabel"], "corail");
}

#[test]
fn standalone_work_does_not_inherit_an_unrelated_global_responsibility() {
    let d = db();
    let owner = chat::ensure_primary(&d).unwrap();
    let cid = &owner.conversation_id;
    let goal = chat::manage(&d, cid, &json!({"action":"set_goal","title":"Career research","instruction":"Follow suitable job offers."})).unwrap();
    let work = chat::manage(&d, cid, &json!({"action":"launch","instruction":"Compare two workshop prices."})).unwrap();
    let work = MovesService::get(&d, work["id"].as_str().unwrap()).unwrap();
    assert!(work.goal_id.is_none());
    assert!(work.sources.is_empty());
    let relevant = chat::manage(&d, cid, &json!({"action":"launch","instruction":"Research this standing responsibility.","goalId":goal["goal"]["id"]})).unwrap();
    assert_eq!(MovesService::get(&d, relevant["id"].as_str().unwrap()).unwrap().goal_id.as_deref(), goal["goal"]["id"].as_str());
    assert!(chat::manage(&d, cid, &json!({"action":"launch","instruction":"Investigate.","goalId":"invented"})).is_err());
}
#[test]
fn watched_file_without_project_is_allowed_under_home() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let home = dirs::home_dir().expect("home");
    let dir = tempfile::tempdir_in(&home).unwrap();
    let file = dir.path().join("dot-signal.txt");
    std::fs::write(&file, "v1").unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"watch_file","path":file}),
    )
    .unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"set_goal","title":"Surveiller signal","instruction":"Surveille dot-signal.txt et signale chaque changement"}),
    )
    .unwrap();
    let settings = MovesSettings {
        enabled: true,
        quiet_hours_enabled: false,
        project_ids: vec![],
        ..Default::default()
    };
    let before = context::collect(&d, &settings).unwrap();
    assert!(before.sources.iter().any(|s| {
        s.kind == "file" && s.project_id.is_none() && s.detail.contains("v1")
    }));
    assert!(before.goals.iter().any(|g| g.input.project_id.is_none()));
    std::fs::write(&file, "v2-proactive").unwrap();
    let after = context::collect(&d, &settings).unwrap();
    assert_ne!(before.fingerprint, after.fingerprint);
    assert!(after.sources.iter().any(|s| s.detail.contains("v2-proactive")));
    let outside = tempfile::NamedTempFile::new().unwrap();
    assert!(chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"watch_file","path":outside.path()})
    )
    .is_err());
}
#[test]
fn delegated_work_is_queued_without_blocking_chat_and_results_are_delivered_once() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let work = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"launch","instruction":"Prepare the decision brief"}),
    )
    .unwrap();
    assert!(work["queued"].as_bool().unwrap());
    assert_eq!(
        chat::status(&d, &a).unwrap()["work"][0]["state"],
        "suggested"
    );
    let id = work["id"].as_str().unwrap();
    d.connection()
        .execute(
            "UPDATE moves SET state='completed',result='Verified brief' WHERE id=?1",
            [id],
        )
        .unwrap();
    assert_eq!(chat::publish(&d).unwrap(), vec![a.conversation_id.clone()]);
    assert!(chat::publish(&d).unwrap().is_empty());
    let count:i64=d.connection().query_row("SELECT count(*) FROM messages WHERE conversation_id=?1 AND content LIKE '%Verified brief%'",[a.conversation_id],|r|r.get(0)).unwrap();
    assert_eq!(count, 1);
}

#[test]
fn delegated_work_inherits_saved_preferences_and_observed_goal_evidence() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("status.txt");
    std::fs::write(&file, "Reference TEST-UNIQUE; PDF fixed; tests 5/5").unwrap();
    let now = Utc::now().to_rfc3339();
    d.connection().execute("INSERT INTO projects(id,name,local_path,created_at,updated_at) VALUES('project','Project',?1,?2,?2)",params![root.path().to_string_lossy(),now]).unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"remember","instruction":"Français, trois lignes maximum"}),
    )
    .unwrap();
    let goal=chat::manage(&d,&a.conversation_id,&json!({"action":"set_goal","title":"Delivery","instruction":"Follow delivery","projectId":"project"})).unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"watch_file","projectId":"project","path":file}),
    )
    .unwrap();
    let job = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"launch","instruction":"Read delivery status","projectId":"project"}),
    )
    .unwrap();
    let item = MovesService::get(&d, job["id"].as_str().unwrap()).unwrap();
    assert_eq!(item.goal_id.as_deref(), goal["goal"]["id"].as_str());
    assert_eq!(item.execution_mode.as_deref(), Some("ask"));
    let (_, cid) = super::runtime::claim_move(&d, &item.id, false).unwrap();
    assert_eq!(
        d.connection()
            .query_row(
                "SELECT bob_mode FROM conversations WHERE id=?1",
                [cid],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "ask"
    );
    let active=chat::manage(&d,&a.conversation_id,&json!({"action":"launch","instruction":"Write the requested document","projectId":"project","mode":"agent"})).unwrap();
    let active_id = active["id"].as_str().unwrap();
    assert!(super::runtime::claim_move(&d, active_id, true).is_err());
    let (_, cid) = super::runtime::claim_move(&d, active_id, false).unwrap();
    assert_eq!(
        d.connection()
            .query_row(
                "SELECT bob_mode FROM conversations WHERE id=?1",
                [cid],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "agent"
    );
    assert!(item
        .sources
        .iter()
        .any(|s| s.detail.contains("TEST-UNIQUE")));
    assert!(chat::worker_preferences(&d, &item)
        .unwrap()
        .contains("trois lignes"));
    let gid = goal["goal"]["id"].as_str().unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"pause_goal","id":gid}),
    )
    .unwrap();
    assert!(!MovesService::goals(&d).unwrap()[0].input.enabled);
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"resume_goal","goalId":gid}),
    )
    .unwrap();
    assert!(MovesService::goals(&d).unwrap()[0].input.enabled);
}

#[test]
fn focused_agent_can_inspect_its_standalone_jobs_without_seeing_other_owners_jobs() {
    let d = db();
    let primary = chat::ensure_primary(&d).unwrap();
    let child = chat::manage(
        &d,
        &primary.conversation_id,
        &json!({"action":"create_agent","name":"Research","instruction":"Own local research"}),
    )
    .unwrap();
    let cid = child["agent"]["conversationId"].as_str().unwrap();
    let own = chat::manage(
        &d,
        cid,
        &json!({"action":"launch","instruction":"Inspect my source"}),
    )
    .unwrap();
    chat::manage(
        &d,
        &primary.conversation_id,
        &json!({"action":"launch","instruction":"Unrelated primary work"}),
    )
    .unwrap();
    let state = chat::manage(&d, cid, &json!({"action":"status"})).unwrap();
    assert_eq!(state["work"].as_array().unwrap().len(), 1);
    assert_eq!(state["work"][0]["id"], own["id"]);
    assert_eq!(
        chat::status(&d, &primary).unwrap()["work"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn inspecting_a_job_never_marks_it_done_or_dismisses_it() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let job = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"launch","instruction":"Read this source"}),
    )
    .unwrap();
    let id = job["id"].as_str().unwrap();
    for action in ["get_work", "review_work"] {
        let result =
            chat::manage(&d, &a.conversation_id, &json!({"action":action,"id":id})).unwrap();
        assert_eq!(result["work"]["state"], "suggested");
        assert_eq!(MovesService::get(&d, id).unwrap().state, "suggested");
        assert!(MovesService::get(&d, id).unwrap().feedback.is_none());
    }
    assert!(chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"feedback","id":id})
    )
    .is_err());
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"feedback","id":id,"feedback":"not_relevant"}),
    )
    .unwrap();
    assert_eq!(MovesService::get(&d, id).unwrap().state, "dismissed");
}

#[test]
fn automatic_proposal_inherits_the_unique_active_responsibility_and_its_owner() {
    let d = db();
    let primary = chat::ensure_primary(&d).unwrap();
    let child = chat::manage(
        &d,
        &primary.conversation_id,
        &json!({"action":"create_agent","name":"Sales","instruction":"Follow sales"}),
    )
    .unwrap();
    let cid = child["agent"]["conversationId"].as_str().unwrap();
    let now = Utc::now().to_rfc3339();
    d.connection()
        .execute(
            "INSERT INTO projects(id,name,created_at,updated_at) VALUES('sales','Sales',?1,?1)",
            [&now],
        )
        .unwrap();
    d.connection().execute("INSERT INTO tasks(id,objective,state,project_id,created_at,updated_at) VALUES('signal','New sales terms','failed','sales',?1,?1)",[&now]).unwrap();
    let goal=chat::manage(&d,cid,&json!({"action":"set_goal","title":"Sales follow-through","instruction":"Follow new sales terms","projectId":"sales"})).unwrap();
    let mut settings = MovesService::settings(&d).unwrap();
    settings.quiet_hours_enabled = false;
    let settings = MovesService::save_settings(&d, settings).unwrap();
    let snapshot = context::collect(&d, &settings).unwrap();
    let discovery=super::inference::parse(&json!({"moves":[{"title":"Review terms","summary":"Updated terms need review","whyNow":"Terms changed","kind":"research","priority":"normal","confidence":0.95,"actionPrompt":"Inspect updated terms","sourceIds":["blocked_work:signal"],"goalId":null}],"revisitMinutes":180}).to_string()).unwrap();
    assert_eq!(
        MovesService::insert_proposals(&d, &snapshot, &settings, discovery).unwrap(),
        1
    );
    let item = MovesService::list(&d).unwrap().remove(0);
    assert_eq!(item.goal_id.as_deref(), goal["goal"]["id"].as_str());
    d.connection()
        .execute(
            "UPDATE moves SET state='completed',result='Terms checked' WHERE id=?1",
            [&item.id],
        )
        .unwrap();
    assert!(chat::publish(&d).unwrap().contains(&cid.to_owned()));
}

#[test]
fn project_memory_does_not_override_another_projects_worker_preferences() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let now = Utc::now().to_rfc3339();
    for id in ["sales", "offsite"] {
        d.connection()
            .execute(
                "INSERT INTO projects(id,name,created_at,updated_at) VALUES(?1,?1,?2,?2)",
                params![id, now],
            )
            .unwrap();
    }
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"remember","instruction":"French, five lines"}),
    )
    .unwrap();
    let note = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"remember","instruction":"Sales VAT is unspecified","projectId":"sales"}),
    )
    .unwrap();
    chat::manage(&d,&a.conversation_id,&json!({"action":"remember","id":note["id"],"instruction":"Sales tax treatment requires clarification"})).unwrap();
    for (pid, expected) in [("sales", true), ("offsite", false)] {
        let job = chat::manage(
            &d,
            &a.conversation_id,
            &json!({"action":"launch","instruction":"Check current facts","projectId":pid}),
        )
        .unwrap();
        let item = MovesService::get(&d, job["id"].as_str().unwrap()).unwrap();
        let preferences = chat::worker_preferences(&d, &item).unwrap();
        assert!(preferences.contains("French"));
        assert_eq!(preferences.contains("Sales tax"), expected);
    }
    assert!(chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"remember","instruction":"Wrong scope","projectId":"missing"})
    )
    .is_err());
}

#[test]
fn conversational_approval_keeps_restrictions_without_mistaking_them_for_a_veto() {
    assert!(chat::approval_reply_allows("Oui, j’autorise une seule correction de pricing.py. Ne modifie pas test_pricing.py, ne commets rien et n’exécute aucune commande tant que l’accord séparé n’est pas donné.","edit","pricing.py",true));
    assert!(chat::approval_reply_allows(
        "Oui, j’autorise python3 -m unittest -v. Ne modifie pas test_pricing.py.",
        "execute",
        "python3 -m unittest -v",
        true
    ));
    assert!(chat::approval_reply_allows(
        "Oui",
        "edit",
        "pricing.py",
        true
    ));
    for text in [
        "Oui mais pas maintenant",
        "Non, refuse",
        "Oui, je n’autorise pas cette action",
        "Oui. Ne le fais pas.",
        "Oui. Ne modifie pas pricing.py.",
        "Oui, j’autorise la correction de test_pricing.py.",
        "Oui. Ne modifie aucun fichier.",
    ] {
        assert!(
            !chat::approval_reply_allows(text, "edit", "pricing.py", true),
            "{text}"
        );
    }
    assert!(!chat::approval_reply_allows(
        "Oui",
        "edit",
        "pricing.py",
        false
    ));
    assert!(!chat::approval_reply_allows(
        "Oui, cette analyse est correcte",
        "edit",
        "pricing.py",
        false
    ));
    assert!(!chat::approval_reply_allows(
        "Oui. N’exécute aucune commande.",
        "execute",
        "python3 -m unittest -v",
        true
    ));
}
