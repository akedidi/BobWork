//! ICA (IBM Consulting Advantage) skill catalog.
//!
//! Every pack in `~/Documents/skills` is a SKILL.md skill (scripts and templates
//! included). They surface in Skills → ICA. Legacy `builtin-ica-*` plugin rows
//! are retired on startup.

use crate::db::Database;
use crate::error::AppResult;
use crate::models::workspace::Skill;
use crate::services::plugin::catalog_slug_keys;
use crate::services::plugin_deploy::PluginDeployService;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tracing::info;

pub const ICA_SCOPE: &str = "global-ica";

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct IcaPack {
    pub folder: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub capabilities: &'static [&'static str],
}

/// Edge-only or duplicate packs that must not land in Bob Work.
const SKIPPED: &[&str] = &[
    "edge-help",
    "client-theme",
    "using-ai",
    "using-superpowers",
    "skill-creator",
];

pub const ICA_PACKS: &[IcaPack] = &[
    IcaPack {
        folder: "planning",
        name: "Planning",
        icon: "ica",
        capabilities: &["plan.structure"],
    },
    IcaPack {
        folder: "doc-coauthoring",
        name: "Doc co-authoring",
        icon: "ica",
        capabilities: &["doc.coauthor"],
    },
    IcaPack {
        folder: "frontend-design",
        name: "Frontend design",
        icon: "ica",
        capabilities: &["ui.design"],
    },
    IcaPack {
        folder: "frontend-design-carbon",
        name: "Frontend design Carbon",
        icon: "ica",
        capabilities: &["ui.carbon"],
    },
    IcaPack {
        folder: "internal-comms",
        name: "Internal comms",
        icon: "ica",
        capabilities: &["comms.write"],
    },
    IcaPack {
        folder: "data-app",
        name: "Data app",
        icon: "ica",
        capabilities: &["data.app"],
    },
    IcaPack {
        folder: "universal-file-extract",
        name: "Universal file extract",
        icon: "ica",
        capabilities: &["file.extract"],
    },
    IcaPack {
        folder: "pptx-ibm",
        name: "PowerPoint IBM",
        icon: "ica",
        capabilities: &["pptx.create", "pptx.edit"],
    },
    IcaPack {
        folder: "docx-ibm",
        name: "Word IBM",
        icon: "ica",
        capabilities: &["docx.create", "docx.edit"],
    },
    IcaPack {
        folder: "xlsx-ibm",
        name: "Excel IBM",
        icon: "ica",
        capabilities: &["xlsx.create", "xlsx.edit"],
    },
    IcaPack {
        folder: "html2pptx-create",
        name: "HTML to PowerPoint",
        icon: "ica",
        capabilities: &["pptx.from-html"],
    },
    IcaPack {
        folder: "architecture-diagrams",
        name: "Architecture diagrams",
        icon: "ica",
        capabilities: &["diagram.architecture", "diagram.sequence"],
    },
    IcaPack {
        folder: "ibm-consulting-deck",
        name: "IBM Consulting deck",
        icon: "ica",
        capabilities: &["pptx.ibm-consulting"],
    },
    IcaPack {
        folder: "ibm-consulting-slides-v2",
        name: "IBM Consulting slides",
        icon: "ica",
        capabilities: &["pptx.ibm-consulting"],
    },
    IcaPack {
        folder: "ibm-consulting-slides-templates",
        name: "IBM Consulting templates",
        icon: "ica",
        capabilities: &["pptx.template"],
    },
    IcaPack {
        folder: "canvas-design",
        name: "Canvas design",
        icon: "ica",
        capabilities: &["canvas.design"],
    },
    IcaPack {
        folder: "cloud-icons-skill",
        name: "Cloud icons",
        icon: "ica",
        capabilities: &["icon.cloud"],
    },
    IcaPack {
        folder: "mcp-builder",
        name: "MCP builder",
        icon: "ica",
        capabilities: &["mcp.create"],
    },
    IcaPack {
        folder: "web-artifacts-builder",
        name: "Web artifacts",
        icon: "ica",
        capabilities: &["web.artifact"],
    },
    IcaPack {
        folder: "webapp-testing",
        name: "Webapp testing",
        icon: "ica",
        capabilities: &["web.test"],
    },
    IcaPack {
        folder: "chrome-devtools",
        name: "Chrome DevTools",
        icon: "ica",
        capabilities: &["chrome.devtools"],
    },
];

#[allow(dead_code)]
pub fn plugin_id_for(folder: &str) -> String {
    format!("builtin-ica-{folder}")
}

pub fn pack_by_folder(folder: &str) -> Option<&'static IcaPack> {
    ICA_PACKS.iter().find(|pack| pack.folder == folder)
}

pub fn is_skipped(folder: &str) -> bool {
    SKIPPED.contains(&folder)
}

pub fn is_ica_plugin_id(id: &str) -> bool {
    id.starts_with("builtin-ica-")
}

