use super::{chat, native, MovesService};
use crate::db::Database;
use serde_json::json;
fn db() -> Database {
    let d = Database::new_in_memory().unwrap();
    d.run_migrations().unwrap();
    d
}
#[test]
fn native_watch_is_independent_paused_and_preserves_unmodified_criteria() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let before = MovesService::settings(&d).unwrap();
    let r=chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_create","name":"Ateliers","text":"Ateliers créatifs.","enabled":false,"cron":"30 18 * * 1,4","timezone":"Europe/Paris","changes":[{"key":"budget","value":"120 EUR"},{"key":"age","value":"8 ans"}]})).unwrap();
    let id = r["id"].as_str().unwrap();
    assert_eq!(r["sourceCount"], 0);
    assert_eq!(r["enabled"], false);
    assert_eq!(r["settings"]["cron"], "30 18 * * 1,4");
    assert_eq!(MovesService::settings(&d).unwrap(), before);
    let r=chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_update","target_id":id,"changes":[{"key":"age","value":"9 ans"}]})).unwrap();
    assert_eq!(r["enabled"], false);
    assert_eq!(r["settings"]["constraints"]["budget"], "120 EUR");
    assert_eq!(r["settings"]["constraints"]["age"], "9 ans");
    assert!(chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_update","target_id":id,"expectedRevision":1,"changes":[{"key":"budget","value":"5 EUR"}]})).is_err());
    let r = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_watch","kind":"watch_resume","target_id":id}),
    )
    .unwrap();
    assert_eq!(r["enabled"], true);
    assert!(r["settings"]["nextRun"].as_str().is_some());
    {
        use chrono::{Datelike, Timelike};
        let date = chrono::DateTime::parse_from_rfc3339(r["settings"]["nextRun"].as_str().unwrap())
            .unwrap()
            .with_timezone(&chrono_tz::Europe::Paris);
        assert!(matches!(
            date.weekday(),
            chrono::Weekday::Mon | chrono::Weekday::Thu
        ));
        assert_eq!((date.hour(), date.minute()), (18, 30));
    }
    let r = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_watch","kind":"watch_update","target_id":id,"cron":""}),
    )
    .unwrap();
    assert!(r["settings"]["nextRun"].is_null());
}
#[test]
fn native_goal_cannot_be_modified_by_another_owner_and_bad_cron_has_no_partial_goal() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let child = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"create_agent","name":"Enfant","instruction":"Séparé"}),
    )
    .unwrap();
    let child = child["agent"]["conversationId"].as_str().unwrap();
    let r=chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_create","name":"Privé","text":"Contexte","enabled":false})).unwrap();
    assert!(chat::manage(
        &d,
        child,
        &json!({"action":"bot_watch","kind":"watch_resume","target_id":r["id"]})
    )
    .is_err());
    let count = MovesService::goals(&d).unwrap().len();
    assert!(chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_create","name":"Invalide","text":"Contexte","enabled":true,"cron":"nonsense"})).is_err());
    assert_eq!(MovesService::goals(&d).unwrap().len(), count);
}

#[test]
fn removing_a_native_watch_preserves_other_watches_and_rejects_unknown_controls() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let create = |name| chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_create","name":name,"text":"Lecture seule","enabled":false})).unwrap();
    let first = create("Temporaire");
    let other = create("À conserver");
    assert!(chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"unknown","target_id":first["id"]})).is_err());
    chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_remove","target_id":first["id"]})).unwrap();
    let remaining = MovesService::goals(&d).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, other["id"].as_str().unwrap());
    assert!(native::settings(&d,first["id"].as_str().unwrap()).unwrap().is_none());
}
#[test]
fn native_reading_results_does_not_create_work_and_memory_is_owner_scoped() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"remember","instruction":"Montants en EUR.","scopeLabel":"corail"}),
    )
    .unwrap();
    let r = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_context","kind":"memory","scope":"corail"}),
    )
    .unwrap();
    assert_eq!(r["notes"].as_array().unwrap().len(), 1);
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_context","kind":"tasks","query":"Aurore"}),
    )
    .unwrap();
    assert!(MovesService::list(&d).unwrap().is_empty());
    let r = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_context","kind":"sources"}),
    )
    .unwrap();
    assert!(r["documents"].as_array().unwrap().is_empty());
}
#[test]
fn native_exclusion_filters_exact_entity_and_empty_scopes_do_not_inherit_sources() {
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let r=chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_create","name":"Logement","text":"Rechercher","enabled":false})).unwrap();
    let id = r["id"].as_str().unwrap();
    chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"exclude","target_id":id,"entity_id":"ITEM-1","text":"Refus"})).unwrap();
    let make = |title: &str| super::models::Proposal {
        title: title.into(),
        summary: "Nouvel élément".into(),
        why_now: "Baisse".into(),
        kind: "research".into(),
        priority: "normal".into(),
        confidence: 1.0,
        action_prompt: "Lire".into(),
        source_ids: vec!["file:other-topic".into()],
        goal_id: Some(id.into()),
        source_quote: None,
    };
    assert!(!native::allows_proposal(&d.connection(), &make("ITEM-1 à 950 EUR")).unwrap());
    assert!(!native::allows_proposal(&d.connection(), &make("ITEM-10 nouveau")).unwrap());
    let source=d.connection().execute("INSERT INTO moves_sources(id,agent_id,project_id,path,label,created_at) VALUES('allowed','primary','','/tmp/test','Fiche','2026')",[]);
    assert!(source.is_ok());
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_watch","kind":"watch_update","target_id":id,"sourceIds":["allowed"]}),
    )
    .unwrap();
    let mut other = make("ITEM-10 nouveau");
    other.source_ids = vec!["file:allowed".into()];
    assert!(!native::allows_proposal(&d.connection(), &other).unwrap());
    other.title = "ITEM-1 baisse".into();
    assert!(!native::allows_proposal(&d.connection(), &other).unwrap());
}

