//! Bounded opt-in P5 validation against the unmodified official Bob bundle.
//! Every conversation and hook journal lives in disposable workspaces.
use super::*;
use crate::services::{
    bob_acp::{self, Config, Control},
    bob_acp_history::HistoryStore,
    checkpoints::NativeHandle,
};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

async fn p5_turn(
    node: &str,
    bundle: &Path,
    key: &str,
    workspace: &Path,
    db: &crate::db::Database,
    history: &HistoryStore,
    resume: Option<String>,
    prompt: &str,
) -> (String, Value, bool, usize, NativeHandle) {
    let sandbox = crate::security::terminal_sandbox::TerminalSandbox::with_extra_reads(
        workspace,
        Path::new(node),
        &[],
    )
    .unwrap();
    history.restore_into(sandbox.home()).unwrap();
    // The official 2.2 runtime reads session policy globally, while hooks may
    // also be declared by the project. Never duplicate their declarations.
    let mut native_settings: Value =
        serde_json::from_slice(&std::fs::read(workspace.join(".bob/settings.json")).unwrap())
            .unwrap();
    native_settings.as_object_mut().unwrap().remove("hooks");
    crate::services::bob_session::configure_private_profile(
        sandbox.home(),
        None,
        None,
        false,
        &native_settings,
    )
    .unwrap();
    let mut command = sandbox.command(node);
    command
        .arg(bundle)
        .args([
            "acp",
            "--accept-license",
            "--trust",
            "--disable-mcp",
            "--disable-subagents",
        ])
        .env("BOB_SANDBOX", "false")
        .env("BOB_API_KEY", key)
        .env("BOBSHELL_API_KEY", key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().unwrap();
    drop(command);
    let capture: NativeHandle = Default::default();
    let (stream, control) = bob_acp::start_with_checkpoint(
        child.stdout.take().unwrap(),
        child.stdin.take().unwrap(),
        Config {
            workspace: workspace.to_string_lossy().into_owned(),
            mode: "agent".into(),
            resume,
            prompt: prompt.into(),
            display: Some("P5 validation".into()),
        },
        Some(capture.clone()),
    );
    let mut native = String::new();
    let mut answer = String::new();
    let mut success = false;
    let mut metrics = Value::Null;
    let mut closed = false;
    let mut compactions = 0;
    let completed = tokio::time::timeout(Duration::from_secs(180), async {
        let mut lines = BufReader::new(stream).lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            let event: Value = serde_json::from_str(&line).unwrap();
            if event["type"] == "acp_session" {
                native = event["rootTaskId"].as_str().unwrap().into();
            }
            if event["type"] == "acp_permission" {
                let _ = control
                    .send(Control::Permission {
                        id: event["approvalId"].as_str().unwrap().into(),
                        approved: false,
                    })
                    .await;
            }
            if let Some(text) = event.pointer("/delta/text").and_then(Value::as_str) {
                answer.push_str(text);
            }
            if event["eventType"] == "session_metrics" {
                metrics = event["payload"].clone();
            }
            if event["eventType"] == "session_closed" {
                closed = event["payload"]["status"] == "acknowledged";
            }
            if event["eventType"] == "compaction_completed" {
                compactions += 1;
            }
            if event["type"] == "result" {
                success = event["status"] == "success";
                break;
            }
        }
    })
    .await
    .is_ok();
    if tokio::time::timeout(Duration::from_secs(3), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    history.save_from(db, "live-p5", sandbox.home()).unwrap();
    assert!(
        completed && success,
        "P5 native turn failed; response and credentials suppressed"
    );
    (
        native,
        metrics,
        closed && answer.contains("P5_ANCHOR_629"),
        compactions,
        capture,
    )
}

#[tokio::test]
#[ignore = "Opt-in real IBM P5 test. Four bounded calls in temporary projects, no personal history."]
async fn live_p5_native_compaction_hooks_and_resume() {
    let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
    let bundle = std::env::var("BOB_WORK_ACP_OFFICIAL_BUNDLE").unwrap();
    let output = std::env::var("BOB_WORK_P5_LIVE_RESULT").unwrap();
    let storage = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let home = dirs::home_dir().unwrap();
    assert!(!home.join(".bobwork_secrets.json").exists());
    let vault = home.join("Library/Application Support/com.bobwork.desktop");
    for name in [".vault.key", "secrets.vault"] {
        std::fs::copy(vault.join(name), storage.path().join(name)).unwrap();
    }
    let _service = BobService::new(storage.path());
    let key = crate::services::keychain::KeychainService::new()
        .get(SECRET_IBM_API)
        .unwrap()
        .map(zeroize::Zeroizing::new)
        .expect("Saved IBM credential required");
    let copied = workspace.path().join("official-bob.mjs");
    std::fs::copy(bundle, &copied).unwrap();
    std::fs::create_dir(workspace.path().join(".bob")).unwrap();
    let journal = workspace.path().join("hooks.jsonl");
    let script = workspace.path().join("hook.mjs");
    std::fs::write(&script,r#"import fs from 'node:fs';let text='';for await (const chunk of process.stdin) text+=chunk;const data=JSON.parse(text);fs.appendFileSync(process.argv[2],JSON.stringify({event:data.hook_event_name,source:data.source,reason:data.reason,trigger:data.trigger})+'\n');"#).unwrap();
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let command = format!(
        "{} {} {}",
        quote(&node),
        quote(&script.to_string_lossy()),
        quote(&journal.to_string_lossy())
    );
    let hooks = ["SessionStart", "SessionEnd", "PreCompact", "PostCompact"]
        .into_iter()
        .map(|event| {
            (
                event.to_string(),
                json!([{"hooks":[{"type":"command","command":command,"timeout":10}]}]),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let mut settings = json!({"hooks":hooks,"isCommandSecurityEnabled":true,"session":{"maxTurns":3,"maxCost":0.5,"autoCompact":true,"compactionThresholdPercent":90},"approval":{"autoApprovalEnabled":true,"allowed_permissions":["read","todo"]}});
    let settings_path = workspace.path().join(".bob/settings.json");
    std::fs::write(&settings_path, settings.to_string()).unwrap();
    let db = crate::db::Database::new_in_memory().unwrap();
    db.run_migrations().unwrap();
    db.connection().execute_batch("INSERT INTO conversations(id,title,date) VALUES ('live-p5','P5 validation','2026-12-29');").unwrap();
    let history = HistoryStore::new(storage.path(), "live-p5").unwrap();
    let (seed,seed_metrics,seed_ok,seed_compactions,_)=p5_turn(&node,&copied,&key,workspace.path(),&db,&history,None,"Do not use tools. Remember the exact anchor P5_ANCHOR_629. Retain it when compacting. Reply only with this anchor.").await;
    let mut prompt="Remember the exact anchor P5_ANCHOR_629 throughout this conversation. The following synthetic archive is disposable filler. Do not use tools. Reply only P5_ANCHOR_629 and keep the anchor when summarizing.\n".to_string();
    for i in 0..1400 {
        prompt.push_str(&format!("Record {i:04}: local synthetic inventory sample with amber cobalt silver copper leaves river mountain calendar reference archive for validation only.\n"));
    }
    prompt.push_str("\nThe anchor to retain is P5_ANCHOR_629. Reply only with the anchor.");
    let (native, first, first_ok, first_compactions, _) = p5_turn(
        &node,
        &copied,
        &key,
        workspace.path(),
        &db,
        &history,
        Some(seed),
        &prompt,
    )
    .await;
    let used = first["contextTokens"]
        .as_f64()
        .expect("Native context usage");
    let window = first["contextWindow"]
        .as_f64()
        .expect("Native context capacity");
    // Lower only the documented threshold; keep the official automatic mechanism.
    let threshold = (used / window * 80.0).clamp(1.0, 89.0);
    settings["session"]["compactionThresholdPercent"] = json!(threshold);
    std::fs::write(&settings_path, settings.to_string()).unwrap();
    let (native, second, second_ok, second_compactions, capture) = p5_turn(
        &node,
        &copied,
        &key,
        workspace.path(),
        &db,
        &history,
        Some(native),
        "Do not use tools. Return only the retained anchor.",
    )
    .await;
    settings["session"]["compactionThresholdPercent"] = json!(90);
    std::fs::write(&settings_path, settings.to_string()).unwrap();
    let (_, third, third_ok, third_compactions, _) = p5_turn(
        &node,
        &copied,
        &key,
        workspace.path(),
        &db,
        &history,
        Some(native),
        "Do not use tools. Return only the retained anchor again.",
    )
    .await;
    let rows = std::fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    let count = |event: &str| rows.iter().filter(|r| r["event"] == event).count();
    let source = |value: &str| {
        rows.iter()
            .filter(|r| r["event"] == "SessionStart" && r["source"] == value)
            .count()
    };
    let snapshot = capture.lock().unwrap().snapshot.clone().unwrap();
    // Save keys and numeric counters only; never save model text or histories.
    let task = &snapshot["tasks"][0];
    let metadata = json!({"taskKeys":task["task"].as_object().map(|m|m.keys().cloned().collect::<Vec<_>>()),"costs":task["task"]["costs"],"messageKeys":task["messages"].as_array().and_then(|m|m.first()).and_then(Value::as_object).map(|m|m.keys().cloned().collect::<Vec<_>>())});
    let result = json!({"officialVersion":"2.2.0","isolatedMacOS":true,"firstAnchorAndClose":first_ok&&seed_ok,"anchorRetainedAfterCompaction":second_ok,"anchorRetainedAfterResume":third_ok,"compactionsPerTurn":[seed_compactions,first_compactions,second_compactions,third_compactions],"nativeHooks":{"startup":source("startup"),"resume":source("resume"),"compact":source("compact"),"preCompact":count("PreCompact"),"postCompact":count("PostCompact"),"sessionEnd":count("SessionEnd")},"hooks":rows,"thresholdPercent":threshold,"metrics":[seed_metrics,first,second,third],"exportShape":metadata});
    std::fs::write(output, serde_json::to_string_pretty(&result).unwrap()).unwrap();
    assert!(
        seed_ok && first_ok && second_ok && third_ok,
        "Native closure or anchor validation failed"
    );
    assert_eq!(
        (
            seed_compactions,
            first_compactions,
            second_compactions,
            third_compactions
        ),
        (0, 0, 1, 0)
    );
    assert!(
        result["metrics"][2]["contextTokens"].as_f64().unwrap() < used * 0.5,
        "Native compaction did not sufficiently reduce this synthetic history"
    );
    assert_eq!(
        (
            source("startup"),
            source("resume"),
            source("compact"),
            count("PreCompact"),
            count("PostCompact"),
            count("SessionEnd")
        ),
        (1, 3, 1, 1, 1, 4)
    );
    assert!(result["metrics"][2]["reportedCost"]
        .as_f64()
        .is_some_and(|v| v >= 0.0));
}
