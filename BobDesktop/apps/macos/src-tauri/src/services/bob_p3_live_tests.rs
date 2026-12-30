//! Explicitly opted-in integration validation in disposable workspaces only.
use super::*;
use crate::services::{
    bob_acp::{self, Config, Control},
    bob_acp_history::HistoryStore,
    checkpoints::{self, NativeHandle, Store},
    code_review,
};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

async fn turn(
    node: &str,
    bundle: &Path,
    key: &str,
    workspace: &Path,
    db: &crate::db::Database,
    history: &HistoryStore,
    resume: Option<String>,
    prompt: &str,
    capture: NativeHandle,
) -> (String, String) {
    let sandbox = crate::security::terminal_sandbox::TerminalSandbox::with_extra_reads(
        workspace,
        Path::new(node),
        &[],
    )
    .unwrap();
    history.restore_into(sandbox.home()).unwrap();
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
    let (stream, control) = bob_acp::start_with_checkpoint(
        child.stdout.take().unwrap(),
        child.stdin.take().unwrap(),
        Config {
            workspace: workspace.to_string_lossy().into_owned(),
            mode: "agent".into(),
            resume,
            prompt: prompt.into(),
            display: Some(prompt.into()),
        },
        Some(capture),
    );
    let mut answer = String::new();
    let mut native = String::new();
    let mut success = false;
    let completed = tokio::time::timeout(Duration::from_secs(90), async {
        let mut lines = BufReader::new(stream).lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            let event: Value = serde_json::from_str(&line).unwrap();
            if event["type"] == "acp_session" {
                native = event["rootTaskId"].as_str().unwrap().into();
            }
            if event["type"] == "acp_permission" {
                let tool = &event["params"]["toolCall"];
                let target = tool["rawInput"]
                    .get("path")
                    .or_else(|| tool["rawInput"].get("file_path"))
                    .or_else(|| tool["rawInput"].get("filePath"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let allow = tool["kind"] == "read"
                    || (tool["kind"] == "edit"
                        && Path::new(target)
                            .file_name()
                            .is_some_and(|p| p == "code.txt"));
                control
                    .send(Control::Permission {
                        id: event["approvalId"].as_str().unwrap().into(),
                        approved: allow,
                    })
                    .await
                    .unwrap();
            }
            if event["event"] == "content-block-delta" {
                if let Some(text) = event["delta"]["text"].as_str() {
                    answer.push_str(text);
                }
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
    history.save_from(db, "live", sandbox.home()).unwrap();
    assert!(
        completed && success,
        "Live ACP turn failed (no credential or raw response logged)"
    );
    (native, answer)
}

#[tokio::test]
#[ignore = "Live IBM P3 validation. Explicit BOB_WORK_ACP_OFFICIAL_BUNDLE, BOB_WORK_NATIVE_PROBE_NODE and BOB_WORK_P3_LIVE_RESULT required. Four bounded calls in temporary projects."]
async fn live_p3_review_restore_and_resume_preserves_personal_edits() {
    let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
    let bundle = std::env::var("BOB_WORK_ACP_OFFICIAL_BUNDLE").unwrap();
    let output = std::env::var("BOB_WORK_P3_LIVE_RESULT").unwrap();
    let storage = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let home = dirs::home_dir().unwrap();
    assert!(!home.join(".bobwork_secrets.json").exists());
    let vault = home.join("Library/Application Support/com.bobwork.desktop");
    for name in [".vault.key", "secrets.vault"] {
        std::fs::copy(vault.join(name), storage.path().join(name)).unwrap();
    }
    let service = BobService::new(storage.path());
    let key = crate::services::keychain::KeychainService::new()
        .get(SECRET_IBM_API)
        .unwrap()
        .map(zeroize::Zeroizing::new)
        .expect("Saved IBM credential required");
    let copied = workspace.path().join("official-bob.mjs");
    std::fs::copy(&bundle, &copied).unwrap();
    std::fs::create_dir(workspace.path().join(".bob")).unwrap();
    std::fs::write(workspace.path().join(".bob/settings.json"),json!({"isCommandSecurityEnabled":true,"session":{"maxTurns":5,"maxCost":0.3},"approval":{"autoApprovalEnabled":true,"allowed_permissions":["read","todo","skill"]}}).to_string()).unwrap();
    std::fs::write(workspace.path().join("code.txt"), "ORIGINAL\n").unwrap();
    let db = crate::db::Database::new_in_memory().unwrap();
    db.run_migrations().unwrap();
    db.connection().execute_batch("INSERT INTO conversations(id,title,date) VALUES ('live','P3 validation','2026-12-29'); INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES ('seed','live','user','Remember P3_BASE_731','1'),('answer','live','assistant','OK','2');").unwrap();
    let history = HistoryStore::new(storage.path(), "live").unwrap();
    let mut result = json!({"nativeCheckpoint":false,"nativeFileProof":false,"manualEditPreserved":false,"filesAndConversationRestored":false,"nativeForkResumed":false,"readOnlyReview":false});
    std::fs::write(&output, result.to_string()).unwrap();
    let (native,_)=turn(&node,&copied,&key,workspace.path(),&db,&history,None,"Ne lance aucun outil. Mémorise le code de test P3_BASE_731 pour cette conversation et réponds simplement OK.",Default::default()).await;
    db.connection().execute_batch("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES ('edit','live','user','Write P3_UNDONE_842 to code.txt','3');").unwrap();
    let store = Store::new(storage.path(), "live").unwrap();
    let checkpoint = store
        .begin(&db, "live", "edit", None, workspace.path())
        .unwrap();
    let capture: NativeHandle = Default::default();
    let (second,_)=turn(&node,&copied,&key,workspace.path(),&db,&history,Some(native),"Lis code.txt puis utilise l’outil de fichiers pour remplacer son contenu par exactement P3_UNDONE_842 suivi d’un saut de ligne. Ne lance aucune commande, ne crée aucun autre fichier, ne crée aucun sous-agent.",capture.clone()).await;
    assert_eq!(
        std::fs::read_to_string(workspace.path().join("code.txt")).unwrap(),
        "P3_UNDONE_842\n"
    );
    result["nativeCheckpoint"] =
        json!(capture
            .lock()
            .unwrap()
            .snapshot
            .as_ref()
            .is_some_and(|v| v.to_string().contains("P3_BASE_731")
                && !v.to_string().contains("P3_UNDONE_842")));
    store
        .finish(
            &db,
            &checkpoint,
            std::mem::take(&mut *capture.lock().unwrap()),
        )
        .unwrap();
    db.connection().execute_batch("INSERT INTO messages(id,conversation_id,author,content,created_at) VALUES ('reply','live','assistant','Updated','4');").unwrap();
    let preview = store.preview(&db, "live", "edit").unwrap();
    result["nativeFileProof"] = json!(preview.available && preview.files.len() == 1);
    std::fs::write(&output, result.to_string()).unwrap();
    assert!(
        preview.available,
        "Native diff proof did not match: {:?} {:?}",
        preview.reason, preview.files
    );
    std::fs::write(workspace.path().join("code.txt"), "MY PERSONAL EDIT\n").unwrap();
    let refused = store.apply_prepared(&db, "live", &preview.id).is_err();
    result["manualEditPreserved"] = json!(
        refused
            && std::fs::read_to_string(workspace.path().join("code.txt")).unwrap()
                == "MY PERSONAL EDIT\n"
    );
    // Reset only this disposable fixture to Bob's version to validate successful restoration too.
    std::fs::write(workspace.path().join("code.txt"), "P3_UNDONE_842\n").unwrap();
    let preview = store.preview(&db, "live", "edit").unwrap();
    let restored = store.apply_prepared(&db, "live", &preview.id).unwrap();
    result["filesAndConversationRestored"] = json!(
        restored.deleted_messages == 2
            && std::fs::read_to_string(workspace.path().join("code.txt")).unwrap() == "ORIGINAL\n"
    );
    let token = crate::services::task::TaskService::new()
        .latest_resumable_shell_task_id(&db, "live")
        .unwrap()
        .unwrap();
    let capture: NativeHandle = Default::default();
    capture.lock().unwrap().restore =
        checkpoints::take_restore_context(&db, "live", Some(&token)).unwrap();
    let (third,answer)=turn(&node,&copied,&key,workspace.path(),&db,&history,None,"Ne lance aucun outil. Quel code de test ai-je demandé de mémoriser dans cette conversation ? Réponds uniquement avec ce code.",capture).await;
    result["nativeForkResumed"] = json!(
        third != second
            && answer.contains("P3_BASE_731")
            && !answer.contains("P3_UNDONE_842")
            && std::fs::read_to_string(workspace.path().join("code.txt")).unwrap() == "ORIGINAL\n"
    );
    std::fs::write(&output, result.to_string()).unwrap();

    validate_review(&service, &bundle, &node, &output, &mut result).await;
    for field in [
        "nativeCheckpoint",
        "nativeFileProof",
        "manualEditPreserved",
        "filesAndConversationRestored",
        "nativeForkResumed",
        "readOnlyReview",
    ] {
        assert_eq!(result[field], true, "Failed P3 validation: {field}");
    }
}

async fn validate_review(
    service: &BobService,
    bundle: &str,
    node: &str,
    output: &str,
    result: &mut Value,
) {
    let runtime = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("/usr/bin/git")
            .current_dir(repo.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null"
            ])
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "P3 Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.path().join("average.js"),"export function average(values) {\n  if (values.length === 0) return 0;\n  return values.reduce((sum, n) => sum + n, 0) / values.length;\n}\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "base"]);
    let changed="export function average(values) {\n  if (values.length === 0) return 0;\n  return values.reduce((sum, n) => sum + n, 0) / (values.length - 1);\n}\n";
    std::fs::write(repo.path().join("average.js"), changed).unwrap();
    let prepared = code_review::prepare(repo.path(), "refs/heads/main", true).unwrap();
    let runtime_bundle = runtime.path().join("bob.mjs");
    std::fs::copy(&bundle, &runtime_bundle).unwrap();
    let runtime_node = runtime.path().join("node");
    std::fs::copy(node, &runtime_node).unwrap();
    let wrapper = runtime.path().join("bob.js");
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexec {} {} \"$@\"\n",
            quote(&runtime_node.to_string_lossy()),
            quote(&runtime_bundle.to_string_lossy())
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    *service.bob_path.lock().unwrap() = Some(wrapper.to_string_lossy().into_owned());
    let index = std::fs::read(repo.path().join(".git/index")).unwrap();
    let response = service
        .review_code_prompt("live-p3", &prepared.prompt)
        .await
        .expect("Live read-only review failed");
    let review = code_review::finish(prepared.review, &response).unwrap();
    result["readOnlyReview"] = json!(
        !review.findings.is_empty()
            && review.rejected_findings == 0
            && review
                .findings
                .iter()
                .all(|f| f.path == "average.js" && f.line > 0 && f.line <= 4)
            && std::fs::read_to_string(repo.path().join("average.js")).unwrap() == changed
            && std::fs::read(repo.path().join(".git/index")).unwrap() == index
    );
    result["reviewFindingCount"] = json!(review.findings.len());
    std::fs::write(&output, result.to_string()).unwrap();
}

#[tokio::test]
#[ignore = "Live IBM read-only code review probe; same explicit environment as the full P3 validation."]
async fn live_p3_read_only_review() {
    let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
    let bundle = std::env::var("BOB_WORK_ACP_OFFICIAL_BUNDLE").unwrap();
    let output = std::env::var("BOB_WORK_P3_LIVE_RESULT").unwrap();
    let home = dirs::home_dir().unwrap();
    assert!(!home.join(".bobwork_secrets.json").exists());
    let storage = tempfile::tempdir().unwrap();
    for name in [".vault.key", "secrets.vault"] {
        std::fs::copy(
            home.join("Library/Application Support/com.bobwork.desktop")
                .join(name),
            storage.path().join(name),
        )
        .unwrap();
    }
    let service = BobService::new(storage.path());
    let mut result: Value = std::fs::read(&output).ok()
        .and_then(|bytes|serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(||json!({}));
    validate_review(&service, &bundle, &node, &output, &mut result).await;
    assert_eq!(result["readOnlyReview"], true);
}
