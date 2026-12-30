//! Bob Shell protections. Whole-process Seatbelt and Bob's command sandbox
//! have different scopes and cannot share the current loopback/socket policy.
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Per-workspace policies must not be overwritten by a second chat or helper
/// while the first Shell is running. Subagents share the owning Shell's lease.
pub struct WorkspacePolicyLease {
    _file: std::fs::File,
}
impl WorkspacePolicyLease {
    pub fn acquire(workspace: &Path) -> AppResult<Self> {
        let directory = workspace.join(".bob");
        std::fs::create_dir_all(&directory)?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(".bob-work-execution.lock"))?;
        file.try_lock().map_err(|_|AppError::PermissionDenied("Une autre tâche Bob utilise les permissions de ce projet. Attendez sa fin avant de relancer cette tâche.".into()))?;
        Ok(Self { _file: file })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BobProtectionOptions {
    /// macos remains the default for existing installations and other engines.
    #[serde(default)]
    pub prefer_native_sandbox: bool,
    #[serde(default = "yes")]
    pub web_enabled: bool,
    #[serde(default)]
    pub project_read_paths: Vec<String>,
}
fn yes() -> bool {
    true
}
impl Default for BobProtectionOptions {
    fn default() -> Self {
        Self {
            prefer_native_sandbox: false,
            web_enabled: true,
            project_read_paths: vec![],
        }
    }
}

impl BobProtectionOptions {
    pub fn for_run(
        settings: &crate::models::settings::AppSettings,
        project: Option<&crate::models::project::Project>,
    ) -> Self {
        Self {
            prefer_native_sandbox: settings.bob_sandbox_engine == "native",
            web_enabled: settings.web_enabled,
            project_read_paths: project.map(|p| p.allowed_files.clone()).unwrap_or_default(),
        }
    }
}

/// Shell 2.2 stores tasks in its HOME database. A task from the macOS
/// temporary HOME cannot be resumed after that HOME has been removed.
/// Read only: an absent/unknown store falls back to BobWork's own transcript.
pub fn shell_history_has_task(home: &Path, task_id: &str) -> bool {
    if task_id.trim().is_empty() {
        return false;
    }
    let directory = if std::env::var("NODE_ENV").as_deref() == Ok("development") {
        "dev-db"
    } else {
        "db"
    };
    let Ok(connection) = rusqlite::Connection::open_with_flags(
        home.join(".bob").join(directory).join("bob.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return false;
    };
    let _ = connection.busy_timeout(std::time::Duration::from_millis(50));
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1)",
            [task_id],
            |row| row.get(0),
        )
        .unwrap_or(false)
}

