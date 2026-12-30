//! One owner for compaction, private native metadata, and at-most-once
//! BobWork hook claims. Exported conversation text never enters telemetry.
use crate::{
    db::Database,
    error::{AppError, AppResult},
    services::plugin_extensions::PreparedPluginHook,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS bob_hook_runs (
 run_key TEXT NOT NULL,phase TEXT NOT NULL,hook_key TEXT NOT NULL,
 state TEXT NOT NULL,started_at TEXT NOT NULL,finished_at TEXT,
 PRIMARY KEY(run_key,phase,hook_key)
);
CREATE TABLE IF NOT EXISTS bob_native_compactions (
 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
 native_session_id TEXT NOT NULL,compaction_key TEXT NOT NULL,created_at TEXT NOT NULL,
 PRIMARY KEY(conversation_id,native_session_id,compaction_key)
);
"#;

pub fn native_compaction(version: Option<&str>) -> bool {
    let Some(version) = version else {
        return false;
    };
    let number = version.trim().trim_start_matches('v');
    let mut parts = number.split('.');
    matches!((parts.next().and_then(|v|v.parse::<u64>().ok()),parts.next().and_then(|v|v.parse::<u64>().ok())),(Some(major),Some(minor)) if major>2||(major==2&&minor>=2))
}
/// An unavailable version is not evidence that the legacy helper is safe.
pub fn legacy_compaction(version: Option<&str>) -> bool {
    let Some(version) = version else {
        return false;
    };
    let mut parts = version.trim().trim_start_matches('v').split('.');
    matches!((parts.next().and_then(|v|v.parse::<u64>().ok()),parts.next().and_then(|v|v.parse::<u64>().ok())),(Some(major),Some(minor)) if major==1||(major==2&&minor<2))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionPolicy {
    pub enabled: bool,
    pub threshold: f64,
}
impl Default for CompactionPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold: 0.85,
        }
    }
}
impl CompactionPolicy {
    pub fn apply(&self, settings: &mut Value, manual: bool) {
        if !settings["session"].is_object() {
            settings["session"] = json!({});
        }
        settings["session"]["autoCompact"] = json!(self.enabled && !manual);
        let threshold = if self.threshold.is_finite() {
            self.threshold.clamp(0.01, 0.99)
        } else {
            0.85
        };
        settings["session"]["compactionThresholdPercent"] = json!(threshold * 100.0);
    }
}