pub fn is_ica_skill_slug(slug: &str) -> bool {
    pack_by_folder(slug).is_some()
}

pub fn is_ica_runtime_scope(scope: &str) -> bool {
    scope.eq_ignore_ascii_case(ICA_SCOPE)
}

pub fn source_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(value) = std::env::var("BOB_ICA_SKILLS_DIR") {
        let path = PathBuf::from(value.trim());
        if !value.trim().is_empty() {
            roots.push(path);
        }
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Documents/skills"));
        roots.push(home.join(".bob/ica/skills"));
    }
    if let Ok(manifest) = std::env::var("CARGO_MANIFEST_DIR") {
        roots.push(PathBuf::from(manifest).join("resources/skills/ica"));
    }
    roots
}

pub fn find_pack_dir(folder: &str) -> Option<PathBuf> {
    source_roots().into_iter().find_map(|root| {
        let dir = root.join(folder);
        dir.join("SKILL.md").is_file().then_some(dir)
    })
}

pub fn allowed_agent_roots() -> Vec<PathBuf> {
    let mut roots = source_roots();
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".bob/skills"));
    }
    roots.retain(|path| path.exists());
    roots
}

/// Parent directories that contain ICA SKILL.md packs.
pub fn skill_source_roots() -> Vec<PathBuf> {
    source_roots()
        .into_iter()
        .filter(|path| path.is_dir())
        .collect()
}

pub fn load_markdown(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("SKILL.md")).ok()
}

pub fn integration_skill_slug(id: &str) -> Option<&'static str> {
    match id.trim().to_ascii_lowercase().as_str() {
        "github" => Some("bob-work-github"),
        "slack" => Some("bob-work-slack"),
        "monday" => Some("bob-work-monday"),
        "outlook-mail" => Some("bob-work-outlook-mail"),
        "outlook-calendar" => Some("bob-work-outlook-calendar"),
        "teams" => Some("bob-work-teams"),
        "onedrive" => Some("bob-work-onedrive"),
        "onenote" => Some("bob-work-microsoft-onenote"),
        _ => None,
    }
}

fn is_skill_like_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.len() > 80 {
        return false;
    }
    if !slug
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '-')
    {
        return false;
    }
    slug.chars().any(|character| character.is_ascii_lowercase())
}

fn take_slug(rest: &str) -> String {
    rest.chars()
        .take_while(|character| character.is_ascii_alphanumeric() || *character == '-')
        .collect()
}

fn push_slug(seen: &mut HashSet<String>, out: &mut Vec<String>, slug: &str) {
    let slug = slug.trim().trim_start_matches('$');
    if !is_skill_like_slug(slug) {
        return;
    }
    let folder = slug
        .strip_prefix("builtin-ica-")
        .unwrap_or(slug)
        .to_string();
    if seen.insert(folder.clone()) {
        out.push(folder);
    }
}

/// Collect skill/plugin/integration slugs from a prompt, including Bob Shell
/// `$slug` mentions after `@skill:` / `@plugin:` translation.
pub fn collect_mentioned_slugs(prompt: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for marker in ["@skill:", "@plugin:"] {
        let mut rest = prompt;
        while let Some(index) = rest.find(marker) {
            rest = &rest[index + marker.len()..];
            push_slug(&mut seen, &mut out, &take_slug(rest));
        }
    }
    let mut rest = prompt;
    while let Some(index) = rest.find('@') {
        rest = &rest[index + 1..];
        if let Some(stripped) = rest.strip_prefix("integration:") {
            let id = take_slug(stripped);
            if let Some(slug) = integration_skill_slug(&id) {
                push_slug(&mut seen, &mut out, slug);
            }
            rest = stripped;
        }
    }
    let mut rest = prompt;
    while let Some(index) = rest.find('$') {
        rest = &rest[index + 1..];
        push_slug(&mut seen, &mut out, &take_slug(rest));
    }
    out
}

pub fn skill_search_roots(workspace: Option<&Path>, extra_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    roots.extend(extra_roots.iter().cloned());
    roots.extend(source_roots());
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".bob/skills"));
        roots.push(home.join(".agents/skills"));
        roots.push(home.join(".claude/skills"));
    }
    if let Some(workspace) = workspace {
        roots.push(workspace.join(".bob/skills"));
        roots.push(workspace.join(".agents/skills"));
        roots.push(workspace.join(".claude/skills"));
    }
    roots
}

fn folder_candidates(slug: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let push = |seen: &mut HashSet<String>, out: &mut Vec<String>, value: String| {
        if !value.is_empty() && seen.insert(value.clone()) {
            out.push(value);
        }
    };
    push(&mut seen, &mut out, slug.to_string());
    for key in catalog_slug_keys(slug) {
        push(&mut seen, &mut out, key);
    }
    if !slug.starts_with("bob-work-") && !slug.starts_with("builtin-") {
        push(&mut seen, &mut out, format!("bob-work-{slug}"));
    }
    out
}