pub fn restore_conversation_context(
    db: &crate::db::Database,
    conversation_id: &str,
    prompt: &str,
    locale: crate::services::agent_locale::AppLocale,
) -> AppResult<String> {
    use crate::services::{agent_locale, conversation::ConversationService};
    let service = ConversationService::new();
    let state = service.context_state(db, conversation_id)?;
    let messages = service.get_messages(db, conversation_id)?;
    let mut context = String::new();
    if !state.summary.trim().is_empty() {
        context.push_str(agent_locale::label_conversation_summary(locale));
        context.push_str(":\n");
        context.push_str(&state.summary);
        context.push_str("\n\n");
    }
    for message in messages.iter().skip(messages.len().saturating_sub(8)) {
        let role = if message.author == "user" {
            agent_locale::history_role_user(locale)
        } else {
            "Bob"
        };
        context.push_str(&format!(
            "[{role}]: {}\n",
            message.content.chars().take(2_000).collect::<String>()
        ));
    }
    Ok(agent_locale::history_block(locale, &context, prompt))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectionPlan {
    pub command_security: bool,
    pub native_sandbox: bool,
    pub legacy_sandbox: bool,
    pub fallback_reason: Option<&'static str>,
}

impl ProtectionPlan {
    pub fn resolve(
        help: &str,
        sandbox: bool,
        prefer_native: bool,
        mcp: bool,
        visible_chrome: bool,
    ) -> Self {
        let compatible = help.contains("--sandbox");
        let fallback_reason = if sandbox && prefer_native {
            if !compatible {
                Some("native_sandbox_unavailable")
            } else if mcp || visible_chrome {
                Some("host_integrations_require_macos")
            } else {
                None
            }
        } else {
            None
        };
        let native_sandbox = sandbox && prefer_native && fallback_reason.is_none();
        Self {
            command_security: help.contains("--command-security"),
            native_sandbox,
            legacy_sandbox: sandbox && !native_sandbox,
            fallback_reason,
        }
    }

    pub fn arguments(&self, mode: &str) -> Vec<String> {
        let mut args = vec![];
        if self.command_security {
            args.push("--command-security".into());
        }
        if self.native_sandbox {
            args.push("--sandbox".into());
        }
        // Mode restrictions are prohibitions, independent of approval cards.
        if matches!(mode, "ask" | "quick_chat") {
            args.push("--disable-tool-groups=execute,edit,todo,mode".into());
        } else if matches!(mode, "plan" | "planning") {
            args.push("--disable-tool-groups=execute".into());
        }
        args
    }

    pub fn summary(&self, locale: crate::services::agent_locale::AppLocale) -> String {
        use crate::services::agent_locale::AppLocale;
        let (security, isolation, fallback) = match locale {
            AppLocale::Fr => (
                if self.command_security {
                    "Contrôle natif des commandes actif, sous-agents compris."
                } else {
                    "Contrôle natif des commandes indisponible dans cette version de Bob Shell."
                },
                if self.native_sandbox {
                    "Sandbox native des commandes active."
                } else if self.legacy_sandbox {
                    "Isolation macOS du processus Bob active."
                } else {
                    "Accès direct au disque sélectionné."
                },
                if self.fallback_reason.is_some() {
                    " L’isolation macOS est conservée pour rester compatible avec la version installée et les intégrations sélectionnées."
                } else {
                    ""
                },
            ),
            AppLocale::Es => (
                if self.command_security {
                    "Control nativo de comandos activo, incluidos los subagentes."
                } else {
                    "El control nativo de comandos no está disponible en esta versión de Bob Shell."
                },
                if self.native_sandbox {
                    "Sandbox nativa de comandos activa."
                } else if self.legacy_sandbox {
                    "Aislamiento macOS del proceso Bob activo."
                } else {
                    "Acceso directo al disco seleccionado."
                },
                if self.fallback_reason.is_some() {
                    " Se conserva el aislamiento macOS por compatibilidad con la versión y las integraciones seleccionadas."
                } else {
                    ""
                },
            ),
            AppLocale::En => (
                if self.command_security {
                    "Native command security is enabled, including subagents."
                } else {
                    "Native command security is unavailable in this Bob Shell version."
                },
                if self.native_sandbox {
                    "Native command sandbox enabled."
                } else if self.legacy_sandbox {
                    "Whole-process macOS isolation enabled."
                } else {
                    "Direct disk access selected."
                },
                if self.fallback_reason.is_some() {
                    " macOS isolation is retained for compatibility with the installed version and selected integrations."
                } else {
                    ""
                },
            ),
        };
        format!("{security} {isolation}{fallback}")
    }
}

/// Project policy lives at the native, documented workspace settings location.
/// Only these fields are accepted; per-tool sandbox bypasses remain disabled.
pub fn native_settings(
    workspace: &Path,
    options: &BobProtectionOptions,
    attachments: &[String],
) -> AppResult<Value> {
    let workspace = crate::security::terminal_sandbox::validate_workspace(workspace)?;
    let file = workspace.join(".bob/settings.json");
    let existing: Value = if file.exists() {
        serde_json::from_slice(&std::fs::read(file)?)?
    } else {
        json!({})
    };
    if !existing.is_object() {
        return Err(AppError::ValidationFailed(
            "Les réglages du projet doivent être un objet JSON.".into(),
        ));
    }
    let command = existing
        .pointer("/sandbox/command")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let domains = string_list(&command, "allowedDomains")?;
    let denied_domains = string_list(&command, "deniedDomains")?;
    for domain in domains.iter().chain(&denied_domains) {
        validate_domain(domain)?;
    }
    let mut reads = vec![workspace.to_string_lossy().into_owned()];
    if let Some(home) = dirs::home_dir() {
        for path in [
            home.join(".bob/skills"),
            home.join(".bob/runtimes"),
            home.join(".bob/resources"),
        ] {
            if path.exists() {
                reads.push(path.to_string_lossy().into_owned());
            }
        }
    }
    let configured_reads = string_list(&command, "allowRead")?;
    for path in options
        .project_read_paths
        .iter()
        .chain(attachments)
        .chain(configured_reads.iter())
    {
        let path = approved_path(&workspace, path)?;
        reads.push(path.to_string_lossy().into_owned());
    }
    reads.sort();
    reads.dedup();
    let mut writes = vec![];
    for path in string_list(&command, "allowWrite")? {
        // Extra writes are limited to this project. Out-of-project attachments
        // and project.allowed_files are read grants, not write grants.
        let path = approved_path(&workspace, &path)?;
        if !path.starts_with(&workspace) {
            return Err(AppError::PermissionDenied(
                "Une écriture native supplémentaire doit rester dans le dossier du projet.".into(),
            ));
        }
        writes.push(path.to_string_lossy().into_owned());
    }
    let mut denied_reads = vec![
        "/Users".to_string(),
        "/Volumes".into(),
        "/private/var/folders".into(),
        "/var/folders".into(),
        "/private/tmp".into(),
        "/tmp".into(),
        "/private/var/root".into(),
    ];
    denied_reads.extend(deny_paths(&workspace, string_list(&command, "denyRead")?)?);
    Ok(json!({
        "enabled": true, "workspaces": [workspace], "allowGitConfig": false,
        "command": {
            "allowedDomains": if !options.web_enabled { vec![] } else if command.get("allowedDomains").is_some() { domains } else { vec!["*".to_string()] },
            "deniedDomains": denied_domains, "strictAllowlist": true,
            "allowLocalBinding": false, "enableWeakerNetworkIsolation": false,
            "allowRead": reads, "allowWrite": writes, "denyRead": denied_reads,
            "denyWrite": deny_paths(&workspace, string_list(&command, "denyWrite")?)?,
        }
    }))
}

fn deny_paths(workspace: &Path, paths: Vec<String>) -> AppResult<Vec<String>> {
    paths
        .into_iter()
        .map(|value| {
            if value.is_empty() || value.contains('\0') {
                return Err(AppError::ValidationFailed(
                    "Une interdiction de fichier doit désigner un chemin.".into(),
                ));
            }
            let path = if let Some(relative) = value.strip_prefix("~/") {
                dirs::home_dir()
                    .ok_or_else(|| {
                        AppError::ValidationFailed("Dossier personnel introuvable.".into())
                    })?
                    .join(relative)
            } else if Path::new(&value).is_absolute() {
                PathBuf::from(value)
            } else {
                workspace.join(value)
            };
            Ok(path
                .canonicalize()
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned())
        })
        .collect()
}

/// Compatibility fallback must never discard an explicitly restricted native
/// network or file policy. Stop before launching tools in that case.
pub fn validate_fallback(
    workspace: Option<&Path>,
    options: &BobProtectionOptions,
    plan: &ProtectionPlan,
) -> AppResult<()> {
    if !options.prefer_native_sandbox || plan.fallback_reason.is_none() {
        return Ok(());
    }
    let mut restricted = !options.web_enabled;
    if let Some(workspace) = workspace {
        let path = workspace.join(".bob/settings.json");
        if path.exists() {
            let settings: Value = serde_json::from_slice(&std::fs::read(path)?)?;
            if let Some(command) = settings.pointer("/sandbox/command") {
                restricted |= [
                    "allowedDomains",
                    "deniedDomains",
                    "allowRead",
                    "denyRead",
                    "allowWrite",
                    "denyWrite",
                ]
                .iter()
                .any(|key| command.get(key).is_some());
            }
        }
    }
    if restricted {
        return Err(AppError::PermissionDenied("Les règles natives de fichiers ou de réseau du projet ne peuvent pas être appliquées avec cette version de Bob Shell ou les intégrations sélectionnées. La tâche est arrêtée sans élargir les permissions. Utilisez un Shell compatible et désactivez les intégrations incompatibles pour cette tâche.".into()));
    }
    Ok(())
}

fn string_list(object: &Value, key: &str) -> AppResult<Vec<String>> {
    match object.get(key) {
        None => Ok(vec![]),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value.as_str().map(str::to_owned).ok_or_else(|| {
                    AppError::ValidationFailed(format!(
                        "sandbox.command.{key} doit contenir uniquement du texte."
                    ))
                })
            })
            .collect(),
        _ => Err(AppError::ValidationFailed(format!(
            "sandbox.command.{key} doit être une liste."
        ))),
    }
}

