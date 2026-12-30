use super::model::*;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub trait PackAdapter {
    fn id(&self) -> &'static str;
    fn detect(&self, root: &Path, source: &str) -> u16;
    fn inspect(&self, root: &Path, source: PackSource) -> Result<CapabilityPack, String>;
}

struct UniversalAdapter {
    id: &'static str,
}

pub fn adapter_ids() -> Vec<&'static str> {
    vec![
        "agent-plugins-v1",
        "ecc",
        "wshobson-agents",
        "bmad",
        "superpowers",
        "agent-skills",
    ]
}

pub fn select_adapter(root: &Path, source: &str) -> Box<dyn PackAdapter> {
    let adapters: Vec<UniversalAdapter> = vec![
        UniversalAdapter {
            id: "agent-plugins-v1",
        },
        UniversalAdapter { id: "ecc" },
        UniversalAdapter {
            id: "wshobson-agents",
        },
        UniversalAdapter { id: "bmad" },
        UniversalAdapter { id: "superpowers" },
        UniversalAdapter { id: "agent-skills" },
    ];
    let selected = adapters
        .into_iter()
        .max_by_key(|adapter| adapter.detect(root, source))
        .unwrap_or(UniversalAdapter { id: "agent-skills" });
    Box::new(selected)
}

pub fn validate_execution_contracts(pack: &CapabilityPack) -> Result<(), String> {
    for component in pack
        .components
        .iter()
        .filter(|component| matches!(component.kind, ComponentKind::Agent | ComponentKind::Team))
    {
        let contract = component
            .metadata
            .get("deliveryContract")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                format!(
                    "Component `{}` has an invalid deliveryContract; expected an object",
                    component.id
                )
            })?;
        for key in ["requiredFormats", "optionalFormats"] {
            if contract.get(key).is_some_and(|value| {
                value
                    .as_array()
                    .is_none_or(|items| items.iter().any(|item| !item.is_string()))
            }) {
                return Err(format!(
                    "Component `{}` has invalid deliveryContract.{key}; expected a string array",
                    component.id
                ));
            }
        }
        let policy = component
            .metadata
            .get("verificationPolicy")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                format!(
                    "Component `{}` has an invalid verificationPolicy; expected an object",
                    component.id
                )
            })?;
        if policy
            .get("maxRepairAttempts")
            .is_some_and(|value| value.as_u64().is_none_or(|attempts| attempts > 3))
        {
            return Err(format!(
                "Component `{}` has invalid verificationPolicy.maxRepairAttempts; expected 0..3",
                component.id
            ));
        }
    }
    Ok(())
}

