use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::workspace::{
    CreatePermissionGrantInput, McpServer, PermissionGrant, SaveMcpServerInput, SaveSkillInput,
    SearchResult, Skill, UsageStatus,
};
use chrono::Utc;
use rusqlite::params;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MEETING_MINUTES_SKILL: &str = include_str!("../../resources/skills/meeting-minutes/SKILL.md");
const SKILL_CREATOR_SKILL: &str = include_str!("../../resources/skills/skill-creator/SKILL.md");
const PLUGIN_CREATOR_SKILL: &str = include_str!("../../resources/skills/plugin-creator/SKILL.md");
const AGENT_REVIEW_SKILL: &str = include_str!("../../resources/skills/agent-review/SKILL.md");
const COMPUTER_USE_SKILL: &str = include_str!("../../resources/skills/computer-use/SKILL.md");
const ORCA_CLI_SKILL: &str = include_str!("../../resources/skills/orca-cli/SKILL.md");
const ORCHESTRATION_SKILL: &str = include_str!("../../resources/skills/orchestration/SKILL.md");
const CAPABILITY_ROUTER_SKILL: &str =
    include_str!("../../resources/skills/capability-router/SKILL.md");
const WATCHERS_SKILL: &str = include_str!("../../resources/skills/watchers/SKILL.md");
const WATCHERS_HELPER: &str = include_str!("../../resources/skills/watchers/scripts/watchers.py");
const IMAGE_ANNOTATE_SKILL: &str = include_str!("../../resources/skills/image-annotate/SKILL.md");

pub struct WorkspaceService;

impl WorkspaceService {
    pub fn new() -> Self {
        Self
    }