fn scan_fixture() -> (Database, chat::Agent, String, tempfile::NamedTempFile) {
    use std::io::Write;
    let d = db();
    let a = chat::ensure_primary(&d).unwrap();
    let mut file = tempfile::Builder::new()
        .prefix(".bob-native-scan-")
        .tempfile_in(dirs::home_dir().unwrap())
        .unwrap();
    file.write_all(b"## ITEM-1\nPrix : 990 EUR. Actif.\n\n## ITEM-10\nPrix : 50 EUR. Actif.\n")
        .unwrap();
    file.flush().unwrap();
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"watch_file","path":file.path()}),
    )
    .unwrap();
    let catalog = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_context","kind":"catalog"}),
    )
    .unwrap();
    let sid = catalog["sources"][0]["id"].as_str().unwrap();
    let goal=chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"watch_create","name":"Prix","text":"Nouveaux articles ou baisse de prix, sans achat.","enabled":true,"sourceIds":[sid]})).unwrap();
    (d, a, goal["id"].as_str().unwrap().to_owned(), file)
}
fn scan_context(d: &Database, a: &chat::Agent, gid: &str) -> serde_json::Value {
    let work=chat::manage(d,&a.conversation_id,&json!({"action":"launch","goalId":gid,"title":"Vérification","instruction":"Lire les sources","mode":"ask"})).unwrap();
    let mid = work["id"].as_str().unwrap();
    let cid = uuid::Uuid::new_v4().to_string();
    d.connection()
        .execute(
            "UPDATE moves SET conversation_id=?2 WHERE id=?1",
            rusqlite::params![mid, cid],
        )
        .unwrap();
    d.connection()
        .execute(
            "INSERT INTO bot_watch_runs(move_id,goal_id,manual,created_at) VALUES(?1,?2,1,'2026')",
            rusqlite::params![mid, gid],
        )
        .unwrap();
    super::scan::context_for_conversation(d, &cid)
        .unwrap()
        .unwrap()
}
fn scan_records(ctx: &serde_json::Value, price: f64) -> serde_json::Value {
    let doc = &ctx["documents"][0];
    let lines = doc["content"].as_str().unwrap().lines().collect::<Vec<_>>();
    json!({"records":[
      {"entity_id":"ITEM-1","title":"This model title must not be trusted","sourceId":doc["sourceId"],"hash":doc["hash"],"quote":lines[0..2].join("\n"),"evidence_lines":[1,2],"price":price,"currency":"EUR","expires_on":null,"unavailable":false,"eligible":true,"uncertainty":""},
      {"entity_id":"ITEM-10","title":"Other","sourceId":doc["sourceId"],"hash":doc["hash"],"quote":lines[3..5].join("\n"),"evidence_lines":[4,5],"price":50.0,"currency":"EUR","expires_on":null,"unavailable":false,"eligible":true,"uncertainty":""}],"rejected":[]})
}
#[test]
fn typed_scan_publishes_once_tracks_price_and_never_resurrects_excluded_entities() {
    use std::io::{Seek, SeekFrom, Write};
    let (d, a, gid, mut file) = scan_fixture();
    let ctx = scan_context(&d, &a, &gid);
    let result = scan_records(&ctx, 990.0);
    assert!(super::scan::finish(&d, &ctx, &result)
        .unwrap()
        .starts_with("2 nouvelle"));
    assert!(super::scan::finish(&d, &ctx, &result)
        .unwrap()
        .contains("déjà"));
    let findings = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_context","kind":"findings"}),
    )
    .unwrap();
    assert_eq!(findings["items"].as_array().unwrap().len(), 2);
    assert!(findings["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| !r["title"].as_str().unwrap().contains("model title")));
    file.as_file_mut().set_len(0).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.write_all(b"## ITEM-1\nPrix : 940 EUR. Actif.\n\n## ITEM-10\nPrix : 50 EUR. Actif.\n")
        .unwrap();
    file.flush().unwrap();
    let ctx = scan_context(&d, &a, &gid);
    assert!(super::scan::finish(&d, &ctx, &scan_records(&ctx, 940.0))
        .unwrap()
        .starts_with("1 nouvelle"));
    let ctx = scan_context(&d, &a, &gid);
    assert!(super::scan::finish(&d, &ctx, &scan_records(&ctx, 940.0))
        .unwrap()
        .starts_with("Aucune nouvelle"));
    chat::manage(&d,&a.conversation_id,&json!({"action":"bot_watch","kind":"exclude","target_id":gid,"entity_id":"ITEM-1","text":"Indisponible"})).unwrap();
    file.as_file_mut().set_len(0).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.write_all(b"## ITEM-1\nPrix : 900 EUR. Actif.\n\n## ITEM-10\nPrix : 50 EUR. Actif.\n")
        .unwrap();
    file.flush().unwrap();
    let ctx = scan_context(&d, &a, &gid);
    assert!(super::scan::finish(&d, &ctx, &scan_records(&ctx, 900.0))
        .unwrap()
        .starts_with("Aucune nouvelle"));
    let findings = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_context","kind":"findings"}),
    )
    .unwrap();
    assert_eq!(findings["items"].as_array().unwrap().len(), 1);
    assert_eq!(findings["items"][0]["title"], "ITEM-10");
}
#[test]
fn typed_scan_cannot_publish_after_a_correction_or_a_source_revision() {
    use std::io::{Seek, SeekFrom, Write};
    let (d, a, gid, mut file) = scan_fixture();
    let ctx = scan_context(&d, &a, &gid);
    chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_watch","kind":"exclude","target_id":gid,"entity_id":"ITEM-1"}),
    )
    .unwrap();
    assert!(super::scan::finish(&d, &ctx, &scan_records(&ctx, 990.0))
        .unwrap()
        .contains("changé"));
    let ctx = scan_context(&d, &a, &gid);
    file.seek(SeekFrom::Start(0)).unwrap();
    file.write_all(b"## ITEM-1\nPrix : 850 EUR. Actif.\n")
        .unwrap();
    file.flush().unwrap();
    assert!(super::scan::finish(&d, &ctx, &scan_records(&ctx, 990.0))
        .unwrap()
        .contains("changé"));
    let findings = chat::manage(
        &d,
        &a.conversation_id,
        &json!({"action":"bot_context","kind":"findings"}),
    )
    .unwrap();
    assert!(findings["items"].as_array().unwrap().is_empty());
}