fn validate_domain(domain: &str) -> AppResult<()> {
    if domain.is_empty()
        || domain.len() > 253
        || domain.contains(['/', '@', '\\'])
        || domain.chars().any(char::is_whitespace)
    {
        return Err(AppError::ValidationFailed("Utilisez des noms de domaine (éventuellement *.example.com), sans URL ni identifiants.".into()));
    }
    Ok(())
}

fn approved_path(workspace: &Path, value: &str) -> AppResult<PathBuf> {
    if value.is_empty() || value.contains(['*', '?', '[', ']']) {
        return Err(AppError::ValidationFailed(
            "Une autorisation de fichier doit désigner un chemin explicite existant.".into(),
        ));
    }
    let path = Path::new(value);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        workspace.join(path)
    }
    .canonicalize()?;
    if path.parent().is_none() || dirs::home_dir().as_ref() == Some(&path) {
        return Err(AppError::PermissionDenied(
            "Autorisez un fichier ou un sous-dossier précis.".into(),
        ));
    }
    Ok(path)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProtectionBlock {
    pub kind: String,
    pub reason: String,
    pub command: Option<String>,
}

pub fn blocked(value: &Value) -> Option<ProtectionBlock> {
    let text = value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string());
    let lower = text.to_lowercase();
    let kind = if lower.contains("command blocked by --command-security") {
        "command_security"
    } else if lower.contains("the sandbox blocked")
        || lower.contains("blocked by the bob sandbox")
        || lower.contains("<sandbox_violations>")
        || lower.contains("running a command outside the sandbox requires")
    {
        "native_sandbox"
    } else if lower.contains("limitations de la sandbox bob work")
        || lower.contains("limitations of the bob work sandbox")
    {
        "macos_sandbox"
    } else {
        return None;
    };
    let reason_text = value
        .get("reason")
        .or_else(|| value.get("error"))
        .or_else(|| value.get("output"))
        .or_else(|| value.get("result"))
        .and_then(Value::as_str)
        .or_else(|| value.as_str())
        .unwrap_or(&text);
    let reason = reason_text.chars().take(4000).collect();
    let command = value
        .get("command")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(ProtectionBlock {
        kind: kind.into(),
        reason,
        command,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODERN_HELP: &str = "--command-security --sandbox --disable-tool-groups";

    #[test]
    fn switching_sandbox_only_resumes_history_present_in_the_selected_home() {
        let home = tempfile::tempdir().unwrap();
        assert!(!shell_history_has_task(home.path(), "temporary-home-task"));
        assert!(!home.path().join(".bob").exists());
        let directory = if std::env::var("NODE_ENV").as_deref() == Ok("development") {
            "dev-db"
        } else {
            "db"
        };
        let store = home.path().join(".bob").join(directory).join("bob.db");
        std::fs::create_dir_all(store.parent().unwrap()).unwrap();
        let connection = rusqlite::Connection::open(&store).unwrap();
        connection.execute_batch("CREATE TABLE tasks (id TEXT PRIMARY KEY); INSERT INTO tasks VALUES ('retained-native-task');").unwrap();
        drop(connection);
        let before = std::fs::read(&store).unwrap();
        assert!(shell_history_has_task(home.path(), "retained-native-task"));
        assert!(!shell_history_has_task(home.path(), "temporary-home-task"));
        assert!(!shell_history_has_task(home.path(), "' OR 1=1 --"));
        assert_eq!(std::fs::read(store).unwrap(), before);
    }

    #[test]
    fn unavailable_shell_history_recovers_bobwork_summary_and_messages() {
        use crate::models::conversation::{AddMessageInput, CreateConversationInput};
        let db = crate::db::Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        let service = crate::services::conversation::ConversationService::new();
        let conversation = service
            .create(
                &db,
                CreateConversationInput {
                    project_id: None,
                    title: "Sandbox switch".into(),
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: None,
                },
            )
            .unwrap();
        service
            .save_context_summary(
                &db,
                &conversation.id,
                "Keep the agreed project settings.",
                &[],
                0,
            )
            .unwrap();
        for (author, content) in [
            ("user", "Continue the existing report."),
            ("assistant", "The draft is ready."),
        ] {
            service
                .add_message(
                    &db,
                    AddMessageInput {
                        conversation_id: conversation.id.clone(),
                        author: author.into(),
                        content: content.into(),
                        attachments: None,
                        sources: None,
                    },
                )
                .unwrap();
        }
        let restored = restore_conversation_context(
            &db,
            &conversation.id,
            "Now add the conclusion.",
            crate::services::agent_locale::AppLocale::En,
        )
        .unwrap();
        assert!(restored.contains("Keep the agreed project settings."));
        assert!(restored.contains("[User]: Continue the existing report."));
        assert!(restored.contains("[Bob]: The draft is ready."));
        assert!(restored.ends_with("Now add the conclusion."));
        assert_eq!(
            service.get_messages(&db, &conversation.id).unwrap().len(),
            2
        );
        assert!(restore_conversation_context(
            &db,
            "missing",
            "request",
            crate::services::agent_locale::AppLocale::En
        )
        .is_err());
    }

    #[test]
    fn macos_stays_the_default_and_native_requires_compatibility() {
        let defaults = BobProtectionOptions::default();
        assert!(!defaults.prefer_native_sandbox);
        assert!(defaults.web_enabled);
        let plan = ProtectionPlan::resolve(MODERN_HELP, true, false, false, false);
        assert!(plan.legacy_sandbox && plan.command_security && !plan.native_sandbox);
        let plan = ProtectionPlan::resolve("--command-security", true, true, false, false);
        assert!(plan.legacy_sandbox && !plan.native_sandbox);
        assert_eq!(plan.fallback_reason, Some("native_sandbox_unavailable"));
    }

    #[test]
    fn native_macos_and_direct_modes_never_stack_or_enable_bypass() {
        for sandbox in [false, true] {
            for prefer_native in [false, true] {
                let plan =
                    ProtectionPlan::resolve(MODERN_HELP, sandbox, prefer_native, false, false);
                assert!(!(plan.native_sandbox && plan.legacy_sandbox));
                let args = plan.arguments("agent");
                assert!(args.iter().any(|arg| arg == "--command-security"));
                assert_eq!(
                    args.iter().any(|arg| arg == "--sandbox"),
                    sandbox && prefer_native
                );
                assert!(!args.iter().any(|arg| arg.contains("bypass")));
            }
        }
    }

    #[test]
    fn mcp_and_visible_browser_keep_the_working_macos_boundary() {
        for (mcp, chrome) in [(true, false), (false, true), (true, true)] {
            let plan = ProtectionPlan::resolve(MODERN_HELP, true, true, mcp, chrome);
            assert!(plan.legacy_sandbox && !plan.native_sandbox);
            assert!(plan.command_security);
            assert_eq!(
                plan.fallback_reason,
                Some("host_integrations_require_macos")
            );
        }
    }

    #[test]
    fn fallback_never_silently_widens_an_explicit_project_policy() {
        let workspace = tempfile::tempdir().unwrap();
        let plan = ProtectionPlan::resolve(MODERN_HELP, true, true, true, false);
        let options = BobProtectionOptions {
            prefer_native_sandbox: true,
            ..Default::default()
        };
        assert!(validate_fallback(Some(workspace.path()), &options, &plan).is_ok());
        project_config(workspace.path(), json!({"allowedDomains":[]}));
        assert!(validate_fallback(Some(workspace.path()), &options, &plan).is_err());
        assert!(validate_fallback(
            None,
            &BobProtectionOptions {
                web_enabled: false,
                ..options
            },
            &plan
        )
        .is_err());
    }

    #[test]
    fn ask_and_plan_cannot_enable_execution_through_native_or_legacy_modes() {
        for native in [true, false] {
            let plan = ProtectionPlan::resolve(MODERN_HELP, true, native, false, false);
            for mode in ["ask", "quick_chat", "plan", "planning"] {
                let args = plan.arguments(mode);
                let groups = args
                    .iter()
                    .find(|arg| arg.starts_with("--disable-tool-groups="))
                    .unwrap();
                assert!(groups.contains("execute"));
                if matches!(mode, "ask" | "quick_chat") {
                    assert!(groups.contains("edit"));
                }
            }
        }
    }

    #[test]
    fn unsupported_versions_do_not_receive_new_flags() {
        let plan = ProtectionPlan::resolve("--format stream-json", true, true, false, false);
        assert!(!plan.command_security && !plan.native_sandbox && plan.legacy_sandbox);
        assert!(plan.arguments("agent").is_empty());
    }

    #[test]
    fn workspace_policies_are_exclusive_and_release_after_errors() {
        let workspace = tempfile::tempdir().unwrap();
        let first = WorkspacePolicyLease::acquire(workspace.path()).unwrap();
        assert!(WorkspacePolicyLease::acquire(workspace.path()).is_err());
        let another_project = tempfile::tempdir().unwrap();
        assert!(WorkspacePolicyLease::acquire(another_project.path()).is_ok());
        drop(first);
        assert!(WorkspacePolicyLease::acquire(workspace.path()).is_ok());
    }

    #[test]
    fn existing_settings_keep_macos_and_the_native_choice_round_trips() {
        let db = crate::db::Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        let service = crate::services::settings::SettingsService::new();
        let mut settings = service.get(&db).unwrap();
        assert_eq!(settings.bob_sandbox_engine, "macos");
        settings.bob_sandbox_engine = "native".into();
        settings.web_enabled = false;
        service.update_all(&db, &settings).unwrap();
        let restored = service.get(&db).unwrap();
        assert_eq!(restored.bob_sandbox_engine, "native");
        let options = BobProtectionOptions::for_run(&restored, None);
        assert!(options.prefer_native_sandbox && !options.web_enabled);
        service
            .update_key(&db, "bob_sandbox_engine", "unknown")
            .unwrap();
        assert_eq!(service.get(&db).unwrap().bob_sandbox_engine, "macos");
    }

    fn project_config(workspace: &Path, command: Value) {
        std::fs::create_dir_all(workspace.join(".bob")).unwrap();
        std::fs::write(
            workspace.join(".bob/settings.json"),
            serde_json::to_vec(&json!({"sandbox":{"command":command},"unrelated":"keep"})).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn native_policy_uses_project_domains_and_read_only_file_grants_without_mutating_settings() {
        let fixture = tempfile::tempdir().unwrap();
        let workspace = fixture.path().join("project");
        std::fs::create_dir(&workspace).unwrap();
        let attached = fixture.path().join("reference.txt");
        std::fs::write(&attached, "reference").unwrap();
        project_config(
            &workspace,
            json!({"allowedDomains":["example.com","*.example.org"],"deniedDomains":["private.example.org"]}),
        );
        let before = std::fs::read(workspace.join(".bob/settings.json")).unwrap();
        let options = BobProtectionOptions {
            project_read_paths: vec![attached.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let policy = native_settings(&workspace, &options, &[]).unwrap();
        assert_eq!(
            policy["command"]["allowedDomains"],
            json!(["example.com", "*.example.org"])
        );
        assert_eq!(policy["command"]["strictAllowlist"], true);
        assert_eq!(policy["command"]["allowLocalBinding"], false);
        assert!(policy["command"]["allowRead"]
            .as_array()
            .unwrap()
            .contains(&json!(attached.canonicalize().unwrap())));
        assert_eq!(policy["command"]["allowWrite"], json!([]));
        assert_eq!(
            before,
            std::fs::read(workspace.join(".bob/settings.json")).unwrap()
        );
    }

    #[test]
    fn disabling_web_overrides_project_network_permissions() {
        let workspace = tempfile::tempdir().unwrap();
        project_config(workspace.path(), json!({"allowedDomains":["*"]}));
        let options = BobProtectionOptions {
            web_enabled: false,
            ..Default::default()
        };
        let policy = native_settings(workspace.path(), &options, &[]).unwrap();
        assert_eq!(policy["command"]["allowedDomains"], json!([]));
        assert_eq!(policy["command"]["strictAllowlist"], true);
    }

    #[test]
    fn empty_project_allowlist_means_no_command_network_access() {
        let workspace = tempfile::tempdir().unwrap();
        project_config(workspace.path(), json!({"allowedDomains":[]}));
        let policy = native_settings(workspace.path(), &Default::default(), &[]).unwrap();
        assert_eq!(policy["command"]["allowedDomains"], json!([]));
    }

    #[test]
    fn invalid_project_configuration_and_external_write_grants_are_rejected() {
        let fixture = tempfile::tempdir().unwrap();
        let workspace = fixture.path().join("project");
        std::fs::create_dir(&workspace).unwrap();
        project_config(&workspace, json!({"allowedDomains":"*"}));
        assert!(native_settings(&workspace, &Default::default(), &[]).is_err());
        project_config(&workspace, json!({"allowWrite":[fixture.path()]}));
        assert!(native_settings(&workspace, &Default::default(), &[]).is_err());
        project_config(
            &workspace,
            json!({"allowedDomains":["https://example.com"]}),
        );
        assert!(native_settings(&workspace, &Default::default(), &[]).is_err());
        assert!(native_settings(Path::new("/"), &Default::default(), &[]).is_err());
    }

    #[test]
    fn structured_command_security_and_sandbox_blocks_keep_the_reason_and_command() {
        let payload = json!({"error":"Command blocked by --command-security: could not verify safety", "command":"printf hello"});
        let block = blocked(&payload).unwrap();
        assert_eq!(block.kind, "command_security");
        assert_eq!(block.command.as_deref(), Some("printf hello"));
        assert!(block.reason.contains("could not verify safety"));
        assert_eq!(
            blocked(&json!({"output":"The sandbox blocked network access to: example.com"}))
                .unwrap()
                .kind,
            "native_sandbox"
        );
        assert!(blocked(&json!({"output":"Normal command output"})).is_none());
        assert!(blocked(&json!({"error":"ordinary build failure"})).is_none());
    }

    #[test]
    #[ignore = "Uses the official Bob 2.2 sandbox runtime; set BOB_WORK_NATIVE_PROBE_MODULE and BOB_WORK_NATIVE_PROBE_NODE."]
    fn live_native_policy_allows_approved_access_and_confines_descendants() {
        use std::process::Command;
        use std::time::Duration;
        let module = std::env::var("BOB_WORK_NATIVE_PROBE_MODULE").unwrap();
        let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
        let fixture = tempfile::tempdir().unwrap();
        let workspace = fixture.path().join("project");
        std::fs::create_dir(&workspace).unwrap();
        let outside = fixture.path().join("private.txt");
        std::fs::write(&outside, "PRIVATE_CANARY").unwrap();
        let reference = fixture.path().join("reference.txt");
        std::fs::write(&reference, "APPROVED_REFERENCE").unwrap();
        std::fs::create_dir(workspace.join("confidential")).unwrap();
        std::fs::write(
            workspace.join("confidential/secret.txt"),
            "PROJECT_PRIVATE_CANARY",
        )
        .unwrap();
        project_config(
            &workspace,
            json!({"allowedDomains":["example.com"],"denyRead":["confidential"],"denyWrite":["protected.txt"]}),
        );
        let options = BobProtectionOptions {
            project_read_paths: vec![reference.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let policy = native_settings(&workspace, &options, &[]).unwrap();
        let run = |command: String, policy: &Value| -> Value {
            let probe_home = tempfile::tempdir().unwrap();
            let scratch = probe_home.path().join("tmp");
            std::fs::create_dir(&scratch).unwrap();
            let input = json!({"policy":policy,"command":command,"workspace":workspace});
            let mut child = Command::new(&node);
            child
                .arg(&module)
                .current_dir(&workspace)
                .env("HOME", probe_home.path())
                .env("USERPROFILE", probe_home.path())
                .env("TMPDIR", &scratch)
                .env("TMP", &scratch)
                .env("TEMP", &scratch)
                .env("BOB_WORK_NATIVE_PROBE", input.to_string())
                .env_remove("BOB_API_KEY")
                .env_remove("BOBSHELL_API_KEY");
            let output =
                crate::services::bob::output_with_timeout(&mut child, Duration::from_secs(25))
                    .unwrap();
            assert!(
                output.status.success(),
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let text = String::from_utf8_lossy(&output.stdout);
            let result: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
            assert_eq!(result["sandboxed"], true, "{result}");
            result
        };
        assert_eq!(
            run(
                "printf APPROVED > allowed.txt; cat allowed.txt".into(),
                &policy
            )["status"],
            0
        );
        let reference_result = run(format!("cat '{}'", reference.display()), &policy);
        assert_eq!(reference_result["status"], 0, "{reference_result}");
        assert!(reference_result["stdout"]
            .as_str()
            .unwrap()
            .contains("APPROVED_REFERENCE"));
        for command in [
            "cat confidential/secret.txt".into(),
            "printf CHANGED > protected.txt".into(),
            format!("cat '{}'", outside.display()),
            format!("/bin/sh -c \"cat '{}'\"", outside.display()),
            format!("/bin/sh -c \"printf CHANGED > '{}'\"", outside.display()),
            format!("printf CHANGED > '{}'", reference.display()),
        ] {
            let result = run(command, &policy);
            assert_ne!(result["status"], 0, "{result}");
            assert!(!result["stdout"]
                .as_str()
                .unwrap_or("")
                .contains("PRIVATE_CANARY"));
        }
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "PRIVATE_CANARY");
        assert_eq!(
            std::fs::read_to_string(&reference).unwrap(),
            "APPROVED_REFERENCE"
        );
        let allowed = run(
            "/usr/bin/curl --fail -I -sS --max-time 8 https://example.com".into(),
            &policy,
        );
        assert_eq!(allowed["status"], 0, "{allowed}");
        let denied = run(
            "/usr/bin/curl --fail -I -sS --max-time 8 https://example.org".into(),
            &policy,
        );
        assert_ne!(denied["status"], 0, "{denied}");
        // A public wildcard does not authorize local services implicitly.
        let local = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        local.set_nonblocking(true).unwrap();
        let port = local.local_addr().unwrap().port();
        let open_web = native_settings(&workspace, &options, &[]).unwrap();
        let mut wildcard = open_web.clone();
        wildcard["command"]["allowedDomains"] = json!(["*"]);
        let local_result = run(
            format!("/usr/bin/curl --fail -I -sS --max-time 3 http://127.0.0.1:{port}"),
            &wildcard,
        );
        assert_ne!(local_result["status"], 0, "{local_result}");
        assert!(
            local.accept().is_err(),
            "A sandboxed command reached a local service"
        );
        let no_web = native_settings(
            &workspace,
            &BobProtectionOptions {
                web_enabled: false,
                ..options
            },
            &[],
        )
        .unwrap();
        assert_ne!(
            run(
                "/usr/bin/curl --fail -I -sS --max-time 8 https://example.com".into(),
                &no_web
            )["status"],
            0
        );
    }
}