    pub fn search(&self, db: &Database, query: &str, limit: i64) -> AppResult<Vec<SearchResult>> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|term| {
                term.chars()
                    .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                    .collect::<String>()
            })
            .filter(|term| !term.is_empty())
            .map(|term| format!("\"{}\"*", term.replace('"', "")))
            .collect();
        if terms.is_empty() {
            return Ok(vec![]);
        }
        let expression = terms.join(" AND ");
        let conn = db.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT entity_type, entity_id, project_id, title,
             snippet(search_index, 4, '<mark>', '</mark>', ' … ', 18), bm25(search_index),
             CASE WHEN entity_type = 'message' THEN (
                 SELECT messages.created_at
                 FROM messages
                 WHERE messages.conversation_id = search_index.entity_id
                   AND messages.content = search_index.body
                 ORDER BY messages.created_at DESC
                 LIMIT 1
             ) END
             FROM search_index WHERE search_index MATCH ?1 ORDER BY bm25(search_index) LIMIT ?2",
        )?;
        let mut seen = HashSet::new();
        let results = stmt
            .query_map(params![expression, limit.clamp(1, 100)], |row| {
                Ok(SearchResult {
                    entity_type: row.get(0)?,
                    entity_id: row.get(1)?,
                    project_id: row.get(2)?,
                    title: row.get(3)?,
                    snippet: row.get::<_, String>(4).unwrap_or_default(),
                    score: row.get::<_, f64>(5).unwrap_or(0.0),
                    message_created_at: row.get(6)?,
                })
            })?
            .filter_map(Result::ok)
            .filter(|result| seen.insert(format!("{}:{}", result.entity_type, result.entity_id)))
            .collect();
        Ok(results)
    }

    pub fn list_skills(&self, workspace: Option<&str>) -> Vec<Skill> {
        let mut roots: Vec<(PathBuf, String)> = vec![];
        for root in crate::services::ica_catalog::skill_source_roots() {
            roots.push((root, crate::services::ica_catalog::ICA_SCOPE.into()));
        }
        if let Some(home) = dirs::home_dir() {
            roots.push((home.join(".bob/skills"), "global-bob".into()));
            roots.push((home.join(".agents/skills"), "global-agents".into()));
            roots.push((home.join(".claude/skills"), "global-claude".into()));
        }
        if let Some(workspace) = workspace {
            let root = PathBuf::from(workspace);
            roots.push((root.join(".bob/skills"), "workspace-bob".into()));
            roots.push((root.join(".agents/skills"), "workspace-agents".into()));
            roots.push((root.join(".claude/skills"), "workspace-claude".into()));
        }
        let mut seen = HashSet::new();
        let mut skills = vec![];
        for (root, scope) in roots {
            let Ok(entries) = std::fs::read_dir(&root) else {
                continue;
            };
            for entry in entries.filter_map(Result::ok) {
                if !entry.path().is_dir() {
                    continue;
                }
                let skill_dir = entry.path();
                let slug = entry.file_name().to_string_lossy().to_string();
                if crate::services::ica_catalog::is_ica_runtime_scope(&scope)
                    && crate::services::ica_catalog::is_skipped(&slug)
                {
                    continue;
                }
                if crate::services::ica_catalog::is_ica_skill_slug(&slug)
                    && !crate::services::ica_catalog::is_ica_runtime_scope(&scope)
                {
                    continue;
                }
                if !seen.insert(slug.clone()) {
                    continue;
                }
                // Plugin bundles also live under ~/.bob/skills/<slug>/ with a
                // SKILL.md + `.bob-work-plugin.json`. They belong in Plugins,
                // not the Skills catalog — listing both confuses "I asked for a
                // plugin" vs "why is this a skill?".
                if !crate::services::ica_catalog::is_ica_runtime_scope(&scope)
                    && (skill_dir.join(".bob-work-plugin.json").is_file()
                        || skill_dir.join(".bob-work-plugin-id").is_file())
                {
                    continue;
                }
                let Some(mut skill) = read_skill_entry(&skill_dir, &slug, &scope, None, "") else {
                    continue;
                };
                if crate::services::ica_catalog::is_ica_runtime_scope(&scope) {
                    skill = crate::services::ica_catalog::mark_ica_skill(skill);
                }
                skill.child_skills = list_nested_skills(&skill_dir, &slug, &scope, skill.builtin);
                skills.push(skill);
            }
        }
        sort_skills_for_display(&mut skills);
        skills
    }

    pub fn save_skill(&self, input: SaveSkillInput) -> AppResult<Skill> {
        validate_slug(&input.slug)?;
        if input.description.trim().is_empty() || input.content.trim().is_empty() {
            return Err(AppError::ValidationFailed(
                "La description et les instructions du skill sont obligatoires.".into(),
            ));
        }
        let root = if let Some(workspace) = input.workspace.as_deref() {
            PathBuf::from(workspace).join(".bob/skills")
        } else {
            dirs::home_dir()
                .ok_or_else(|| AppError::Io("Dossier utilisateur introuvable".into()))?
                .join(".bob/skills")
        };
        let skill_dir = root.join(&input.slug);
        std::fs::create_dir_all(&skill_dir)?;
        let path = skill_dir.join("SKILL.md");
        let backup = skill_dir.join("SKILL.md.bak");
        let previous = if path.exists() {
            std::fs::read_to_string(&path).ok()
        } else {
            None
        };
        if path.exists() {
            std::fs::copy(&path, &backup)?;
        }
        let previous_icon = previous
            .as_deref()
            .and_then(|content| {
                parse_frontmatter(content)
                    .0
                    .get("icon")
                    .and_then(Value::as_str)
                    .map(|value| value.trim().to_string())
            })
            .filter(|value| !value.is_empty());
        let icon = input
            .icon
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or(previous_icon)
            .unwrap_or_default();
        let description = input.description.replace('\n', " ").replace('"', "\\\"");
        let icon_line = if icon.is_empty() {
            String::new()
        } else {
            format!("icon: {}\n", icon)
        };
        let markdown = format!(
            "---\nname: {}\ndescription: \"{}\"\n{}user-invocable: true\n---\n\n{}\n",
            input.slug,
            description,
            icon_line,
            input.content.trim()
        );
        let temporary = skill_dir.join("SKILL.md.tmp");
        std::fs::write(&temporary, markdown)?;
        std::fs::rename(&temporary, &path)?;
        let _ = std::fs::remove_file(backup);
        let (created_at, updated_at) = skill_timestamps(&path);
        let slug = input.slug.clone();
        Ok(Skill {
            slug: slug.clone(),
            name: slug.clone(),
            description: input.description,
            content: input.content,
            source_path: path.to_string_lossy().to_string(),
            scope: if input.workspace.is_some() {
                "workspace-bob".into()
            } else {
                "global-bob".into()
            },
            enabled: true,
            icon,
            builtin: skill_is_builtin(&skill_dir, &slug),
            created_at,
            updated_at,
            parent_slug: None,
            relative_path: String::new(),
            child_skills: list_nested_skills(
                &skill_dir,
                &slug,
                if input.workspace.is_some() {
                    "workspace-bob"
                } else {
                    "global-bob"
                },
                skill_is_builtin(&skill_dir, &slug),
            ),
        })
    }

    /// Mark first-party Orca agent skills as built-in when present under
    /// `~/.agents/skills`. Bob Work ships with these workflows and they must
    /// not appear as deletable personal skills.
    pub fn ensure_first_party_agent_skills(&self) -> AppResult<()> {
        let Some(home) = dirs::home_dir() else {
            return Ok(());
        };
        let root = home.join(".agents/skills");
        for slug in FIRST_PARTY_AGENT_SKILL_SLUGS {
            let skill_dir = root.join(slug);
            if skill_dir.join("SKILL.md").is_file() {
                std::fs::write(skill_dir.join(".bob-work-builtin"), "1")?;
            }
        }
        Ok(())
    }

    pub fn set_skill_enabled(
        &self,
        slug: &str,
        scope: &str,
        workspace: Option<&str>,
        enabled: bool,
    ) -> AppResult<()> {
        validate_skill_ref(slug)?;
        let root = match scope {
            "global-bob" => dirs::home_dir()
                .ok_or_else(|| AppError::Io("Dossier utilisateur introuvable".into()))?
                .join(".bob/skills"),
            "global-agents" => dirs::home_dir()
                .ok_or_else(|| AppError::Io("Dossier utilisateur introuvable".into()))?
                .join(".agents/skills"),
            "global-claude" => dirs::home_dir()
                .ok_or_else(|| AppError::Io("Dossier utilisateur introuvable".into()))?
                .join(".claude/skills"),
            "workspace-bob" | "workspace-agents" | "workspace-claude" => {
                let workspace = workspace.ok_or_else(|| {
                    AppError::ValidationFailed(
                        "Le dossier du projet est requis pour modifier ce skill.".into(),
                    )
                })?;
                let folder = match scope {
                    "workspace-bob" => ".bob/skills",
                    "workspace-agents" => ".agents/skills",
                    _ => ".claude/skills",
                };
                PathBuf::from(workspace).join(folder)
            }
            _ => {
                return Err(AppError::ValidationFailed(format!(
                    "Portée de skill inconnue : {}",
                    scope
                )))
            }
        };
        Self::set_skill_enabled_at_path(&skill_markdown_path(&root, slug), enabled)
    }

    fn set_skill_enabled_at_path(path: &std::path::Path, enabled: bool) -> AppResult<()> {
        if !path.is_file() {
            return Err(AppError::NotFound(format!(
                "Skill introuvable : {}",
                path.display()
            )));
        }
        let content = std::fs::read_to_string(path)?;
        let (mut frontmatter, body) = parse_frontmatter(&content);
        let metadata = frontmatter.as_object_mut().ok_or_else(|| {
            AppError::ValidationFailed("Le frontmatter du skill doit être un objet YAML.".into())
        })?;
        if enabled {
            metadata.remove("disable-model-invocation");
        } else {
            metadata.insert("disable-model-invocation".into(), Value::Bool(true));
        }
        let yaml = serde_yaml::to_string(&frontmatter)
            .map_err(|error| AppError::Serialization(error.to_string()))?;
        let markdown = format!("---\n{}---\n\n{}\n", yaml, body.trim());
        let temporary = path.with_extension("md.tmp");
        std::fs::write(&temporary, markdown)?;
        std::fs::rename(temporary, path)?;
        Ok(())
    }

    pub fn install_builtin_integration(&self, integration_id: &str) -> AppResult<Skill> {
        let (slug, description, content) = match integration_id {
            "github" => (
                "bob-work-github",
                "Use the Bob Work GitHub connector (MCP bob-work-github) for repositories, issues and pull requests.",
                "Prefer the Bob Work MCP server `bob-work-github` tools (`github_list_repos`, `github_search_issues`, `github_get_pull_request`). Do not use the `gh` CLI and do not invent shell auth. Credentials stay inside Bob Work — never print, echo, log or persist tokens. Start read-only. Ask for explicit approval before creating/editing issues, opening/merging pull requests, pushing code, changing settings, or deleting anything. Summarize every external mutation with its URL.",
            ),
            "slack" => (
                "bob-work-slack",
                "Use the Bob Work Slack connector (MCP bob-work-slack).",
                "Prefer the Bob Work MCP server `bob-work-slack` tools (`slack_search_messages`, `slack_list_channels`, `slack_post_message`). Do not call the Slack Web API via ad-hoc curl and do not print tokens. Resolve channel and user identities before acting. Reading/searching may proceed within scope; always ask explicit approval before sending, editing, or deleting a message. Return channel, timestamp, and permalink when available.",
            ),
            "monday" => (
                "bob-work-monday",
                "Use the Bob Work Monday.com connector (MCP bob-work-monday).",
                "Prefer the Bob Work MCP server `bob-work-monday` tools (`monday_list_boards`, `monday_search_items`, `monday_create_update`). Do not call Monday GraphQL via ad-hoc curl and do not print tokens. Query board/item identifiers before acting. Ask explicit approval before creating, changing, moving, archiving, or deleting any item, board, update, or automation. Summarize mutations with stable identifiers.",
            ),
            "outlook-mail" => (
                "bob-work-outlook-mail",
                "Use the Bob Work Microsoft connector (MCP bob-work-microsoft) for Outlook mail.",
                "Prefer the Bob Work MCP server `bob-work-microsoft` tools (`graph_get_profile` for the connected account and email address, `graph_search_mail` for messages). Do not call Microsoft Graph via ad-hoc curl and do not print tokens. Prefer read/search/draft first. Ask explicit approval before sending, moving, deleting or permanently changing mail. Return stable Graph identifiers and web links when available.",
            ),
            "outlook-calendar" => (
                "bob-work-outlook-calendar",
                "Use the Bob Work Microsoft connector (MCP bob-work-microsoft) for Outlook Calendar.",
                "Prefer the Bob Work MCP server `bob-work-microsoft` tools (especially `graph_list_calendar_events`). Do not call Microsoft Graph via ad-hoc curl and do not print tokens. Read availability and events before proposing changes. Ask explicit approval before creating, updating, cancelling or deleting calendar events. Return event IDs and web links when available.",
            ),
            "teams" => (
                "bob-work-teams",
                "Use the Bob Work Microsoft connector (MCP bob-work-microsoft) for Teams.",
                "Prefer the Bob Work MCP server `bob-work-microsoft` tools (especially `graph_list_teams`). Do not call Microsoft Graph via ad-hoc curl and do not print tokens. Resolve team, channel and message identifiers before acting. Ask explicit approval before posting, editing or deleting Teams messages. Summarize every external mutation with stable identifiers.",
            ),
            "onedrive" => (
                "bob-work-onedrive",
                "Use the Bob Work Microsoft connector (MCP bob-work-microsoft) for OneDrive.",
                "Prefer the Bob Work MCP server `bob-work-microsoft` tools (especially `graph_search_onedrive`). Do not call Microsoft Graph via ad-hoc curl and do not print tokens. Search and inspect files before writing. Ask explicit approval before uploading, overwriting, moving or deleting files. Return drive item IDs, paths and web URLs when available.",
            ),
            _ => return Err(AppError::ValidationFailed("Cette intégration n’a pas de skill local intégré.".into())),
        };
        let skill = self.save_skill(SaveSkillInput {
            slug: slug.into(),
            description: description.into(),
            content: content.into(),
            icon: None,
            workspace: None,
        })?;
        let skill_dir = PathBuf::from(&skill.source_path)
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&skill.source_path));
        let _ = std::fs::write(skill_dir.join(".bob-work-builtin"), "1");
        Ok(Skill {
            builtin: true,
            ..skill
        })
    }

    fn install_bundled_builtin_skill(
        &self,
        slug: &str,
        raw_markdown: &str,
        icon: &str,
        display_name: Option<&str>,
    ) -> AppResult<Skill> {
        let (frontmatter, body) = parse_frontmatter(raw_markdown);
        let description = frontmatter
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let skill = self.save_skill(SaveSkillInput {
            slug: slug.into(),
            description: description.clone(),
            content: body.clone(),
            icon: Some(icon.into()),
            workspace: None,
        })?;
        let skill_dir = PathBuf::from(&skill.source_path)
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&skill.source_path));
        std::fs::write(skill_dir.join("SKILL.md"), raw_markdown)?;
        std::fs::write(skill_dir.join(".bob-work-builtin"), "1")?;
        Ok(Skill {
            builtin: true,
            name: display_name
                .map(str::to_string)
                .or_else(|| {
                    frontmatter
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| slug.to_string()),
            description,
            content: body,
            ..skill
        })
    }

    /// Deploy first-party, instruction-only skills that are available in every
    /// Bob Work installation without requiring a connector or a plugin.
    pub fn install_builtin_skill(&self, skill_id: &str) -> AppResult<Skill> {
        match skill_id {
            "meeting-minutes" => self.install_bundled_builtin_skill(
                "bob-work-meeting-minutes",
                MEETING_MINUTES_SKILL,
                "meeting",
                Some("Compte rendu professionnel"),
            ),
            "skill-creator" => self.install_bundled_builtin_skill(
                "skill-creator",
                SKILL_CREATOR_SKILL,
                "plugin",
                Some("Skill Creator"),
            ),
            "plugin-creator" => self.install_bundled_builtin_skill(
                "plugin-creator",
                PLUGIN_CREATOR_SKILL,
                "plugin",
                Some("Plugin Creator"),
            ),
            "agent-review" => self.install_bundled_builtin_skill(
                "agent-review",
                AGENT_REVIEW_SKILL,
                "codegraph",
                Some("Agent Review"),
            ),
            "computer-use" => self.install_bundled_builtin_skill(
                "computer-use",
                COMPUTER_USE_SKILL,
                "computer",
                Some("Computer Use"),
            ),
            "orca-cli" => self.install_bundled_builtin_skill(
                "orca-cli",
                ORCA_CLI_SKILL,
                "plugin",
                Some("Orca CLI"),
            ),
            "orchestration" => self.install_bundled_builtin_skill(
                "orchestration",
                ORCHESTRATION_SKILL,
                "plugin",
                Some("Orchestration"),
            ),
            "capability-router" => self.install_bundled_builtin_skill(
                "capability-router",
                CAPABILITY_ROUTER_SKILL,
                "plugin",
                Some("Capability router"),
            ),
            "watchers" => {
                let skill = self.install_bundled_builtin_skill(
                    "watchers",
                    WATCHERS_SKILL,
                    "plugin",
                    Some("Watchers"),
                )?;
                let scripts = Path::new(&skill.source_path)
                    .parent()
                    .ok_or_else(|| AppError::Io("Missing skill directory".into()))?
                    .join("scripts");
                std::fs::create_dir_all(&scripts)?;
                std::fs::write(scripts.join("watchers.py"), WATCHERS_HELPER)?;
                Ok(skill)
            }
            "image-annotate" => self.install_bundled_builtin_skill(
                "image-annotate",
                IMAGE_ANNOTATE_SKILL,
                "designer",
                Some("Image annotate"),
            ),
            _ => Err(AppError::ValidationFailed(
                "Ce skill intégré n’existe pas.".into(),
            )),
        }
    }

    pub fn delete_skill(&self, slug: &str, workspace: Option<&str>) -> AppResult<()> {
        validate_slug(slug)?;
        let root = if let Some(workspace) = workspace {
            PathBuf::from(workspace).join(".bob/skills")
        } else {
            dirs::home_dir()
                .ok_or_else(|| AppError::Io("Dossier utilisateur introuvable".into()))?
                .join(".bob/skills")
        };
        let skill_dir = root.join(slug);
        if !skill_dir.join("SKILL.md").exists() {
            return Err(AppError::NotFound(format!("Skill {} introuvable", slug)));
        }
        let trash = root.join(".trash");
        std::fs::create_dir_all(&trash)?;
        let destination = trash.join(format!("{}-{}", slug, Utc::now().timestamp()));
        std::fs::rename(skill_dir, destination)?;
        Ok(())
    }

    pub fn list_mcp_servers(&self) -> Vec<McpServer> {
        let Some(home) = dirs::home_dir() else {
            return vec![];
        };
        Self::list_mcp_servers_from_home(&home)
    }

    /// True when any configured MCP server stores a non-empty env value for `key`
    /// (used by plugin Sources to detect API keys saved via Intégrations → APIs).
    pub fn mcp_env_key_present(&self, key: &str) -> bool {
        self.mcp_env_value(key).is_some()
    }

    /// Unredacted env value from MCP settings (never expose to the UI).
    pub fn mcp_env_value(&self, key: &str) -> Option<String> {
        let home = dirs::home_dir()?;
        for path in [
            home.join(".bob/settings/mcp.json"),
            home.join(".bob/settings/mcp_settings.json"),
        ] {
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<Value>(&content) else {
                continue;
            };
            let Some(servers) = json
                .get("mcpServers")
                .or_else(|| json.get("servers"))
                .and_then(Value::as_object)
            else {
                continue;
            };
            for server in servers.values() {
                if let Some(value) = server
                    .get("env")
                    .and_then(Value::as_object)
                    .and_then(|env| env.get(key))
                    .and_then(Value::as_str)
                {
                    let trimmed = value.trim();
                    if !trimmed.is_empty() && !(trimmed.starts_with("${") && trimmed.ends_with('}'))
                    {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
        None
    }

    /// Env pairs from MCP settings suitable for injecting into the Bob process
    /// (so plugin MCP placeholders like `${FINNHUB_API_KEY}` resolve).
    pub fn mcp_env_for_bob_process(&self) -> Vec<(String, String)> {
        let mut out = vec![];
        let Some(home) = dirs::home_dir() else {
            return out;
        };
        for path in [
            home.join(".bob/settings/mcp.json"),
            home.join(".bob/settings/mcp_settings.json"),
        ] {
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<Value>(&content) else {
                continue;
            };
            let Some(servers) = json
                .get("mcpServers")
                .or_else(|| json.get("servers"))
                .and_then(Value::as_object)
            else {
                continue;
            };
            for server in servers.values() {
                let Some(env) = server.get("env").and_then(Value::as_object) else {
                    continue;
                };
                for (key, value) in env {
                    if !valid_env_key(key) {
                        continue;
                    }
                    if crate::app_identity::is_runtime_identity_env_key(key) {
                        // Last writer of global mcp.json would otherwise point
                        // Bob Work-test at Bob Work's AppleScript bridge (and vice versa).
                        continue;
                    }
                    if key.starts_with("BOB_WORK_API_") {
                        // Internal REST-adapter metadata and credentials belong
                        // only to that MCP child process, never the Bob process.
                        continue;
                    }
                    let Some(text) = value.as_str() else {
                        continue;
                    };
                    let trimmed = text.trim();
                    if trimmed.is_empty() || (trimmed.starts_with("${") && trimmed.ends_with('}')) {
                        continue;
                    }
                    // Prefer first concrete value; skip duplicates.
                    if out.iter().any(|(existing, _)| existing == key) {
                        continue;
                    }
                    out.push((key.clone(), trimmed.to_string()));
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        out
    }

    /// Unredacted MCP server JSON from disk — used by connection probes that need
    /// headers / env secrets. Never expose this value to the UI.
    pub fn read_mcp_server_config(&self, name: &str) -> Option<Value> {
        let home = dirs::home_dir()?;
        for path in [
            home.join(".bob/settings/mcp.json"),
            home.join(".bob/settings/mcp_settings.json"),
        ] {
            let Ok(content) = std::fs::read_to_string(path) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<Value>(&content) else {
                continue;
            };
            if let Some(server) = json
                .get("mcpServers")
                .or_else(|| json.get("servers"))
                .and_then(Value::as_object)
                .and_then(|servers| servers.get(name))
                .cloned()
            {
                return Some(server);
            }
        }
        None
    }

    fn list_mcp_servers_from_home(home: &std::path::Path) -> Vec<McpServer> {
        let candidates = [
            home.join(".bob/settings/mcp.json"),
            home.join(".bob/settings/mcp_settings.json"),
        ];
        let mut merged = HashMap::<String, McpServer>::new();
        for path in candidates {
            let Ok(content) = std::fs::read_to_string(path) else {
                continue;
            };
            let Ok(json) = serde_json::from_str::<Value>(&content) else {
                continue;
            };
            let servers = json
                .get("mcpServers")
                .or_else(|| json.get("servers"))
                .and_then(Value::as_object);
            let Some(servers) = servers else {
                continue;
            };
            for (name, raw) in servers {
                let transport = raw
                    .get("type")
                    .or_else(|| raw.get("transport"))
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| {
                        if raw.get("url").is_some() {
                            "http"
                        } else {
                            "stdio"
                        }
                    })
                    .to_string();
                let redacted_raw = redact_mcp_raw(raw.clone());
                let command_or_url = redacted_raw
                    .get("url")
                    .or_else(|| redacted_raw.get("command"))
                    .or_else(|| raw.get("url"))
                    .or_else(|| raw.get("command"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let args = raw
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|args| {
                        args.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let enabled = !raw
                    .get("disabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    && raw.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let builtin = mcp_server_is_builtin(home, name, raw);
                merged.insert(
                    name.clone(),
                    McpServer {
                        name: name.clone(),
                        transport,
                        command_or_url,
                        args,
                        enabled,
                        builtin,
                        status: "configured".into(),
                        raw: redacted_raw,
                        last_test: None,
                    },
                );
            }
        }
        let mut values: Vec<McpServer> = merged.into_values().collect();
        // User-created connectors remain immediately visible above the longer
        // catalog of MCP servers managed by Bob Work and built-in plugins.
        values.sort_by(|a, b| a.builtin.cmp(&b.builtin).then_with(|| a.name.cmp(&b.name)));
        values
    }

    pub fn save_mcp_server(&self, bob_path: &str, input: SaveMcpServerInput) -> AppResult<()> {
        validate_slug(&input.name)?;
        if let Some(original_name) = input.original_name.as_deref() {
            validate_slug(original_name)?;
        }
        self.ensure_mcp_server_mutable(input.original_name.as_deref().unwrap_or(&input.name))?;
        if input.original_name.as_deref() != Some(input.name.as_str()) {
            self.ensure_mcp_server_mutable(&input.name)?;
        }
        if input.command_or_url.trim().is_empty() {
            return Err(AppError::ValidationFailed(
                "Commande ou URL MCP obligatoire".into(),
            ));
        }
        let transport = input.transport.trim().to_ascii_lowercase();
        let remote = matches!(
            transport.as_str(),
            "http" | "sse" | "streamable-http" | "streamable_http"
        );
        if remote && !safe_remote_mcp_url(&input.command_or_url) {
            return Err(AppError::ValidationFailed(
                "URL MCP distante : HTTPS requis (HTTP uniquement sur localhost)".into(),
            ));
        }

        let previous = input
            .original_name
            .as_deref()
            .and_then(|name| self.read_mcp_server_config(name));
        let mut config = Map::new();
        if remote {
            let normalized = if transport == "streamable_http" {
                "streamable-http".to_string()
            } else {
                transport
            };
            config.insert("type".into(), Value::String(normalized));
            let edited_url = preserve_redacted_url_secrets(
                input.command_or_url.trim(),
                previous
                    .as_ref()
                    .and_then(|value| value.get("url"))
                    .and_then(Value::as_str),
            );
            config.insert("url".into(), Value::String(edited_url));
        } else {
            config.insert(
                "command".into(),
                Value::String(input.command_or_url.trim().to_string()),
            );
            config.insert(
                "args".into(),
                Value::Array(input.args.into_iter().map(Value::String).collect()),
            );
        }

        if input.env.is_some() || !input.env_remove.is_empty() || input.original_name.is_some() {
            let mut env_map = previous
                .as_ref()
                .and_then(|value| value.get("env"))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            apply_env_changes(
                &mut env_map,
                input.env_remove,
                input.env.unwrap_or_default(),
            )?;
            if !env_map.is_empty() {
                config.insert("env".into(), Value::Object(env_map));
            }
        }

        if input.headers.is_some() || input.original_name.is_some() {
            if !remote {
                if input.headers.is_some() {
                    return Err(AppError::ValidationFailed(
                        "Les en-têtes HTTP ne s’appliquent qu’aux serveurs MCP distants".into(),
                    ));
                }
            } else {
                let mut header_map = previous
                    .as_ref()
                    .and_then(|value| value.get("headers"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                for (key, value) in input.headers.unwrap_or_default() {
                    let key = key.trim();
                    let value = value.trim();
                    if key.is_empty() || value.is_empty() {
                        continue;
                    }
                    if key.contains('\n')
                        || key.contains('\r')
                        || value.contains('\n')
                        || value.contains('\r')
                    {
                        return Err(AppError::ValidationFailed("En-tête HTTP invalide".into()));
                    }
                    header_map.insert(key.to_string(), Value::String(value.to_string()));
                }
                if !header_map.is_empty() {
                    config.insert("headers".into(), Value::Object(header_map));
                }
            }
        }

        let output = std::process::Command::new(bob_path)
            .args([
                "mcp",
                "add-json",
                &input.name,
                &Value::Object(config).to_string(),
                "--scope",
                "global",
            ])
            .output()
            .map_err(|e| AppError::BobExecutionFailed(e.to_string()))?;
        if !output.status.success() {
            return Err(AppError::BobExecutionFailed(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }
        if !input.enabled {
            let _ = std::process::Command::new(bob_path)
                .args(["mcp", "disable", &input.name, "--scope", "global"])
                .output();
        }
        if let Some(original_name) = input.original_name.as_deref() {
            if original_name != input.name {
                self.delete_mcp_server(bob_path, original_name)?;
            }
        }
        Ok(())
    }

    pub fn set_mcp_enabled(&self, bob_path: &str, name: &str, enabled: bool) -> AppResult<()> {
        validate_slug(name)?;
        self.ensure_mcp_server_mutable(name)?;
        let action = if enabled { "enable" } else { "disable" };
        let output = std::process::Command::new(bob_path)
            .args(["mcp", action, name, "--scope", "global"])
            .output()
            .map_err(|e| AppError::BobExecutionFailed(e.to_string()))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(AppError::BobExecutionFailed(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ))
        }
    }

    pub fn delete_mcp_server(&self, bob_path: &str, name: &str) -> AppResult<()> {
        validate_slug(name)?;
        self.ensure_mcp_server_mutable(name)?;
        let output = std::process::Command::new(bob_path)
            .args(["mcp", "remove", name, "--scope", "global"])
            .output()
            .map_err(|e| AppError::BobExecutionFailed(e.to_string()))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(AppError::BobExecutionFailed(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ))
        }
    }

    fn ensure_mcp_server_mutable(&self, name: &str) -> AppResult<()> {
        let home = dirs::home_dir()
            .ok_or_else(|| AppError::Io("Dossier utilisateur introuvable".into()))?;
        if mcp_server_is_builtin_by_name(&home, name) {
            return Err(AppError::ValidationFailed(format!(
                "Le connecteur MCP {name} est intégré et doit être géré depuis son plugin Bob Work"
            )));
        }
        Ok(())
    }

    pub fn list_permission_grants(&self, db: &Database) -> AppResult<Vec<PermissionGrant>> {
        let conn = db.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id,action_type,resource,scope,scope_id,decision,expires_at,revoked_at,created_at
             FROM permission_grants WHERE revoked_at IS NULL AND (expires_at IS NULL OR expires_at > datetime('now')) ORDER BY created_at DESC"
        )?;
        let grants = stmt
            .query_map([], |row| {
                Ok(PermissionGrant {
                    id: row.get(0)?,
                    action_type: row.get(1)?,
                    resource: row.get(2)?,
                    scope: row.get(3)?,
                    scope_id: row.get(4)?,
                    decision: row.get(5)?,
                    expires_at: row.get(6)?,
                    revoked_at: row.get(7)?,
                    created_at: row.get(8)?,
                })
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(grants)
    }

    pub fn create_permission_grant(
        &self,
        db: &Database,
        input: CreatePermissionGrantInput,
    ) -> AppResult<PermissionGrant> {
        if !matches!(
            input.scope.as_str(),
            "once" | "task" | "conversation" | "project" | "always"
        ) {
            return Err(AppError::ValidationFailed(
                "Portée de permission invalide".into(),
            ));
        }
        if !matches!(input.decision.as_str(), "allow" | "deny") {
            return Err(AppError::ValidationFailed(
                "Décision de permission invalide".into(),
            ));
        }
        let grant = PermissionGrant {
            id: Uuid::new_v4().to_string(),
            action_type: input.action_type,
            resource: input.resource,
            scope: input.scope,
            scope_id: input.scope_id,
            decision: input.decision,
            expires_at: input.expires_at,
            revoked_at: None,
            created_at: Utc::now().to_rfc3339(),
        };
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO permission_grants (id,action_type,resource,scope,scope_id,decision,expires_at,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![grant.id,grant.action_type,grant.resource,grant.scope,grant.scope_id,grant.decision,grant.expires_at,grant.created_at],
        )?;
        Ok(grant)
    }

    pub fn revoke_permission_grant(&self, db: &Database, id: &str) -> AppResult<()> {
        let conn = db.conn.lock().unwrap();
        let changed = conn.execute(
            "UPDATE permission_grants SET revoked_at=?1 WHERE id=?2",
            params![Utc::now().to_rfc3339(), id],
        )?;
        if changed == 0 {
            Err(AppError::NotFound("Autorisation introuvable".into()))
        } else {
            Ok(())
        }
    }

    pub fn publish_usage_status<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        force: bool,
    ) -> UsageStatus {
        use tauri::{Emitter, Manager};

        let db = app.state::<Database>();
        let status = Self::new().usage_status_with_refresh(&db, force);
        let _ = app.emit("usage-updated", &status);
        status
    }

    pub fn usage_status_with_refresh(&self, db: &Database, force: bool) -> UsageStatus {
        use crate::services::bob_usage::BobUsageService;

        let service = BobUsageService::new();
        let latest = service.latest_snapshot(db).ok().flatten();
        let snapshot = if force || BobUsageService::should_refresh(latest.as_ref()) {
            match service.refresh_snapshot(db) {
                Ok(fresh) => fresh.or(latest),
                Err(error) => {
                    if let Some(existing) = latest {
                        return snapshot_to_status(existing, false, error.to_string());
                    }
                    return UsageStatus {
                        available: false,
                        used_amount: None,
                        remaining_amount: None,
                        total_amount: None,
                        unit: None,
                        captured_at: None,
                        instance_label: None,
                        account_email: None,
                        instance_name: None,
                        message: error.to_string(),
                    };
                }
            }
        } else {
            latest
        };

        match snapshot {
            Some(data) => snapshot_to_status(data, true, "Consommation Bobcoins synchronisée avec Bob Shell.".into()),
            None => UsageStatus {
                available: false,
                used_amount: None,
                remaining_amount: None,
                total_amount: None,
                unit: None,
                captured_at: None,
                instance_label: None,
                account_email: None,
                instance_name: None,
                message: "Enregistrez une clé API IBM Bob dans Réglages pour afficher vos Bobcoins (comme dans l’IDE).".into(),
            },
        }
    }
}

pub(crate) fn snapshot_to_status(
    data: crate::services::bob_usage::UsageSnapshotData,
    available: bool,
    message: String,
) -> UsageStatus {
    let keyed = crate::services::bob_usage::api_key_configured();
    UsageStatus {
        available,
        used_amount: data.used_amount,
        remaining_amount: data.remaining_amount,
        total_amount: data.total_amount,
        unit: Some(data.unit),
        captured_at: Some(data.captured_at),
        instance_label: data.instance_label,
        account_email: keyed.then_some(data.account_email).flatten(),
        instance_name: keyed.then_some(data.instance_name).flatten(),
        message,
    }
}

/// Bob Work reserves the `bob-work-*` namespace for native connectors.
/// Plugin MCP names use `bw-*`, so their ownership is resolved from the
/// deployed bundle: MCPs from user-authored plugins remain personal.
fn mcp_server_is_builtin(home: &Path, name: &str, raw: &Value) -> bool {
    if name.starts_with("bob-work-") {
        return true;
    }

    let Some(cwd) = raw.get("cwd").and_then(Value::as_str) else {
        return false;
    };
    let skills_root = home.join(".bob/skills");
    let Ok(relative) = Path::new(cwd).strip_prefix(&skills_root) else {
        return false;
    };
    let Some(bundle_name) = relative.components().next() else {
        return false;
    };
    let bundle_dir = skills_root.join(bundle_name.as_os_str());

    if std::fs::read_to_string(bundle_dir.join(".bob-work-plugin-id"))
        .ok()
        .is_some_and(|owner| owner.trim().starts_with("builtin-"))
    {
        return true;
    }

    std::fs::read_to_string(bundle_dir.join(".bob-work-plugin.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|manifest| manifest.get("builtin").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn mcp_server_is_builtin_by_name(home: &Path, name: &str) -> bool {
    if name.starts_with("bob-work-") {
        return true;
    }
    for path in [
        home.join(".bob/settings/mcp.json"),
        home.join(".bob/settings/mcp_settings.json"),
    ] {
        let Some(raw) = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|json| {
                json.get("mcpServers")
                    .or_else(|| json.get("servers"))
                    .and_then(Value::as_object)
                    .and_then(|servers| servers.get(name))
                    .cloned()
            })
        else {
            continue;
        };
        if mcp_server_is_builtin(home, name, &raw) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod mcp_tests {
    use super::WorkspaceService;
    use crate::models::workspace::SaveMcpServerInput;

    fn isolated_home() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("bob-work-mcp-test-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn parses_and_redacts_native_bob_mcp_configuration() {
        let home = isolated_home();
        let settings = home.join(".bob/settings");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(
            settings.join("mcp.json"),
            r#"{"mcpServers":{"local":{"command":"/usr/bin/true","args":["--safe"],"env":{"TOKEN":"secret-value"}},"remote":{"type":"http","url":"https://example.test/mcp","disabled":true}}}"#,
        )
        .unwrap();

        let servers = WorkspaceService::list_mcp_servers_from_home(&home);
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0].name, "local");
        assert_eq!(servers[0].command_or_url, "/usr/bin/true");
        assert_eq!(servers[0].args, vec!["--safe"]);
        assert!(servers[0].enabled);
        assert!(!servers[0].raw.to_string().contains("secret-value"));
        assert_eq!(servers[0].raw["env"]["TOKEN"], "<redacted>");
        assert_eq!(servers[1].transport, "http");
        assert!(!servers[1].enabled);

        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn ignores_a_corrupted_mcp_file_without_crashing() {
        let home = isolated_home();
        let settings = home.join(".bob/settings");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(settings.join("mcp.json"), "{invalid-json").unwrap();

        assert!(WorkspaceService::list_mcp_servers_from_home(&home).is_empty());

        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn marks_builtin_mcp_owners_and_lists_personal_connectors_first() {
        let home = isolated_home();
        let settings = home.join(".bob/settings");
        let builtin_bundle = home.join(".bob/skills/maps");
        let personal_bundle = home.join(".bob/skills/my-tools");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::create_dir_all(&builtin_bundle).unwrap();
        std::fs::create_dir_all(&personal_bundle).unwrap();
        std::fs::write(
            builtin_bundle.join(".bob-work-plugin-id"),
            "builtin-map-tools",
        )
        .unwrap();
        std::fs::write(
            personal_bundle.join(".bob-work-plugin-id"),
            "agentic-my-tools",
        )
        .unwrap();
        std::fs::write(
            settings.join("mcp.json"),
            serde_json::json!({
                "mcpServers": {
                    "bob-work-computer-use": {"command": "python3"},
                    "bw-map-tools-routing": {"command": "python3", "cwd": builtin_bundle},
                    "bw-my-tools-helper": {"command": "python3", "cwd": personal_bundle},
                    "airline-operations": {"url": "https://example.test/mcp"}
                }
            })
            .to_string(),
        )
        .unwrap();

        let servers = WorkspaceService::list_mcp_servers_from_home(&home);
        assert_eq!(
            servers
                .iter()
                .map(|server| server.name.as_str())
                .collect::<Vec<_>>(),
            vec![
                "airline-operations",
                "bw-my-tools-helper",
                "bob-work-computer-use",
                "bw-map-tools-routing",
            ]
        );
        assert!(!servers[0].builtin);
        assert!(!servers[1].builtin);
        assert!(servers[2].builtin);
        assert!(servers[3].builtin);
        assert!(super::mcp_server_is_builtin_by_name(
            &home,
            "bob-work-computer-use"
        ));

        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn remote_mcp_url_rules_and_env_keys() {
        assert!(super::safe_remote_mcp_url("https://mcp.example.com/v1"));
        assert!(super::safe_remote_mcp_url("http://127.0.0.1:8787/mcp"));
        assert!(!super::safe_remote_mcp_url("http://example.com/mcp"));
        assert!(super::valid_env_key("FINNHUB_API_KEY"));
        assert!(!super::valid_env_key("bad-key"));
    }

    #[test]
    fn structured_environment_changes_can_remove_and_update_values() {
        let mut env = serde_json::Map::from_iter([
            ("API_TOKEN".into(), serde_json::Value::String("old".into())),
            ("DEBUG".into(), serde_json::Value::String("0".into())),
        ]);
        super::apply_env_changes(
            &mut env,
            vec!["API_TOKEN".into()],
            std::collections::HashMap::from([("DEBUG".into(), "1".into())]),
        )
        .unwrap();
        assert!(!env.contains_key("API_TOKEN"));
        assert_eq!(env["DEBUG"], "1");
    }

    #[test]
    fn editing_a_redacted_api_url_preserves_its_secret_query_value() {
        let edited = super::preserve_redacted_url_secrets(
            "https://api.example.test/v2?api_key=%3Credacted%3E&format=json",
            Some("https://api.example.test/v1?api_key=real-secret&format=xml"),
        );
        assert!(edited.contains("/v2"));
        assert!(edited.contains("api_key=real-secret"));
        assert!(edited.contains("format=json"));
        assert!(!edited.contains("redacted"));
    }

    #[cfg(unix)]
    #[test]
    fn saves_user_connectors_in_global_scope() {
        use std::os::unix::fs::PermissionsExt;

        let root = isolated_home();
        std::fs::create_dir_all(&root).unwrap();
        let arguments_path = root.join("arguments.txt");
        let bob_path = root.join("fake-bob");
        std::fs::write(
            &bob_path,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
                arguments_path.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bob_path, std::fs::Permissions::from_mode(0o700)).unwrap();

        WorkspaceService::new()
            .save_mcp_server(
                bob_path.to_str().unwrap(),
                SaveMcpServerInput {
                    original_name: None,
                    name: "tmdb-test".into(),
                    transport: "http".into(),
                    command_or_url: "https://api.themoviedb.org/3/configuration".into(),
                    args: vec![],
                    enabled: true,
                    env: None,
                    env_remove: vec![],
                    headers: None,
                },
            )
            .unwrap();

        let arguments = std::fs::read_to_string(arguments_path).unwrap();
        assert!(arguments.ends_with("--scope\nglobal\n"));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod skill_tests {
    use super::{parse_frontmatter, WorkspaceService, MEETING_MINUTES_SKILL};
    use serde_json::Value;

    fn isolated_skill() -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("bob-work-skill-test-{}", uuid::Uuid::new_v4()));
        let skill = root.join("example/SKILL.md");
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        std::fs::write(
            &skill,
            "---\nname: example\ndescription: Test\nuser-invocable: true\n---\n\nInstructions importantes.\n",
        )
        .unwrap();
        skill
    }

    #[test]
    fn disables_and_reenables_a_skill_without_losing_its_content() {
        let path = isolated_skill();

        WorkspaceService::set_skill_enabled_at_path(&path, false).unwrap();
        let disabled = std::fs::read_to_string(&path).unwrap();
        let (metadata, body) = parse_frontmatter(&disabled);
        assert_eq!(
            metadata.get("disable-model-invocation"),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            metadata.get("description").and_then(Value::as_str),
            Some("Test")
        );
        assert_eq!(body, "Instructions importantes.");

        WorkspaceService::set_skill_enabled_at_path(&path, true).unwrap();
        let enabled = std::fs::read_to_string(&path).unwrap();
        let (metadata, body) = parse_frontmatter(&enabled);
        assert!(metadata.get("disable-model-invocation").is_none());
        assert_eq!(body, "Instructions importantes.");

        std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn sorts_user_skills_before_builtins_newest_first() {
        let newer = super::Skill {
            slug: "new-user".into(),
            name: "New".into(),
            description: String::new(),
            content: String::new(),
            source_path: String::new(),
            scope: "global-bob".into(),
            enabled: true,
            builtin: false,
            icon: String::new(),
            created_at: "2026-08-02T10:00:00Z".into(),
            updated_at: "2026-08-10T10:00:00Z".into(),
            parent_slug: None,
            relative_path: String::new(),
            child_skills: vec![],
        };
        let older = super::Skill {
            slug: "old-user".into(),
            name: "Old".into(),
            description: String::new(),
            content: String::new(),
            source_path: String::new(),
            scope: "global-bob".into(),
            enabled: true,
            builtin: false,
            icon: String::new(),
            created_at: "2026-08-01T10:00:00Z".into(),
            updated_at: "2026-08-01T10:00:00Z".into(),
            parent_slug: None,
            relative_path: String::new(),
            child_skills: vec![],
        };
        let builtin = super::Skill {
            slug: "bob-work-computer-use".into(),
            name: "Computer Use".into(),
            description: String::new(),
            content: String::new(),
            source_path: String::new(),
            scope: "global-bob".into(),
            enabled: true,
            builtin: true,
            icon: String::new(),
            created_at: "2026-08-11T12:00:00Z".into(),
            updated_at: "2026-08-11T12:00:00Z".into(),
            parent_slug: None,
            relative_path: String::new(),
            child_skills: vec![],
        };
        let mut skills = vec![builtin.clone(), older.clone(), newer.clone()];
        super::sort_skills_for_display(&mut skills);
        assert_eq!(
            skills
                .iter()
                .map(|skill| skill.slug.as_str())
                .collect::<Vec<_>>(),
            vec!["new-user", "old-user", "bob-work-computer-use"]
        );
    }

    #[test]
    fn discovers_nested_skills_under_pack_skills_directory() {
        let root = std::env::temp_dir().join(format!("bob-work-nested-{}", uuid::Uuid::new_v4()));
        let pack = root.join("research-pack");
        let nested = pack.join("skills").join("web-scan");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(
            pack.join("SKILL.md"),
            "---\nname: Research Pack\ndescription: Parent pack\n---\n\nRoute to nested skills.\n",
        )
        .unwrap();
        std::fs::write(
            nested.join("SKILL.md"),
            "---\nname: Web Scan\ndescription: Nested scanner\n---\n\nScan the web.\n",
        )
        .unwrap();

        let parent = super::read_skill_entry(&pack, "research-pack", "global-bob", None, "")
            .expect("parent skill");
        let children = super::list_nested_skills(&pack, "research-pack", "global-bob", false);
        assert!(parent.parent_slug.is_none());
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].slug, "research-pack/web-scan");
        assert_eq!(children[0].name, "Web Scan");
        assert_eq!(children[0].parent_slug.as_deref(), Some("research-pack"));
        assert_eq!(children[0].relative_path, "skills/web-scan/SKILL.md");
        assert!(children[0].content.contains("Scan the web"));

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn list_skills_skips_plugin_manifest_bundles() {
        let workspace =
            std::env::temp_dir().join(format!("bob-work-ws-skills-{}", uuid::Uuid::new_v4()));
        let skills_root = workspace.join(".bob/skills");
        let plain = skills_root.join("plain-skill");
        let plugin = skills_root.join("plugin-bundle");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(
            plain.join("SKILL.md"),
            "---\nname: Plain Skill\ndescription: Instructions only\n---\n\nDo the thing.\n",
        )
        .unwrap();
        std::fs::write(
            plugin.join("SKILL.md"),
            "---\nname: Plugin Bundle\ndescription: Looks like a skill\n---\n\nRun the tool.\n",
        )
        .unwrap();
        std::fs::write(
            plugin.join(".bob-work-plugin.json"),
            r#"{"slug":"plugin-bundle","bobWorkImportConsent":true}"#,
        )
        .unwrap();

        let listed = WorkspaceService::new().list_skills(Some(workspace.to_str().unwrap()));
        let workspace_slugs: Vec<_> = listed
            .iter()
            .filter(|skill| skill.scope == "workspace-bob")
            .map(|skill| skill.slug.as_str())
            .collect();
        assert!(
            workspace_slugs.contains(&"plain-skill"),
            "expected plain skill, got {workspace_slugs:?}"
        );
        assert!(
            !workspace_slugs.contains(&"plugin-bundle"),
            "plugin bundles must not appear in Skills catalog: {workspace_slugs:?}"
        );

        let _ = std::fs::remove_dir_all(workspace);
    }

    #[test]
    fn list_skills_exposes_all_ica_packs_in_the_ica_skill_scope() {
        let tmp = tempfile::tempdir().unwrap();
        let planning = tmp.path().join("planning");
        std::fs::create_dir_all(&planning).unwrap();
        std::fs::write(
            planning.join("SKILL.md"),
            "---\nname: Planning\ndescription: Structure a plan.\n---\n\nPlan first.\n",
        )
        .unwrap();
        let pptx = tmp.path().join("pptx-ibm");
        std::fs::create_dir_all(&pptx).unwrap();
        std::fs::write(
            pptx.join("SKILL.md"),
            "---\nname: PowerPoint IBM\ndescription: Build slides.\n---\n\nUse scripts.\n",
        )
        .unwrap();
        std::env::set_var("BOB_ICA_SKILLS_DIR", tmp.path());
        let listed = WorkspaceService::new().list_skills(None);
        std::env::remove_var("BOB_ICA_SKILLS_DIR");
        let ica: Vec<_> = listed
            .iter()
            .filter(|skill| skill.scope == "global-ica")
            .map(|skill| skill.slug.as_str())
            .collect();
        assert!(
            ica.contains(&"planning"),
            "ICA instruction packs belong in Skills: {ica:?}"
        );
        assert!(
            ica.contains(&"pptx-ibm"),
            "ICA script packs are skills, not plugins: {ica:?}"
        );
        let planning = listed
            .iter()
            .find(|skill| skill.slug == "planning")
            .expect("planning skill");
        assert!(planning.builtin);
        assert_eq!(planning.scope, "global-ica");
        let pptx = listed
            .iter()
            .find(|skill| skill.slug == "pptx-ibm")
            .expect("pptx skill");
        assert!(pptx.builtin);
        assert_eq!(pptx.scope, "global-ica");
    }

    #[test]
    fn distinguishes_personal_skills_from_builtins_using_bundle_markers() {
        let path = isolated_skill();
        let skill_dir = path.parent().unwrap();
        assert!(!super::skill_dir_is_builtin(skill_dir));

        std::fs::write(skill_dir.join(".bob-work-builtin"), "1").unwrap();
        assert!(super::skill_dir_is_builtin(skill_dir));

        let cto_dir = skill_dir.parent().unwrap().join("bob-work-cto-invest");
        std::fs::create_dir_all(&cto_dir).unwrap();
        std::fs::write(cto_dir.join(".bob-work-plugin-id"), "bob-work-cto-invest").unwrap();
        assert!(!super::skill_dir_is_builtin(&cto_dir));
        std::fs::remove_dir_all(skill_dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn meeting_minutes_builtin_skill_has_the_expected_professional_structure() {
        let (metadata, body) = parse_frontmatter(MEETING_MINUTES_SKILL);
        assert_eq!(
            metadata.get("name").and_then(Value::as_str),
            Some("Meeting minutes")
        );
        assert_eq!(
            metadata.get("icon").and_then(Value::as_str),
            Some("meeting")
        );
        assert!(body.contains("same language as the user's prompt"));
        assert!(body.contains("Never mix languages"));
        assert!(body.contains("Executive summary"));
        assert!(body.contains("Synthèse"));
        assert!(body.contains("| Action | Owner | Due |"));
        assert!(body.contains("Do not add a « Participants » section"));
        assert!(!body.contains("[personne ou À définir]"));
    }

    #[test]
    fn detects_native_plugin_skill_from_builtin_plugin_id() {
        let root = std::env::temp_dir().join("bob-work-builtin-marker-test");
        let skill_dir = root.join("bob-work-docling");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(skill_dir.join(".bob-work-plugin-id"), "builtin-docling").unwrap();
        assert!(super::skill_dir_is_builtin(&skill_dir));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn first_party_agent_skills_are_builtin_by_slug() {
        for slug in super::FIRST_PARTY_AGENT_SKILL_SLUGS {
            let root = std::env::temp_dir().join(format!("bob-agent-skill-{slug}"));
            let skill_dir = root.join(slug);
            std::fs::create_dir_all(&skill_dir).unwrap();
            std::fs::write(skill_dir.join("SKILL.md"), "# test").unwrap();
            assert!(super::skill_is_builtin(&skill_dir, slug));
            std::fs::remove_dir_all(&root).unwrap();
        }
    }
}

fn rfc3339_from_system_time(time: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn skill_timestamps(path: &Path) -> (String, String) {
    let meta = std::fs::metadata(path).ok();
    let modified = meta
        .as_ref()
        .and_then(|item| item.modified().ok())
        .map(rfc3339_from_system_time)
        .unwrap_or_default();
    let created = meta
        .as_ref()
        .and_then(|item| item.created().ok())
        .map(rfc3339_from_system_time)
        .unwrap_or_else(|| modified.clone());
    (created, modified)
}

fn sort_skills_for_display(skills: &mut [Skill]) {
    skills.sort_by(|left, right| match (left.builtin, right.builtin) {
        (false, true) => std::cmp::Ordering::Less,
        (true, false) => std::cmp::Ordering::Greater,
        _ => {
            let left_stamp = if left.updated_at.is_empty() {
                left.created_at.as_str()
            } else {
                left.updated_at.as_str()
            };
            let right_stamp = if right.updated_at.is_empty() {
                right.created_at.as_str()
            } else {
                right.updated_at.as_str()
            };
            right_stamp
                .cmp(left_stamp)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        }
    });
}

const FIRST_PARTY_AGENT_SKILL_SLUGS: &[&str] =
    &["orca-cli", "computer-use", "find-skills", "orchestration"];

fn skill_is_builtin(skill_dir: &Path, slug: &str) -> bool {
    skill_dir_is_builtin(skill_dir) || FIRST_PARTY_AGENT_SKILL_SLUGS.contains(&slug)
}

fn skill_dir_is_builtin(skill_dir: &Path) -> bool {
    if skill_dir.join(".bob-work-builtin").is_file() {
        return true;
    }
    if std::fs::read_to_string(skill_dir.join(".bob-work-plugin-id"))
        .is_ok_and(|value| value.trim().starts_with("builtin-"))
    {
        return true;
    }
    std::fs::read_to_string(skill_dir.join(".bob-work-plugin.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|manifest| manifest.get("builtin").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn skill_markdown_path(root: &Path, slug: &str) -> PathBuf {
    if let Some((parent, child)) = slug.split_once('/') {
        root.join(parent)
            .join("skills")
            .join(child)
            .join("SKILL.md")
    } else {
        root.join(slug).join("SKILL.md")
    }
}

fn read_skill_entry(
    skill_dir: &Path,
    slug: &str,
    scope: &str,
    parent_slug: Option<&str>,
    relative_path: &str,
) -> Option<Skill> {
    let path = skill_dir.join("SKILL.md");
    let content = std::fs::read_to_string(&path).ok()?;
    let (frontmatter, body) = parse_frontmatter(&content);
    let description = frontmatter
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let folder_name = skill_dir
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| slug.to_string());
    let name = frontmatter
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&folder_name)
        .to_string();
    let enabled = !frontmatter
        .get("disable-model-invocation")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let icon = frontmatter
        .get("icon")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let (created_at, updated_at) = skill_timestamps(&path);
    let top_level_slug = parent_slug.unwrap_or(slug);
    let top_level_dir = parent_slug
        .map(|_| {
            skill_dir
                .parent()
                .and_then(|p| p.parent())
                .unwrap_or(skill_dir)
        })
        .unwrap_or(skill_dir);
    let builtin = skill_is_builtin(top_level_dir, top_level_slug);
    Some(Skill {
        slug: slug.to_string(),
        name,
        description,
        content: body,
        source_path: path.to_string_lossy().to_string(),
        scope: scope.to_string(),
        enabled,
        icon,
        builtin,
        created_at,
        updated_at,
        parent_slug: parent_slug.map(str::to_string),
        relative_path: relative_path.to_string(),
        child_skills: Vec::new(),
    })
}

/// Nested skill packs store specialized skills under `skills/<slug>/SKILL.md`.
fn list_nested_skills(
    parent_dir: &Path,
    parent_slug: &str,
    scope: &str,
    parent_builtin: bool,
) -> Vec<Skill> {
    let nested_root = parent_dir.join("skills");
    let Ok(entries) = std::fs::read_dir(&nested_root) else {
        return Vec::new();
    };
    let mut children = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let child_folder = entry.file_name().to_string_lossy().to_string();
            if validate_slug(&child_folder).is_err() {
                return None;
            }
            let child_slug = format!("{parent_slug}/{child_folder}");
            let relative_path = format!("skills/{child_folder}/SKILL.md");
            let mut child = read_skill_entry(
                &entry.path(),
                &child_slug,
                scope,
                Some(parent_slug),
                &relative_path,
            )?;
            child.builtin = parent_builtin || child.builtin;
            Some(child)
        })
        .collect::<Vec<_>>();
    children.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
            .then_with(|| left.slug.cmp(&right.slug))
    });
    children
}

fn validate_skill_ref(slug: &str) -> AppResult<()> {
    if let Some((parent, child)) = slug.split_once('/') {
        if slug.matches('/').count() != 1 {
            return Err(AppError::ValidationFailed(
                "Un skill imbriqué doit utiliser le format parent/enfant.".into(),
            ));
        }
        validate_slug(parent)?;
        validate_slug(child)
    } else {
        validate_slug(slug)
    }
}

fn validate_slug(slug: &str) -> AppResult<()> {
    let valid = !slug.is_empty()
        && slug.len() <= 64
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--");
    if valid {
        Ok(())
    } else {
        Err(AppError::ValidationFailed(
            "Le nom doit utiliser a-z, 0-9 et des tirets simples (64 caractères maximum).".into(),
        ))
    }
}

fn safe_remote_mcp_url(value: &str) -> bool {
    let value = value.trim();
    value.starts_with("https://")
        || value.starts_with("http://localhost")
        || value.starts_with("http://127.0.0.1")
        || value.starts_with("http://[::1]")
}

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(character) if character.is_ascii_alphabetic() || character == '_')
        && chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn apply_env_changes(
    env: &mut Map<String, Value>,
    removed: Vec<String>,
    updates: std::collections::HashMap<String, String>,
) -> AppResult<()> {
    for key in removed {
        let key = key.trim();
        if !key.is_empty() {
            env.remove(key);
        }
    }
    for (key, value) in updates {
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() || value.is_empty() {
            continue;
        }
        if !valid_env_key(key) {
            return Err(AppError::ValidationFailed(format!(
                "Nom de variable d’environnement invalide : {}",
                key
            )));
        }
        env.insert(key.to_string(), Value::String(value.to_string()));
    }
    Ok(())
}

fn parse_frontmatter(content: &str) -> (Value, String) {
    let normalized = content.replace("\r\n", "\n");
    if let Some(rest) = normalized.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---\n") {
            let yaml = &rest[..end];
            let body = rest[end + 5..].trim().to_string();
            let value = serde_yaml::from_str::<serde_yaml::Value>(yaml)
                .ok()
                .and_then(|value| serde_json::to_value(value).ok())
                .unwrap_or_default();
            return (value, body);
        }
    }
    (Value::Object(Map::new()), normalized.trim().to_string())
}

fn redact_mcp_raw(mut value: Value) -> Value {
    if let Some(map) = value.as_object_mut() {
        for key in ["env", "headers", "token", "authorization"] {
            if let Some(existing) = map.get(key).cloned() {
                // Retain only field names so the editor can identify the auth
                // shape without ever receiving the stored values.
                let redacted = existing
                    .as_object()
                    .map(|values| {
                        values
                            .iter()
                            .map(|(name, value)| {
                                let public_api_metadata = matches!(
                                    name.as_str(),
                                    "BOB_WORK_API_KIND"
                                        | "BOB_WORK_API_CREDENTIAL_ONLY"
                                        | "BOB_WORK_API_ID"
                                        | "BOB_WORK_API_BASE_URL"
                                        | "BOB_WORK_API_AUTH_MODE"
                                        | "BOB_WORK_API_AUTH_NAME"
                                );
                                (
                                    name.clone(),
                                    if key == "env" && public_api_metadata {
                                        value.clone()
                                    } else {
                                        Value::String("<redacted>".into())
                                    },
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_else(|| {
                        let mut marker = Map::new();
                        marker.insert("_redacted".into(), Value::Bool(true));
                        marker
                    });
                map.insert(key.to_string(), Value::Object(redacted));
            }
        }
        if let Some(url) = map.get("url").and_then(Value::as_str).map(str::to_string) {
            map.insert("url".into(), Value::String(redact_url_secrets(&url)));
        }
    }
    value
}

fn preserve_redacted_url_secrets(edited: &str, previous: Option<&str>) -> String {
    let Some(previous) = previous else {
        return edited.to_string();
    };
    let (Ok(mut edited_url), Ok(previous_url)) =
        (url::Url::parse(edited), url::Url::parse(previous))
    else {
        return edited.to_string();
    };
    let sensitive = ["api_key", "apikey", "access_token", "token", "key", "auth"];
    let old_pairs: std::collections::HashMap<String, String> = previous_url
        .query_pairs()
        .filter(|(key, _)| sensitive.iter().any(|item| key.eq_ignore_ascii_case(item)))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    if old_pairs.is_empty() {
        return edited.to_string();
    }
    let pairs: Vec<(String, String)> = edited_url
        .query_pairs()
        .map(|(key, value)| {
            let value = if value == "<redacted>" {
                old_pairs
                    .get(key.as_ref())
                    .cloned()
                    .unwrap_or_else(|| value.into_owned())
            } else {
                value.into_owned()
            };
            (key.into_owned(), value)
        })
        .collect();
    edited_url.set_query(None);
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        serializer.append_pair(&key, &value);
    }
    let query = serializer.finish();
    if !query.is_empty() {
        edited_url.set_query(Some(&query));
    }
    edited_url.to_string()
}

fn redact_url_secrets(url: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(url) else {
        return url.to_string();
    };
    let sensitive = ["api_key", "apikey", "access_token", "token", "key", "auth"];
    let mut changed = false;
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(key, value)| {
            if sensitive.iter().any(|item| key.eq_ignore_ascii_case(item)) {
                changed = true;
                (key.to_string(), "<redacted>".into())
            } else {
                (key.to_string(), value.to_string())
            }
        })
        .collect();
    if !changed {
        return url.to_string();
    }
    parsed.set_query(None);
    if !pairs.is_empty() {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in pairs {
            serializer.append_pair(&key, &value);
        }
        parsed.set_query(Some(&serializer.finish()));
    }
    parsed.to_string()
}
