use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const PACK_SCHEMA_VERSION: &str = "1.0.0";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CompatibilityLevel {
    Native,
    Adapted,
    Emulated,
    InstructionOnly,
    Partial,
    Unsupported,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentCompatibility {
    pub level: CompatibilityLevel,
    pub provider: String,
    pub runtime: String,
    pub operating_systems: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ComponentKind {
    Skill,
    Agent,
    Team,
    Workflow,
    Command,
    Rule,
    Mode,
    Mcp,
    Tool,
    Hook,
    Schedule,
    Integration,
    Runtime,
    Asset,
    MemoryPolicy,
    Evaluation,
}

impl ComponentKind {
    pub fn parse(value: &str) -> Option<Self> {
        Some(
            match value.trim().to_ascii_lowercase().trim_end_matches('s') {
                "skill" => Self::Skill,
                "agent" => Self::Agent,
                "team" => Self::Team,
                "workflow" => Self::Workflow,
                "command" => Self::Command,
                "rule" => Self::Rule,
                "mode" => Self::Mode,
                "mcp" => Self::Mcp,
                "tool" => Self::Tool,
                "hook" => Self::Hook,
                "schedule" => Self::Schedule,
                "integration" => Self::Integration,
                "runtime" => Self::Runtime,
                "asset" => Self::Asset,
                "memory-policy" | "memory" => Self::MemoryPolicy,
                "evaluation" => Self::Evaluation,
                _ => return None,
            },
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallSelection {
    pub profile: String,
    pub include: Vec<ComponentKind>,
    pub exclude: Vec<ComponentKind>,
    pub only: Vec<String>,
}

impl InstallSelection {
    pub fn includes(&self, component: &PackComponent) -> bool {
        if !self.only.is_empty()
            && !self
                .only
                .iter()
                .any(|id| id == &component.id || component.id.ends_with(&format!("/{id}")))
        {
            return false;
        }
        if self.exclude.contains(&component.kind) {
            return false;
        }
        if self.include.contains(&component.kind) {
            return true;
        }
        match self.profile.as_str() {
            "minimal" => component.kind == ComponentKind::Skill,
            "full" => true,
            "custom" => false,
            _ => !matches!(
                component.kind,
                ComponentKind::Hook
                    | ComponentKind::Integration
                    | ComponentKind::MemoryPolicy
                    | ComponentKind::Evaluation
            ),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackComponent {
    pub id: String,
    pub kind: ComponentKind,
    pub name: String,
    pub description: String,
    pub source_path: String,
    pub compatibility: ComponentCompatibility,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDefinition {
    pub id: String,
    pub pack_id: String,
    pub name: String,
    pub description: String,
    pub instructions_path: String,
    pub capabilities: Vec<String>,
    pub preferred_model_class: String,
    pub reasoning_effort: Option<String>,
    pub can_delegate: bool,
    pub allowed_delegates: Vec<String>,
    pub max_delegation_depth: u8,
    pub max_parallel_delegates: u8,
    pub compatibility: ComponentCompatibility,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamMemberReference {
    pub component_id: String,
    pub role: Option<String>,
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TeamMode {
    Coordinate,
    Route,
    Broadcast,
    Tasks,
    Graph,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamDefinition {
    pub id: String,
    pub pack_id: String,
    pub name: String,
    pub description: String,
    pub leader: Option<String>,
    pub members: Vec<TeamMemberReference>,
    pub mode: TeamMode,
    pub max_iterations: u16,
    pub max_depth: u8,
    pub max_parallelism: u8,
    pub synthesis_policy: Option<String>,
    pub compatibility: ComponentCompatibility,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackSource {
    pub requested: String,
    pub resolved_ref: String,
    pub commit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityPack {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub adapter: String,
    pub source: PackSource,
    pub components: Vec<PackComponent>,
    pub dependencies: Vec<String>,
    pub permissions: Vec<String>,
    pub warnings: Vec<String>,
    pub metadata: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedFile {
    pub path: String,
    pub sha256: String,
    pub owner: String,
    pub projection: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPack {
    pub schema_version: u32,
    pub pack_id: String,
    pub pack_version: String,
    pub source: String,
    pub resolved_ref: String,
    pub commit: Option<String>,
    pub installed_at: String,
    pub profile: String,
    pub adapter: String,
    pub enabled: bool,
    pub components: Vec<PackComponent>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub files: Vec<OwnedFile>,
    #[serde(default)]
    pub projections: Vec<ManagedProjection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedProjection {
    pub component_id: String,
    pub path: String,
    pub files: Vec<OwnedFile>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationPlan {
    pub operation: String,
    pub pack: CapabilityPack,
    pub destination: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub executable_files: Vec<String>,
    pub sensitive_permissions: Vec<String>,
    pub selected_component_count: usize,
    pub excluded_component_count: usize,
    pub selection: InstallSelection,
    pub dry_run: bool,
}

pub fn compatibility(
    level: CompatibilityLevel,
    notes: impl Into<Vec<String>>,
) -> ComponentCompatibility {
    ComponentCompatibility {
        level,
        provider: "provider-independent".into(),
        runtime: "bob-work".into(),
        operating_systems: vec![std::env::consts::OS.into()],
        notes: notes.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn component(kind: ComponentKind, id: &str) -> PackComponent {
        PackComponent {
            id: format!("pack/{id}"),
            kind,
            name: id.into(),
            description: String::new(),
            source_path: String::new(),
            compatibility: compatibility(CompatibilityLevel::Native, vec![]),
            metadata: BTreeMap::new(),
        }
    }

    #[test]
    fn profiles_and_explicit_selectors_are_enforced() {
        let skill = component(ComponentKind::Skill, "skill");
        let hook = component(ComponentKind::Hook, "hook");
        let minimal = InstallSelection {
            profile: "minimal".into(),
            ..Default::default()
        };
        assert!(minimal.includes(&skill));
        assert!(!minimal.includes(&hook));
        let full_without_hooks = InstallSelection {
            profile: "full".into(),
            exclude: vec![ComponentKind::Hook],
            ..Default::default()
        };
        assert!(!full_without_hooks.includes(&hook));
        let custom = InstallSelection {
            profile: "custom".into(),
            include: vec![ComponentKind::Hook],
            only: vec!["hook".into()],
            ..Default::default()
        };
        assert!(custom.includes(&hook));
        assert!(!custom.includes(&skill));
    }
}