/// Only private profiles can be changed per run. The shared IBM SSO directory
/// contains refreshable secrets and must stay owned by the native client.
pub fn configure_private_profile(
    home: &std::path::Path,
    source_home: Option<&std::path::Path>,
    policy: Option<&CompactionPolicy>,
    manual: bool,
    overlay: &Value,
) -> AppResult<()> {
    let directory = home.join(".bob/settings");
    std::fs::create_dir_all(&directory)?;
    if !directory.canonicalize()?.starts_with(home.canonicalize()?) {
        return Err(AppError::Security(
            "Le profil IBM partagé ne peut pas être modifié pour une seule session.".into(),
        ));
    }
    let target = directory.join("settings.json");
    if target
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err(AppError::Security(
            "Lien de configuration natif refusé.".into(),
        ));
    }
    let source = source_home.map(|h| h.join(".bob/settings/settings.json"));
    let mut settings = if target.exists() {
        serde_json::from_slice::<Value>(&std::fs::read(&target)?)?
    } else if let Some(source) = source.filter(|p| p.is_file()) {
        serde_json::from_slice::<Value>(&std::fs::read(source)?)?
    } else {
        json!({})
    };
    if !settings.is_object() {
        return Err(AppError::ValidationFailed(
            "Configuration native IBM invalide.".into(),
        ));
    }
    // Do not clone old plaintext API credentials into a new profile.
    for key in ["apiKey", "api_key", "accessToken", "refreshToken"] {
        settings.as_object_mut().unwrap().remove(key);
    }
    fn merge(target: &mut Value, patch: &Value) {
        if let (Some(target), Some(patch)) = (target.as_object_mut(), patch.as_object()) {
            for (key, value) in patch {
                if value.is_object() {
                    let target = target.entry(key).or_insert_with(|| json!({}));
                    if !target.is_object() {
                        *target = json!({});
                    }
                    merge(target, value);
                } else {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
    }
    merge(&mut settings, overlay);
    if let Some(policy) = policy {
        policy.apply(&mut settings, manual);
    }
    use std::io::Write;
    let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
    temporary.write_all(&serde_json::to_vec_pretty(&settings)?)?;
    temporary
        .persist(&target)
        .map_err(|e| AppError::Io(e.error.to_string()))?;
    Ok(())
}

pub fn effective_policy(home: Option<&std::path::Path>, configured: bool) -> Value {
    let settings = home
        .and_then(|h| std::fs::read(h.join(".bob/settings/settings.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    json!({"owner":"bob","configuredByBobWork":configured,"autoCompact":settings.as_ref().and_then(|s|s.pointer("/session/autoCompact")).and_then(Value::as_bool).unwrap_or(true),"thresholdPercent":settings.as_ref().and_then(|s|s.pointer("/session/compactionThresholdPercent")).and_then(Value::as_f64).unwrap_or(90.0)})
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && *n >= 0.0)
}
fn delta(after: Option<f64>, before: Option<f64>) -> Option<f64> {
    let (a, b) = (after?, before?);
    (a >= b).then_some(a - b)
}
#[derive(Clone, Debug, Default)]
pub struct NativeMetadata {
    valid: bool,
    totals: BTreeMap<String, f64>,
    summaries: BTreeSet<String>,
    pub message_count: usize,
}
impl NativeMetadata {
    pub fn from_export(value: &Value) -> Self {
        if value["version"] != 1 {
            return Self::default();
        }
        let Some(tasks) = value["tasks"].as_array() else {
            return Self::default();
        };
        let mut out = Self {
            valid: true,
            ..Default::default()
        };
        // _bob/task/export contains the root task. Do not add child totals to
        // a parent total that may already contain delegated costs.
        if let Some(root) = tasks.first() {
            let costs = &root["task"]["costs"];
            for key in [
                "cost",
                "input",
                "output",
                "cacheRead",
                "cacheWrite",
                "contextTokens",
            ] {
                if let Some(value) = number(&costs[key]) {
                    out.totals.insert(key.into(), value);
                }
            }
            for message in root["messages"].as_array().into_iter().flatten() {
                out.message_count += 1;
                let data = message.get("data").unwrap_or(message);
                let meta = &data["_meta"];
                if meta["summary"] == true {
                    if let Some(id) = message["id"].as_str().or_else(|| data["id"].as_str()) {
                        out.summaries.insert(id.into());
                    }
                }
            }
        }
        out
    }
}

pub struct TurnTelemetry {
    baseline: NativeMetadata,
    latest_cost: Option<f64>,
    currency: Option<String>,
    context_tokens: Option<u64>,
    context_window: Option<u64>,
    seen_compactions: BTreeSet<String>,
    started: std::time::Instant,
    structured_completed: usize,
}
impl Default for TurnTelemetry {
    fn default() -> Self {
        Self {
            baseline: NativeMetadata::default(),
            latest_cost: None,
            currency: None,
            context_tokens: None,
            context_window: None,
            seen_compactions: BTreeSet::new(),
            started: std::time::Instant::now(),
            structured_completed: 0,
        }
    }
}
impl TurnTelemetry {
    pub fn baseline(&mut self, value: &Value) {
        let mut baseline = NativeMetadata::from_export(value);
        if !baseline.totals.contains_key("cost") {
            if let Some(cost) = self.baseline.totals.get("cost") {
                baseline.totals.insert("cost".into(), *cost);
            }
        }
        self.baseline = baseline;
    }
    pub fn usage(&mut self, update: &Value, before_prompt: bool) -> Value {
        let cost = number(&update["cost"]["amount"]);
        if before_prompt {
            if let Some(value) = cost {
                self.baseline.totals.insert("cost".into(), value);
            }
        } else if cost.is_some() {
            self.latest_cost = cost;
        }
        if let Some(currency) = update["cost"]["currency"].as_str() {
            self.currency = Some(currency.chars().take(24).collect());
        }
        self.context_tokens = update["used"].as_u64().or(self.context_tokens);
        self.context_window = update["size"]
            .as_u64()
            .filter(|v| *v > 0)
            .or(self.context_window);
        json!({"type":"cost","costs":{"cost":if before_prompt{None}else{delta(cost,self.baseline.totals.get("cost").copied())},"contextTokens":self.context_tokens,"contextWindow":self.context_window},"nativeTotals":{"cost":cost,"currency":self.currency},"_bobWork":{"source":"acp","scope":"turn","baseline":before_prompt}})
    }
    pub fn compaction_once(&mut self, key: &str) -> bool {
        let new = self.seen_compactions.insert(key.to_string());
        if new && key.ends_with(":completed") {
            self.structured_completed += 1;
        }
        new
    }
    pub fn finish(&mut self, value: Option<&Value>, native_session: &str) -> (Value, Vec<Value>) {
        let final_meta = value.map(NativeMetadata::from_export).unwrap_or_default();
        let cost = final_meta.totals.get("cost").copied().or(self.latest_cost);
        let mut compactions = vec![];
        if self.baseline.valid && final_meta.valid && self.structured_completed == 0 {
            for id in final_meta.summaries.difference(&self.baseline.summaries) {
                if self.seen_compactions.insert(id.clone()) {
                    compactions.push(json!({"compactionId":id,"nativeSessionId":native_session,"status":"completed","source":"native_export_metadata","owner":"bob"}));
                }
            }
        }
        let mut tokens = serde_json::Map::new();
        for (native, public) in [
            ("input", "inputTokens"),
            ("output", "outputTokens"),
            ("cacheRead", "cacheReadTokens"),
            ("cacheWrite", "cacheWriteTokens"),
        ] {
            if let Some(amount) = delta(
                final_meta.totals.get(native).copied(),
                self.baseline.totals.get(native).copied(),
            ) {
                tokens.insert(public.into(), json!(amount));
            }
        }
        let result = json!({"source":"bob_acp","scope":"turn","nativeSessionId":native_session,"reportedDurationMs":Value::Null,"harnessDurationMs":self.started.elapsed().as_millis() as u64,"tokens":tokens,"reportedCost":delta(cost,self.baseline.totals.get("cost").copied()),"nativeCumulativeCost":cost,"currency":self.currency,"contextTokens":self.context_tokens,"contextWindow":self.context_window,"nativeMetadataAvailable":final_meta.valid,"nativeMessageCount":final_meta.valid.then_some(final_meta.message_count),"completedCompactionsObserved":compactions.len()+self.structured_completed});
        (result, compactions)
    }
}

pub fn record_compaction(db: &Database, cid: &str, payload: &Value) -> AppResult<bool> {
    let session = payload["nativeSessionId"].as_str().unwrap_or_default();
    let key = payload["compactionId"].as_str().unwrap_or_default();
    if session.is_empty() || key.is_empty() {
        return Ok(false);
    }
    let changed=db.connection().execute("INSERT OR IGNORE INTO bob_native_compactions(conversation_id,native_session_id,compaction_key,created_at) VALUES (?1,?2,?3,?4)",rusqlite::params![cid,session,key,chrono::Utc::now().to_rfc3339()])?;
    if changed > 0 {
        crate::services::conversation::ConversationService::new()
            .mark_context_condensed(db, cid)?;
    }
    Ok(changed > 0)
}

pub fn hook_key(hook: &PreparedPluginHook) -> String {
    // Aliases pointing to the same command at the same boundary execute once.
    let bytes = serde_json::to_vec(&json!([hook.plugin_id, hook.runtime, hook.path, hook.args]))
        .unwrap_or_default();
    format!("{:x}", Sha256::digest(bytes))
}
pub fn boundary_hooks(hooks: &[PreparedPluginHook], event: &str) -> Vec<PreparedPluginHook> {
    let legacy = match event {
        "session_start" | "session_resume" => "before_task",
        "session_end" => "after_task",
        "session_error" | "session_cancelled" => "task_error",
        _ => event,
    };
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    for hook in hooks
        .iter()
        .filter(|h| {
            h.event == event
                || matches!(event, "session_error" | "session_cancelled")
                    && h.event == "session_end"
        })
        .chain(hooks.iter().filter(|h| h.event == legacy))
    {
        if seen.insert(hook_key(hook)) {
            result.push(hook.clone());
        }
    }
    result
}
pub fn hook_event_environment(event: &str, lifecycle: Option<&str>) -> Vec<(String, String)> {
    let mut environment = vec![("BOB_WORK_EVENT".into(), event.into())];
    if let Some(lifecycle) = lifecycle {
        environment.push(("BOB_WORK_LIFECYCLE_EVENT".into(), lifecycle.into()));
        environment.push((
            "BOB_WORK_OUTCOME".into(),
            match lifecycle {
                "session_end" => "success",
                "session_cancelled" => "cancelled",
                "session_error" => "error",
                _ => "pending",
            }
            .into(),
        ));
    }
    environment
}

pub fn claim_hook(db: &Database, run: &str, phase: &str, key: &str) -> AppResult<bool> {
    let phase = if matches!(phase, "session_start" | "session_resume") {
        "open"
    } else {
        "close"
    };
    Ok(db.connection().execute("INSERT OR IGNORE INTO bob_hook_runs(run_key,phase,hook_key,state,started_at) VALUES (?1,?2,?3,'running',?4)",rusqlite::params![run,phase,key,chrono::Utc::now().to_rfc3339()])?>0)
}
pub fn finish_hook(db: &Database, run: &str, event: &str, key: &str, state: &str) -> AppResult<()> {
    let phase = if matches!(event, "session_start" | "session_resume") {
        "open"
    } else {
        "close"
    };
    db.connection().execute("UPDATE bob_hook_runs SET state=?1,finished_at=?2 WHERE run_key=?3 AND phase=?4 AND hook_key=?5",rusqlite::params![state,chrono::Utc::now().to_rfc3339(),run,phase,key])?;
    Ok(())
}
pub struct HookAttempt<'a> {
    db: &'a Database,
    run: String,
    event: String,
    key: String,
    finished: bool,
}
impl<'a> HookAttempt<'a> {
    pub fn claim(
        db: &'a Database,
        run: &str,
        event: &str,
        hook: &PreparedPluginHook,
    ) -> AppResult<Option<Self>> {
        let key = hook_key(hook);
        if !claim_hook(db, run, event, &key)? {
            return Ok(None);
        }
        Ok(Some(Self {
            db,
            run: run.into(),
            event: event.into(),
            key,
            finished: false,
        }))
    }
    pub fn finish(&mut self, success: bool) {
        let _ = finish_hook(
            self.db,
            &self.run,
            &self.event,
            &self.key,
            if success { "completed" } else { "failed" },
        );
        self.finished = true;
    }
}
impl Drop for HookAttempt<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = finish_hook(self.db, &self.run, &self.event, &self.key, "interrupted");
        }
    }
}