impl PackAdapter for UniversalAdapter {
    fn id(&self) -> &'static str {
        self.id
    }

    fn detect(&self, root: &Path, source: &str) -> u16 {
        let lower = source.to_ascii_lowercase();
        match self.id {
            "agent-plugins-v1" if is_agent_plugin_v1(root) => 1000,
            "ecc"
                if lower.contains("affaan-m/ecc")
                    || exists_any(root, &[".claude-plugin", "the-longform-guide.md"]) =>
            {
                1100
            }
            "wshobson-agents" if lower.contains("wshobson/agents") => 1100,
            "bmad"
                if lower.contains("bmad-method") || exists_any(root, &["_bmad", "bmad-method"]) =>
            {
                1100
            }
            "superpowers"
                if lower.contains("obra/superpowers")
                    || exists_any(root, &["skills/using-superpowers"]) =>
            {
                1100
            }
            "agent-skills" if contains_named(root, "SKILL.md") => 500,
            _ => 0,
        }
    }

    fn inspect(&self, root: &Path, source: PackSource) -> Result<CapabilityPack, String> {
        let manifest = plugin_manifest(root).and_then(|p| read_json(&p).ok());
        if self.id == "agent-plugins-v1" {
            validate_agent_plugin_v1(manifest.as_ref())?;
        }
        let source_slug = source
            .requested
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("pack");
        let id = manifest
            .as_ref()
            .and_then(|v| v.get("name").or_else(|| v.get("id")))
            .and_then(Value::as_str)
            .map(slug)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| slug(source_slug.trim_end_matches(".git")));
        let name = manifest
            .as_ref()
            .and_then(|v| v.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_string();
        let version = manifest
            .as_ref()
            .and_then(|v| v.get("version"))
            .and_then(Value::as_str)
            .unwrap_or("0.0.0+source")
            .to_string();
        let description = manifest
            .as_ref()
            .and_then(|v| v.get("description"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut components = Vec::new();
        let mut seen = HashSet::new();
        walk(root, root, &mut |path, relative| {
            let rel = relative.replace('\\', "/");
            let file = path.file_name().and_then(|v| v.to_str()).unwrap_or("");
            let lower = rel.to_ascii_lowercase();
            let parent = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|v| v.to_str())
                .unwrap_or("");
            let kind = if file.eq_ignore_ascii_case("SKILL.md") {
                Some(ComponentKind::Skill)
            } else if is_doc(path) && directory_segment(&lower, "agents") {
                Some(ComponentKind::Agent)
            } else if is_doc(path) && directory_segment(&lower, "teams") {
                Some(ComponentKind::Team)
            } else if is_yaml_or_json(path)
                && (directory_segment(&lower, "workflows") || lower.contains("workflow"))
            {
                Some(ComponentKind::Workflow)
            } else if is_doc(path) && directory_segment(&lower, "commands") {
                Some(ComponentKind::Command)
            } else if is_doc(path)
                && (directory_segment(&lower, "rules") || directory_segment(&lower, "instructions"))
            {
                Some(ComponentKind::Rule)
            } else {
                None
            };
            if let Some(kind) = kind {
                let raw_name = if file.eq_ignore_ascii_case("SKILL.md") {
                    parent
                } else {
                    path.file_stem().and_then(|v| v.to_str()).unwrap_or(file)
                };
                let component_id = format!("{}/{}", id, slug(raw_name));
                if seen.insert((format!("{:?}", kind), component_id.clone())) {
                    let (title, desc) = doc_metadata(path, raw_name);
                    let open_workflow = kind == ComponentKind::Workflow
                        && fs::read_to_string(path)
                            .ok()
                            .and_then(|text| serde_yaml::from_str::<Value>(&text).ok())
                            .and_then(|value| {
                                value
                                    .pointer("/document/dsl")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                            .is_some_and(|dsl| dsl.starts_with("1."));
                    let level = match kind {
                        ComponentKind::Skill => CompatibilityLevel::Native,
                        ComponentKind::Agent | ComponentKind::Team => CompatibilityLevel::Adapted,
                        ComponentKind::Workflow if open_workflow => CompatibilityLevel::Emulated,
                        ComponentKind::Workflow => CompatibilityLevel::Unsupported,
                        _ => CompatibilityLevel::InstructionOnly,
                    };
                    let notes = match kind {
                        ComponentKind::Workflow if open_workflow => vec![
                            "Open Workflow 1.x is compiled into the Bob Work execution IR".into(),
                        ],
                        ComponentKind::Workflow => vec![
                            "Workflow-like source is registered for provenance but is not Open Workflow 1.x".into(),
                        ],
                        ComponentKind::Agent | ComponentKind::Team => {
                            vec!["Provider-specific tools and models require runtime mapping".into()]
                        }
                        _ => Vec::new(),
                    };
                    let metadata = component_metadata(path, &kind);
                    components.push(PackComponent {
                        id: component_id,
                        kind,
                        name: title,
                        description: desc,
                        source_path: rel,
                        compatibility: compatibility(level, notes),
                        metadata,
                    });
                }
            }
        })?;
        if let Some(value) = manifest.as_ref() {
            add_manifest_components(
                value,
                &id,
                &mut components,
                &mut seen,
                self.id == "agent-plugins-v1",
            );
        }
        components.sort_by(|a, b| {
            format!("{:?}:{}", a.kind, a.id).cmp(&format!("{:?}:{}", b.kind, b.id))
        });
        let mut warnings = scan_portability(root);
        if components.is_empty() {
            warnings.push("No portable component was discovered".into());
        }
        Ok(CapabilityPack {
            schema_version: PACK_SCHEMA_VERSION.into(),
            id,
            name,
            version,
            description,
            adapter: self.id().into(),
            source,
            components,
            dependencies: vec![],
            permissions: manifest_permissions(manifest.as_ref()),
            warnings,
            metadata: BTreeMap::new(),
        })
    }
}

fn add_manifest_components(
    value: &Value,
    pack_id: &str,
    out: &mut Vec<PackComponent>,
    seen: &mut HashSet<(String, String)>,
    standard_v1: bool,
) {
    let roots = [
        ("skills", ComponentKind::Skill, CompatibilityLevel::Native),
        ("agents", ComponentKind::Agent, CompatibilityLevel::Adapted),
        ("teams", ComponentKind::Team, CompatibilityLevel::Adapted),
        (
            "workflows",
            ComponentKind::Workflow,
            CompatibilityLevel::Partial,
        ),
        (
            "commands",
            ComponentKind::Command,
            CompatibilityLevel::InstructionOnly,
        ),
        ("hooks", ComponentKind::Hook, CompatibilityLevel::Blocked),
        (
            "rules",
            ComponentKind::Rule,
            CompatibilityLevel::InstructionOnly,
        ),
        (
            "schedules",
            ComponentKind::Schedule,
            CompatibilityLevel::Adapted,
        ),
    ];
    let bob = value.get("extensions").and_then(|v| v.get("bobWork"));
    for (field, kind, level) in roots {
        let standard_field = (!standard_v1 || field == "skills")
            .then(|| value.get(field))
            .flatten();
        let list = standard_field
            .or_else(|| bob.and_then(|v| v.get(field)))
            .and_then(Value::as_array);
        for (index, item) in list.into_iter().flatten().enumerate() {
            let raw = item
                .as_str()
                .or_else(|| {
                    item.get("id")
                        .or_else(|| item.get("name"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("component");
            let id = format!("{pack_id}/{}", slug(raw.trim_end_matches("/SKILL.md")));
            if seen.insert((format!("{:?}", kind), id.clone())) {
                out.push(PackComponent {
                    id,
                    kind: kind.clone(),
                    name: raw.to_string(),
                    description: item
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    source_path: item
                        .get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    compatibility: compatibility(level.clone(), Vec::new()),
                    metadata: manifest_component_metadata(item, &kind, index),
                });
            }
        }
    }
    if let Some(servers) = value
        .get("mcpServers")
        .or_else(|| value.get("mcp_servers"))
        .and_then(Value::as_object)
    {
        for (name, definition) in servers {
            let id = format!("{pack_id}/{}", slug(name));
            let description = definition
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let transport = if definition.get("url").and_then(Value::as_str).is_some() {
                definition
                    .get("type")
                    .or_else(|| definition.get("transport"))
                    .and_then(Value::as_str)
                    .unwrap_or("streamable-http")
            } else {
                "stdio"
            };
            out.push(PackComponent {
                id,
                kind: ComponentKind::Mcp,
                name: name.clone(),
                description,
                source_path: String::new(),
                compatibility: compatibility(
                    CompatibilityLevel::Adapted,
                    vec![
                        "Activation is explicit and uses Bob Work's managed MCP namespace".into(),
                        "Secrets remain unresolved references".into(),
                    ],
                ),
                metadata: BTreeMap::from([
                    ("mcpDefinition".into(), definition.clone()),
                    ("transport".into(), Value::String(transport.to_string())),
                ]),
            });
        }
    }
}

fn is_agent_plugin_v1(root: &Path) -> bool {
    if root.join("agent-plugin.json").is_file() {
        return true;
    }
    plugin_manifest(root)
        .and_then(|path| read_json(&path).ok())
        .and_then(|value| {
            value
                .get("$schema")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .is_some_and(|schema| schema.contains("agent-plugins.org/schemas/1."))
}

fn validate_agent_plugin_v1(manifest: Option<&Value>) -> Result<(), String> {
    let manifest = manifest.ok_or("Agent Plugins v1 manifest is missing or invalid JSON")?;
    let schema = manifest
        .get("$schema")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !schema.contains("agent-plugins.org/schemas/1.") {
        return Err("Agent Plugins manifest must reference an audited 1.x schema".into());
    }
    for field in ["name", "version"] {
        if manifest.get(field).and_then(Value::as_str).is_none() {
            return Err(format!("Agent Plugins v1 manifest needs string `{field}`"));
        }
    }
    if manifest
        .get("skills")
        .is_some_and(|value| !value.is_array())
    {
        return Err("Agent Plugins v1 `skills` must be an array".into());
    }
    if manifest
        .get("mcpServers")
        .is_some_and(|value| !value.is_object())
    {
        return Err("Agent Plugins v1 `mcpServers` must be an object".into());
    }
    Ok(())
}

fn plugin_manifest(root: &Path) -> Option<PathBuf> {
    [
        "plugin.json",
        ".claude-plugin/plugin.json",
        ".codex-plugin/plugin.json",
        "agent-plugin.json",
        ".bob-work-plugin.json",
    ]
    .iter()
    .map(|p| root.join(p))
    .find(|p| p.is_file())
}
fn read_json(path: &Path) -> Result<Value, String> {
    serde_json::from_str(&fs::read_to_string(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn manifest_permissions(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| v.get("permissions"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().or_else(|| v.get("type").and_then(Value::as_str)))
        .map(str::to_string)
        .collect()
}
fn exists_any(root: &Path, names: &[&str]) -> bool {
    names.iter().any(|n| root.join(n).exists())
}
fn contains_named(root: &Path, name: &str) -> bool {
    let mut found = false;
    let _ = walk(root, root, &mut |p, _| {
        if p.file_name().and_then(|v| v.to_str()) == Some(name) {
            found = true
        }
    });
    found
}
fn directory_segment(path: &str, segment: &str) -> bool {
    path.split('/').any(|part| part == segment)
}
fn is_doc(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|v| v.to_str())
            .map(|v| v.to_ascii_lowercase())
            .as_deref(),
        Some("md" | "mdx")
    )
}
fn is_yaml_or_json(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|v| v.to_str())
            .map(|v| v.to_ascii_lowercase())
            .as_deref(),
        Some("yaml" | "yml" | "json")
    )
}
fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase())
        } else if !out.ends_with('-') {
            out.push('-')
        }
    }
    out.trim_matches('-').to_string()
}
fn doc_metadata(path: &Path, fallback: &str) -> (String, String) {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut name = None;
    let mut desc = None;
    if text.starts_with("---") {
        for line in text.lines().skip(1).take_while(|l| *l != "---") {
            if let Some(v) = line.strip_prefix("name:") {
                name = Some(v.trim().trim_matches('"').to_string())
            }
            if let Some(v) = line.strip_prefix("description:") {
                desc = Some(v.trim().trim_matches('"').to_string())
            }
        }
    }
    (
        name.unwrap_or_else(|| fallback.to_string()),
        desc.unwrap_or_default(),
    )
}
fn component_metadata(path: &Path, kind: &ComponentKind) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    if !matches!(kind, ComponentKind::Agent | ComponentKind::Team) {
        return metadata;
    }
    let text = fs::read_to_string(path).unwrap_or_default();
    let frontmatter = text
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("---"))
        .and_then(|(yaml, _)| serde_yaml::from_str::<Value>(yaml).ok())
        .unwrap_or(Value::Null);
    let tools: Vec<String> = frontmatter
        .get("tools")
        .map(|value| {
            value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .or_else(|| {
                    value
                        .as_str()
                        .map(|raw| raw.split(',').map(|item| item.trim().to_string()).collect())
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
    metadata.insert(
        "tools".into(),
        Value::Array(tools.iter().cloned().map(Value::String).collect()),
    );
    let mut capabilities: Vec<String> = tools
        .iter()
        .filter_map(|tool| map_capability(tool))
        .map(str::to_string)
        .collect();
    capabilities.sort();
    capabilities.dedup();
    metadata.insert(
        "capabilities".into(),
        Value::Array(capabilities.iter().cloned().map(Value::String).collect()),
    );
    let model = frontmatter
        .get("model")
        .and_then(Value::as_str)
        .map(map_model_class)
        .unwrap_or("inherit");
    metadata.insert("preferredModelClass".into(), Value::String(model.into()));
    let can_delegate = capabilities
        .iter()
        .any(|capability| capability == "delegate")
        || frontmatter
            .get("canDelegate")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    metadata.insert("canDelegate".into(), Value::Bool(can_delegate));
    if let Some(depth) = frontmatter
        .get("maxDelegationDepth")
        .and_then(Value::as_u64)
    {
        metadata.insert("maxDelegationDepth".into(), Value::from(depth.min(8)));
    }
    normalize_execution_contract(&frontmatter, kind, &mut metadata);
    metadata
}

fn string_values(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|value| {
            value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .or_else(|| {
                    value.as_str().map(|raw| {
                        raw.split(',')
                            .map(str::trim)
                            .filter(|item| !item.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                })
        })
        .unwrap_or_default()
}

fn normalize_execution_contract(
    source: &Value,
    kind: &ComponentKind,
    metadata: &mut BTreeMap<String, Value>,
) {
    let tools = string_values(source.get("tools"));
    let permissions = string_values(source.get("permissions"));
    let formats = string_values(
        source
            .get("outputFormats")
            .or_else(|| source.get("formats"))
            .or_else(|| source.get("produces")),
    );
    let members = if *kind == ComponentKind::Team {
        source
            .get("members")
            .or_else(|| source.get("agents"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|member| {
                member.as_str().or_else(|| {
                    ["componentId", "component_id", "agent", "ref", "id"]
                        .into_iter()
                        .find_map(|key| member.get(key).and_then(Value::as_str))
                })
            })
            .map(str::to_string)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    metadata
        .entry("tools".into())
        .or_insert_with(|| Value::Array(tools.iter().cloned().map(Value::String).collect()));
    metadata.entry("capabilities".into()).or_insert_with(|| {
        let mut capabilities = tools
            .iter()
            .filter_map(|tool| map_capability(tool))
            .map(str::to_string)
            .collect::<Vec<_>>();
        capabilities.sort();
        capabilities.dedup();
        Value::Array(capabilities.into_iter().map(Value::String).collect())
    });
    metadata.insert(
        "permissions".into(),
        Value::Array(permissions.into_iter().map(Value::String).collect()),
    );
    metadata.insert(
        "outputFormats".into(),
        Value::Array(formats.iter().cloned().map(Value::String).collect()),
    );
    metadata.insert(
        "members".into(),
        Value::Array(members.into_iter().map(Value::String).collect()),
    );
    metadata.insert(
        "deliveryContract".into(),
        source
            .get("deliveryContract")
            .or_else(|| source.get("deliverableContract"))
            .cloned()
            .unwrap_or_else(|| {
                serde_json::json!({
                    "requiresWorkspaceChange": !formats.is_empty(),
                    "requiredFormats": formats
                })
            }),
    );
    metadata.insert(
        "verificationPolicy".into(),
        source
            .get("verificationPolicy")
            .cloned()
            .unwrap_or_else(|| {
                serde_json::json!({
                    "requireAgentExecution": true,
                    "validateDeclaredDeliverables": true,
                    "maxRepairAttempts": 1
                })
            }),
    );
}

fn manifest_component_metadata(
    item: &Value,
    kind: &ComponentKind,
    index: usize,
) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::from([("manifestIndex".into(), Value::from(index))]);
    normalize_execution_contract(item, kind, &mut metadata);
    metadata
}
fn map_capability(tool: &str) -> Option<&'static str> {
    let normalized = tool.to_ascii_lowercase();
    Some(if matches!(normalized.as_str(), "read" | "read_file") {
        "read"
    } else if matches!(normalized.as_str(), "grep" | "glob" | "search") {
        "search"
    } else if matches!(
        normalized.as_str(),
        "write" | "edit" | "write_file" | "edit_file"
    ) {
        "edit"
    } else if matches!(normalized.as_str(), "bash" | "shell" | "run_command") {
        "execute"
    } else if normalized.starts_with("web") {
        "web"
    } else if normalized.contains("mcp") {
        "mcp"
    } else if matches!(normalized.as_str(), "task" | "subagent" | "spawn_subagent") {
        "delegate"
    } else if normalized.contains("todo") {
        "todo"
    } else {
        return None;
    })
}
fn map_model_class(model: &str) -> &'static str {
    match model.to_ascii_lowercase().as_str() {
        "haiku" => "fast",
        "sonnet" => "balanced",
        "opus" => "reasoning-high",
        _ => "inherit",
    }
}
fn scan_portability(root: &Path) -> Vec<String> {
    let mut flags = HashSet::new();
    let _ = walk(root, root, &mut |p, _| {
        if !is_doc(p) {
            return;
        }
        let text = fs::read_to_string(p).unwrap_or_default();
        for (needle, label) in [
            (".claude/", "Claude-specific path"),
            (".codex/", "Codex-specific path"),
            ("TodoWrite", "provider-specific tool TodoWrite"),
            ("WebSearch", "provider-specific tool WebSearch"),
            ("model: opus", "provider-specific model opus"),
            ("model: sonnet", "provider-specific model sonnet"),
        ] {
            if text.contains(needle) {
                flags.insert(label.to_string());
            }
        }
    });
    let mut v: Vec<_> = flags.into_iter().collect();
    v.sort();
    v
}

pub fn walk(
    root: &Path,
    current: &Path,
    visit: &mut dyn FnMut(&Path, String),
) -> Result<(), String> {
    if current != root
        && fs::symlink_metadata(current)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
    {
        let target = current.canonicalize().map_err(|e| e.to_string())?;
        let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
        if !target.starts_with(&canonical_root) {
            return Err(format!("Symlink escapes the pack: {}", current.display()));
        }
        // Internal aliases are safe but need not duplicate components/files.
        return Ok(());
    }
    if current.is_dir() {
        for entry in fs::read_dir(current).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            if matches!(
                name.to_str(),
                Some(".git" | "node_modules" | "target" | ".venv")
            ) {
                continue;
            }
            walk(root, &entry.path(), visit)?;
        }
    } else {
        let rel = current
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .to_string();
        visit(current, rel);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_skill() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("skills")).unwrap();
        fs::create_dir(d.path().join("skills/a")).unwrap();
        fs::write(
            d.path().join("skills/a/SKILL.md"),
            "---\nname: A\ndescription: test\n---\nbody",
        )
        .unwrap();
        let a = select_adapter(d.path(), d.path().to_str().unwrap());
        let p = a
            .inspect(
                d.path(),
                PackSource {
                    requested: "local".into(),
                    resolved_ref: "local".into(),
                    commit: None,
                },
            )
            .unwrap();
        assert_eq!(p.components.len(), 1);
        assert_eq!(
            p.components[0].compatibility.level,
            CompatibilityLevel::Native
        )
    }
    #[test]
    fn maps_agent_tools_and_model_classes() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("agents")).unwrap();
        fs::write(
            d.path().join("agents/reviewer.md"),
            "---\nname: Reviewer\ntools: [Read, Grep, Edit, Bash, Task, WebSearch, TodoWrite, MCP]\nmodel: sonnet\n---\nReview safely.",
        ).unwrap();
        let adapter = select_adapter(d.path(), "github:wshobson/agents");
        let pack = adapter
            .inspect(
                d.path(),
                PackSource {
                    requested: "github:wshobson/agents".into(),
                    resolved_ref: "fixture".into(),
                    commit: None,
                },
            )
            .unwrap();
        let agent = pack
            .components
            .iter()
            .find(|component| component.kind == ComponentKind::Agent)
            .unwrap();
        assert_eq!(agent.metadata["preferredModelClass"], "balanced");
        assert_eq!(agent.metadata["canDelegate"], true);
        let capabilities = agent.metadata["capabilities"].as_array().unwrap();
        assert!(capabilities.contains(&Value::String("read".into())));
        assert!(capabilities.contains(&Value::String("delegate".into())));
        assert!(capabilities.contains(&Value::String("mcp".into())));
    }

    #[test]
    fn detects_all_required_adapter_fixtures_without_network() {
        let cases = [
            ("github:affaan-m/ecc", "ecc"),
            ("github:wshobson/agents", "wshobson-agents"),
            ("github:bmad-code-org/BMAD-METHOD", "bmad"),
            ("github:obra/superpowers", "superpowers"),
        ];
        for (source, expected) in cases {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("skills/example")).unwrap();
            fs::write(
                dir.path().join("skills/example/SKILL.md"),
                "---\nname: Example\n---",
            )
            .unwrap();
            assert_eq!(select_adapter(dir.path(), source).id(), expected);
        }
        let skill = tempfile::tempdir().unwrap();
        fs::write(skill.path().join("SKILL.md"), "---\nname: Example\n---").unwrap();
        assert_eq!(select_adapter(skill.path(), "local").id(), "agent-skills");

        let plugin = tempfile::tempdir().unwrap();
        fs::write(
            plugin.path().join("agent-plugin.json"),
            r#"{
          "$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
          "name":"fixture", "version":"1.0.0", "skills": [], "mcpServers": {}
        }"#,
        )
        .unwrap();
        assert_eq!(
            select_adapter(plugin.path(), "local").id(),
            "agent-plugins-v1"
        );
    }

    #[test]
    fn agent_plugins_only_reads_bob_extensions_for_nonstandard_primitives() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("agent-plugin.json"),
            r#"{
          "$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
          "name":"fixture", "version":"1.0.0",
          "agents":[{"id":"must-not-import"}],
          "extensions":{"bobWork":{"agents":[{"id":"portable-agent"}]}}
        }"#,
        )
        .unwrap();
        let adapter = select_adapter(dir.path(), "local");
        let pack = adapter
            .inspect(
                dir.path(),
                PackSource {
                    requested: "local".into(),
                    resolved_ref: "local".into(),
                    commit: None,
                },
            )
            .unwrap();
        assert!(pack
            .components
            .iter()
            .any(|component| component.id == "fixture/portable-agent"));
        assert!(!pack
            .components
            .iter()
            .any(|component| component.id == "fixture/must-not-import"));
    }

    #[test]
    fn agent_plugin_mcp_definition_is_preserved_for_managed_projection() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("agent-plugin.json"),
            r#"{
          "$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
          "name":"fixture", "version":"1.0.0", "skills": [],
          "mcpServers": {
            "search": {
              "description":"Private search",
              "command":"node",
              "args":["server.js"],
              "env":{"TOKEN":"${SEARCH_TOKEN}"}
            }
          }
        }"#,
        )
        .unwrap();
        let pack = select_adapter(dir.path(), "local")
            .inspect(
                dir.path(),
                PackSource {
                    requested: "local".into(),
                    resolved_ref: "local".into(),
                    commit: None,
                },
            )
            .unwrap();
        let mcp = pack
            .components
            .iter()
            .find(|component| component.kind == ComponentKind::Mcp)
            .unwrap();
        assert_eq!(mcp.description, "Private search");
        assert_eq!(mcp.metadata["transport"], "stdio");
        assert_eq!(mcp.metadata["mcpDefinition"]["command"], "node");
        assert_eq!(
            mcp.metadata["mcpDefinition"]["env"]["TOKEN"],
            "${SEARCH_TOKEN}"
        );
    }

    #[test]
    fn rejects_malformed_agent_plugin_v1() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("agent-plugin.json"),
            r#"{
          "$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
          "name":"fixture", "skills": {}
        }"#,
        )
        .unwrap();
        let adapter = select_adapter(dir.path(), "local");
        assert!(adapter
            .inspect(
                dir.path(),
                PackSource {
                    requested: "local".into(),
                    resolved_ref: "local".into(),
                    commit: None
                }
            )
            .unwrap_err()
            .contains("version"));
    }

    #[test]
    fn normalizes_legacy_agents_to_universal_execution_contract() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("agents")).unwrap();
        fs::write(
            dir.path().join("agents/architect.md"),
            "---\nname: Architect\ntools: [Read, Write]\nformats: [md]\n---\nDesign systems.",
        )
        .unwrap();
        let pack = select_adapter(dir.path(), "local")
            .inspect(
                dir.path(),
                PackSource {
                    requested: "local".into(),
                    resolved_ref: "local".into(),
                    commit: None,
                },
            )
            .unwrap();
        validate_execution_contracts(&pack).unwrap();
        let agent = pack
            .components
            .iter()
            .find(|component| component.kind == ComponentKind::Agent)
            .unwrap();
        assert_eq!(agent.metadata["outputFormats"], serde_json::json!(["md"]));
        assert_eq!(
            agent.metadata["deliveryContract"]["requiredFormats"],
            serde_json::json!(["md"])
        );
        assert_eq!(agent.metadata["verificationPolicy"]["maxRepairAttempts"], 1);
    }

    #[test]
    fn rejects_invalid_agent_delivery_contract() {
        let mut pack = CapabilityPack {
            schema_version: PACK_SCHEMA_VERSION.into(),
            id: "bad".into(),
            name: "Bad".into(),
            version: "1.0.0".into(),
            description: String::new(),
            adapter: "ecc".into(),
            source: PackSource {
                requested: "local".into(),
                resolved_ref: "local".into(),
                commit: None,
            },
            components: vec![],
            dependencies: vec![],
            permissions: vec![],
            warnings: vec![],
            metadata: BTreeMap::new(),
        };
        pack.components.push(PackComponent {
            id: "bad/agent".into(),
            kind: ComponentKind::Agent,
            name: "Agent".into(),
            description: String::new(),
            source_path: "agents/agent.md".into(),
            compatibility: compatibility(CompatibilityLevel::Adapted, Vec::new()),
            metadata: BTreeMap::from([
                ("deliveryContract".into(), Value::String("invalid".into())),
                (
                    "verificationPolicy".into(),
                    serde_json::json!({ "maxRepairAttempts": 1 }),
                ),
            ]),
        });
        assert!(validate_execution_contracts(&pack)
            .unwrap_err()
            .contains("deliveryContract"));
    }
}