pub fn resolve_skill_dir(slug: &str, extra_roots: &[PathBuf]) -> Option<PathBuf> {
    for folder in folder_candidates(slug) {
        if let Some(dir) = find_pack_dir(&folder) {
            return Some(dir);
        }
        for root in extra_roots {
            let nested = root.join(&folder);
            if nested.join("SKILL.md").is_file() {
                return Some(nested);
            }
            if root.file_name().and_then(|name| name.to_str()) == Some(folder.as_str())
                && root.join("SKILL.md").is_file()
            {
                return Some(root.clone());
            }
        }
    }
    None
}

pub fn load_guides_for_slugs(
    slugs: &[String],
    extra_roots: &[PathBuf],
) -> Vec<(String, PathBuf, String)> {
    let mut guides = Vec::new();
    let mut seen = HashSet::new();
    for slug in slugs {
        let Some(dir) = resolve_skill_dir(slug, extra_roots) else {
            continue;
        };
        let canonical = dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(slug)
            .to_string();
        if !seen.insert(dir.clone()) {
            continue;
        }
        let content = load_markdown(&dir).unwrap_or_default();
        if content.trim().is_empty() {
            continue;
        }
        guides.push((canonical, dir, content));
    }
    guides
}

#[cfg(test)]
pub fn load_mentioned_guides(prompt: &str) -> Vec<(String, PathBuf, String)> {
    load_guides_for_slugs(
        &collect_mentioned_slugs(prompt),
        &skill_search_roots(None, &[]),
    )
}

pub fn truncate_guide(content: &str) -> String {
    const MAX: usize = 8_000;
    if content.len() <= MAX {
        return content.to_string();
    }
    let mut end = MAX;
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n\n[skill truncated]", &content[..end])
}

pub fn retire_legacy_ica_plugins(db: &Database) -> AppResult<()> {
    let removed = {
        let conn = db.conn.lock().unwrap();
        conn.execute("DELETE FROM plugins WHERE id LIKE 'builtin-ica-%'", [])?
    };
    if removed > 0 {
        info!("Retired {removed} legacy ICA plugin row(s); packs now live in Skills → ICA");
    }
    if let Ok(skills_dir) = PluginDeployService::bob_skills_dir() {
        for pack in ICA_PACKS {
            let dest = skills_dir.join(pack.folder);
            let _ = std::fs::remove_file(dest.join(".bob-work-plugin.json"));
            let _ = std::fs::remove_file(dest.join(".bob-work-plugin-id"));
        }
    }
    Ok(())
}

pub fn mark_ica_skill(mut skill: Skill) -> Skill {
    skill.scope = ICA_SCOPE.into();
    skill.builtin = true;
    skill
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_source_packs_as_skills() {
        assert!(is_ica_skill_slug("planning"));
        assert!(is_ica_skill_slug("pptx-ibm"));
        assert!(is_ica_skill_slug("architecture-diagrams"));
        assert!(is_skipped("edge-help"));
        assert!(!is_ica_skill_slug("edge-help"));
        assert_eq!(plugin_id_for("docx-ibm"), "builtin-ica-docx-ibm");
    }

    #[test]
    fn extracts_skill_and_plugin_mentions() {
        let tmp = tempfile::tempdir().unwrap();
        let planning = tmp.path().join("planning");
        std::fs::create_dir_all(&planning).unwrap();
        std::fs::write(
            planning.join("SKILL.md"),
            "---\nname: planning\ndescription: Plan first.\n---\n# Plan\n",
        )
        .unwrap();
        std::env::set_var("BOB_ICA_SKILLS_DIR", tmp.path());
        let guides = load_mentioned_guides("Use @skill:planning then @plugin:builtin-ica-planning");
        std::env::remove_var("BOB_ICA_SKILLS_DIR");
        assert_eq!(guides.len(), 1);
        assert_eq!(guides[0].0, "planning");
    }

    #[test]
    fn dollar_and_integration_mentions_resolve_bob_skills() {
        let slugs = collect_mentioned_slugs(
            "Use $bob-work-github and @integration:slack then $HOME and $BOB_WORK_LATEX",
        );
        assert!(slugs.contains(&"bob-work-github".to_string()));
        assert!(slugs.contains(&"bob-work-slack".to_string()));
        assert!(!slugs
            .iter()
            .any(|slug| slug == "HOME" || slug == "BOB_WORK_LATEX"));

        let tmp = tempfile::tempdir().unwrap();
        let github = tmp.path().join("bob-work-github");
        std::fs::create_dir_all(&github).unwrap();
        std::fs::write(github.join("SKILL.md"), "# GitHub\nUse gh with GH_TOKEN.\n").unwrap();
        let guides =
            load_guides_for_slugs(&["bob-work-github".into()], &[tmp.path().to_path_buf()]);
        assert_eq!(guides.len(), 1);
        assert_eq!(guides[0].0, "bob-work-github");
        assert!(guides[0].2.contains("GH_TOKEN"));
    }
}