/// Preserve numeric native fields even when that version has no documented
/// unit mapping. Never manufacture a duration or token count from estimates.
pub fn headless_metrics(payload: &Value, harness_ms: u64) -> Value {
    let stats = &payload["stats"];
    let reported = stats
        .as_object()
        .map(|values| {
            values
                .iter()
                .filter(|(_, v)| number(v).is_some())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<serde_json::Map<_, _>>()
        })
        .unwrap_or_default();
    let duration = ["duration_ms", "execution_time_ms", "wall_time_ms"]
        .iter()
        .find_map(|k| number(&stats[*k]));
    let tokens = [
        ("input_tokens", "inputTokens"),
        ("output_tokens", "outputTokens"),
        ("cache_read_tokens", "cacheReadTokens"),
        ("cache_write_tokens", "cacheWriteTokens"),
    ]
    .into_iter()
    .filter_map(|(native, public)| number(&stats[native]).map(|v| (public.to_string(), json!(v))))
    .collect::<serde_json::Map<_, _>>();
    json!({"source":"bob_run","tokens":tokens,"scope":"turn","reportedDurationMs":duration,"harnessDurationMs":harness_ms,"nativeStats":reported,"reportedCost":crate::services::bob_usage::extract_session_cost(payload),"currency":stats.get("currency").and_then(Value::as_str)})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn export(cost: f64, input: u64, summary: bool) -> Value {
        json!({"version":1,"tasks":[{"task":{"costs":{"cost":cost,"input":input,"output":20,"cacheRead":2,"cacheWrite":3}},"messages":[{"id":"summary-private-id","role":"assistant","data":{"content":"PRIVATE_HISTORY","reasoning":"PRIVATE_REASONING","_meta":{"summary":summary}}}]}]})
    }
    fn hook(event: &str) -> PreparedPluginHook {
        PreparedPluginHook {
            plugin_id: "test".into(),
            manifest: json!({}),
            id: event.into(),
            name: "test".into(),
            event: event.into(),
            runtime: "binary".into(),
            path: "/test/hook".into(),
            bundle_dir: "/test".into(),
            args: vec![],
            required: false,
            timeout_seconds: 5,
        }
    }
    fn database() -> Database {
        let db = Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        db.connection()
            .execute_batch(
                "INSERT INTO conversations(id,title,date) VALUES ('c','Test','2026-12-29');",
            )
            .unwrap();
        db
    }
    #[test]
    fn unknown_version_never_enables_a_second_compaction_owner() {
        assert!(!legacy_compaction(None));
        assert!(!legacy_compaction(Some("unknown")));
        assert!(!legacy_compaction(Some("2.2.0")));
        assert!(!legacy_compaction(Some("3.0")));
        assert!(legacy_compaction(Some("2.0.7")));
    }

    #[test]
    fn legacy_hook_environment_is_preserved_with_explicit_new_lifecycle() {
        let old = hook_event_environment("before_task", Some("session_resume"));
        assert!(old.contains(&("BOB_WORK_EVENT".into(), "before_task".into())));
        assert!(old.contains(&("BOB_WORK_LIFECYCLE_EVENT".into(), "session_resume".into())));
        assert_eq!(
            hook_event_environment("after_task", None),
            vec![("BOB_WORK_EVENT".to_string(), "after_task".to_string())]
        );
        assert!(
            hook_event_environment("task_error", Some("session_cancelled"))
                .contains(&("BOB_WORK_OUTCOME".into(), "cancelled".into()))
        );
    }

    #[test]
    fn private_native_profile_preserves_source_and_applies_real_runtime_policy() {
        let source = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let directory = source.path().join(".bob/settings");
        std::fs::create_dir_all(&directory).unwrap();
        let original=json!({"provider":"harness","apiKey":"old-private-value","session":{"autoCompact":true,"compactionThresholdPercent":90,"model":"keep-model"},"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"true"}]}]}}).to_string();
        std::fs::write(directory.join("settings.json"), &original).unwrap();
        configure_private_profile(
            private.path(),
            Some(source.path()),
            Some(&CompactionPolicy {
                enabled: false,
                threshold: 0.8,
            }),
            false,
            &json!({"session":{"maxTurns":4}}),
        )
        .unwrap();
        let actual: Value = serde_json::from_slice(
            &std::fs::read(private.path().join(".bob/settings/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(actual["session"]["autoCompact"], false);
        assert_eq!(actual["session"]["compactionThresholdPercent"], 80.0);
        assert_eq!(actual["session"]["model"], "keep-model");
        assert_eq!(actual["session"]["maxTurns"], 4);
        assert!(actual.get("apiKey").is_none());
        assert!(actual["hooks"]["SessionStart"].is_array());
        assert_eq!(
            std::fs::read_to_string(directory.join("settings.json")).unwrap(),
            original
        );
        assert_eq!(
            effective_policy(Some(private.path()), true)["autoCompact"],
            false
        );
    }
    #[cfg(unix)]
    #[test]
    fn shared_native_settings_are_never_changed_by_private_configuration() {
        let source = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let directory = source.path().join(".bob/settings");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("settings.json"), "{}").unwrap();
        std::fs::create_dir_all(private.path().join(".bob")).unwrap();
        std::os::unix::fs::symlink(&directory, private.path().join(".bob/settings")).unwrap();
        assert!(configure_private_profile(
            private.path(),
            None,
            Some(&CompactionPolicy::default()),
            false,
            &json!({})
        )
        .is_err());
        assert_eq!(
            std::fs::read_to_string(directory.join("settings.json")).unwrap(),
            "{}"
        );
    }
    #[test]
    fn native_compaction_is_single_owner_from_22() {
        for version in ["2.2", "2.2.0", "v2.3.1", "3.0"] {
            assert!(native_compaction(Some(version)));
        }
        for version in ["2.1.9", "2.0.7", "unknown"] {
            assert!(!native_compaction(Some(version)));
        }
        assert!(!native_compaction(None));
    }
    #[test]
    fn policy_preserves_settings_and_disables_automatic_for_manual_request() {
        let mut settings = json!({"mcp":{"keep":true}});
        let policy = CompactionPolicy {
            enabled: true,
            threshold: 0.85,
        };
        policy.apply(&mut settings, false);
        assert_eq!(settings["session"]["autoCompact"], true);
        assert_eq!(settings["session"]["compactionThresholdPercent"], 85.0);
        policy.apply(&mut settings, true);
        assert_eq!(settings["session"]["autoCompact"], false);
        assert_eq!(settings["mcp"]["keep"], true);
    }
    #[test]
    fn cumulative_cost_is_a_turn_delta_on_resume() {
        let mut telemetry = TurnTelemetry::default();
        telemetry.baseline(&export(10.0, 100, false));
        let update = telemetry.usage(
            &json!({"used":1000,"size":10000,"cost":{"amount":10.3,"currency":"XXX"}}),
            false,
        );
        assert!((update["costs"]["cost"].as_f64().unwrap() - 0.3).abs() < 1e-9);
        let (report, _) = telemetry.finish(Some(&export(10.3, 150, false)), "native");
        assert!((report["reportedCost"].as_f64().unwrap() - 0.3).abs() < 1e-9);
        assert_eq!(report["tokens"]["inputTokens"], 50.0);
        assert_eq!(report["currency"], "XXX");
        assert!(report["reportedDurationMs"].is_null());
    }
    #[test]
    fn missing_baseline_and_decreased_counters_are_unavailable() {
        let mut t = TurnTelemetry::default();
        let (report, _) = t.finish(Some(&export(3.0, 100, false)), "n");
        assert!(report["reportedCost"].is_null());
        assert_eq!(report["tokens"], json!({}));
        t.baseline(&export(10.0, 200, false));
        let (report, _) = t.finish(Some(&export(3.0, 100, false)), "n");
        assert!(report["reportedCost"].is_null());
        assert!(report["tokens"]["inputTokens"].is_null());
    }
    #[test]
    fn export_metadata_never_discloses_history_and_dedupes_summary() {
        let mut t = TurnTelemetry::default();
        t.baseline(&export(1.0, 100, false));
        let (report, events) = t.finish(Some(&export(2.0, 200, true)), "n");
        assert_eq!(events.len(), 1);
        assert!(!json!([report, events]).to_string().contains("PRIVATE"));
        assert!(t.finish(Some(&export(2.0, 200, true)), "n").1.is_empty());
    }
    #[test]
    fn existing_summary_and_structured_completion_are_not_reported_again() {
        let mut t = TurnTelemetry::default();
        t.baseline(&export(1.0, 100, true));
        assert!(t.finish(Some(&export(2.0, 200, true)), "n").1.is_empty());
        let mut t = TurnTelemetry::default();
        t.baseline(&export(1.0, 100, false));
        assert!(t.compaction_once("c:completed"));
        assert!(!t.compaction_once("c:completed"));
        assert!(t.finish(Some(&export(2.0, 200, true)), "n").1.is_empty());
    }
    #[test]
    fn hook_aliases_execute_once_and_keep_legacy_event() {
        let hooks = vec![
            hook("before_task"),
            hook("session_resume"),
            hook("session_start"),
        ];
        let selected = boundary_hooks(&hooks, "session_resume");
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].event, "session_resume");
        assert_eq!(
            boundary_hooks(&[hook("before_task")], "session_resume")[0].event,
            "before_task"
        );
        assert_eq!(
            boundary_hooks(&[hook("after_task"), hook("session_end")], "session_end").len(),
            1
        );
    }
    #[test]
    fn closure_aliases_do_not_rerun_same_command_on_error() {
        let db = database();
        let hook = hook("session_end");
        let mut attempt = HookAttempt::claim(&db, "run", "session_end", &hook)
            .unwrap()
            .unwrap();
        attempt.finish(true);
        assert!(HookAttempt::claim(&db, "run", "session_cancelled", &hook)
            .unwrap()
            .is_none());
        assert!(HookAttempt::claim(&db, "next-run", "session_end", &hook)
            .unwrap()
            .is_some());
    }
    #[test]
    fn interrupted_hook_claim_is_durable_and_not_replayed() {
        let db = database();
        let hook = hook("before_task");
        drop(
            HookAttempt::claim(&db, "run", "session_resume", &hook)
                .unwrap()
                .unwrap(),
        );
        let state: String = db
            .connection()
            .query_row(
                "SELECT state FROM bob_hook_runs WHERE run_key='run'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(state, "interrupted");
        assert!(HookAttempt::claim(&db, "run", "session_start", &hook)
            .unwrap()
            .is_none());
    }
    #[test]
    fn optional_failure_is_recorded_as_failed() {
        let db = database();
        let hook = hook("session_start");
        let mut attempt = HookAttempt::claim(&db, "run", "session_start", &hook)
            .unwrap()
            .unwrap();
        attempt.finish(false);
        let state: String = db
            .connection()
            .query_row(
                "SELECT state FROM bob_hook_runs WHERE run_key='run'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(state, "failed");
    }
    #[test]
    fn native_compaction_database_deduplication() {
        let db = database();
        let event = json!({"nativeSessionId":"n","compactionId":"s"});
        assert!(record_compaction(&db, "c", &event).unwrap());
        assert!(!record_compaction(&db, "c", &event).unwrap());
        assert!(!record_compaction(&db, "c", &json!({})).unwrap());
        let count: i64 = db
            .connection()
            .query_row("SELECT count(*) FROM bob_native_compactions", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(count, 1);
    }
    #[test]
    fn headless_duration_uses_only_reported_fields() {
        let report = headless_metrics(
            &json!({"stats":{"duration_ms":42,"session_costs":0.12,"tool_calls":3,"text":"PRIVATE"}}),
            80,
        );
        assert_eq!(report["reportedDurationMs"], 42.0);
        assert_eq!(report["harnessDurationMs"], 80);
        assert_eq!(report["reportedCost"], 0.12);
        assert!(!report.to_string().contains("PRIVATE"));
        assert!(
            headless_metrics(&json!({"stats":{"tool_calls":2}}), 80)["reportedDurationMs"]
                .is_null()
        );
    }
}