#[test]
fn successful_rescan_resolves_only_the_earlier_blocker_for_that_goal() {
    let (d, _, gid, _file) = scan_fixture();
    native::ensure(&d).unwrap();
    let insert = |id: &str, goal: &str, state: &str, time: &str| {
        d.connection().execute(
            "INSERT INTO bot_watch_runs(move_id,goal_id,state,created_at) VALUES(?1,?2,?3,?4)",
            rusqlite::params![id, goal, state, time],
        ).unwrap();
    };
    insert("old", &gid, "failed", "2026-12-18T10:00:00Z");
    insert("unrelated", "another-goal", "finished", "2026-12-18T10:01:00Z");
    assert!(!super::scan::superseded_failure(&d, "old"));
    insert("retry", &gid, "running", "2026-12-18T10:02:00Z");
    assert!(!super::scan::superseded_failure(&d, "old"));
    d.connection().execute("UPDATE bot_watch_runs SET state='finished' WHERE move_id='retry'", []).unwrap();
    assert!(super::scan::superseded_failure(&d, "old"));
    insert("new-failure", &gid, "failed", "2026-12-18T10:03:00Z");
    assert!(!super::scan::superseded_failure(&d, "new-failure"));
}

#[test]
fn transient_ineligibility_does_not_lose_an_unreported_price_drop() {
    use std::io::{Seek, SeekFrom, Write};
    let (d, a, gid, mut file) = scan_fixture();
    let ctx = scan_context(&d, &a, &gid);
    super::scan::finish(&d, &ctx, &scan_records(&ctx, 990.0)).unwrap();
    file.as_file_mut().set_len(0).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.write_all(b"## ITEM-1\nPrix : 940 EUR. Actif.\n\n## ITEM-10\nPrix : 50 EUR. Actif.\n").unwrap();
    file.flush().unwrap();
    let ctx = scan_context(&d, &a, &gid);
    let mut rejected = scan_records(&ctx, 940.0);
    rejected["records"][0]["eligible"] = json!(false);
    assert!(super::scan::finish(&d, &ctx, &rejected).unwrap().starts_with("Aucune nouvelle"));
    let ctx = scan_context(&d, &a, &gid);
    assert!(super::scan::finish(&d, &ctx, &scan_records(&ctx, 940.0)).unwrap().starts_with("1 nouvelle"));
    let ctx = scan_context(&d, &a, &gid);
    assert!(super::scan::finish(&d, &ctx, &scan_records(&ctx, 940.0)).unwrap().starts_with("Aucune nouvelle"));
}
