//! Deterministic completion contracts for agent generated local deliverables.
//!
//! A model saying "done" is lifecycle information, not evidence. This module
//! derives conservative requirements from explicit output wording and validates
//! files that were created or modified during the current run.

use crate::services::bob::{workspace_file_changes, WorkspaceSnapshot};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};

const KNOWN_FORMATS: &[&str] = &[
    "bib", "bob-map", "css", "csv", "d2", "db", "doc", "doctags", "docx", "dot", "epub", "gif",
    "htm", "html", "jpeg", "jpg", "js", "json", "key", "m4a", "md", "mmd", "mov", "mp3", "mp4",
    "numbers", "odt", "pages", "pdf", "png", "ppt", "pptx", "puml", "py", "rtf", "sh", "sketch",
    "sqlite", "svg", "tex", "ts", "txt", "vtt", "wav", "webm", "webp", "xls", "xlsx", "yaml",
    "yml", "zip",
];

#[derive(Debug, Default, PartialEq, Eq)]
struct DeliverableRequirements {
    formats: BTreeSet<String>,
    exact_names: BTreeMap<String, String>,
    alternatives: Vec<(String, Vec<String>)>,
    design_ir: bool,
    workspace_change: bool,
    allow_empty: bool,
}

#[cfg(test)]
pub(crate) fn requested_deliverable_issues(
    workspace: &Path,
    baseline: &WorkspaceSnapshot,
    objective: &str,
    plan_steps: &[String],
    capability_context: &str,
) -> Vec<String> {
    requested_deliverable_issues_with_plugins(
        workspace,
        baseline,
        objective,
        plan_steps,
        capability_context,
        &[],
    )
}

pub(crate) fn requested_deliverable_issues_with_plugins(
    workspace: &Path,
    baseline: &WorkspaceSnapshot,
    objective: &str,
    plan_steps: &[String],
    capability_context: &str,
    plugin_manifests: &[Value],
) -> Vec<String> {
    let requirements = derive_requirements_with_plugins(
        objective,
        plan_steps,
        capability_context,
        plugin_manifests,
    );
    if requirements == DeliverableRequirements::default() {
        return Vec::new();
    }

    let changes = workspace_file_changes(Some(workspace), baseline);
    let changed_files = changes
        .iter()
        .filter(|change| matches!(change.change_type.as_str(), "created" | "modified"))
        .map(|change| PathBuf::from(&change.path))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    let mut issues = Vec::new();

    if requirements.workspace_change && changes.is_empty() {
        issues.push("aucune modification du workspace n’a été constatée".into());
    }

    for (name, format) in &requirements.exact_names {
        let matching = changed_files.iter().find(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.eq_ignore_ascii_case(name))
        });
        match matching {
            Some(path) if validate_format(path, format, requirements.allow_empty).is_ok() => {}
            Some(path) => issues.push(format!(
                "le fichier demandé `{name}` existe mais il est invalide : {}",
                validate_format(path, format, requirements.allow_empty)
                    .err()
                    .unwrap_or_else(|| "format invalide".into())
            )),
            None => issues.push(format!(
                "le fichier demandé `{name}` n’a pas été créé ou modifié"
            )),
        }
    }

    for format in &requirements.formats {
        if requirements
            .exact_names
            .values()
            .any(|exact_format| exact_format == format)
        {
            continue;
        }
        let candidates = changed_files
            .iter()
            .filter(|path| path_matches_format(path, format))
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            issues.push(format!("aucun livrable .{format} n’a été créé ou modifié"));
        } else if !candidates
            .iter()
            .any(|path| validate_format(path, format, requirements.allow_empty).is_ok())
        {
            issues.push(format!(
                "le livrable .{format} créé est vide, corrompu ou invalide"
            ));
        }
    }

    for (label, alternatives) in &requirements.alternatives {
        let valid = changed_files.iter().any(|path| {
            alternatives.iter().any(|format| {
                path_matches_format(path, format)
                    && validate_format(path, format, requirements.allow_empty).is_ok()
            })
        });
        if !valid {
            issues.push(format!(
                "aucun {label} valide n’a été créé ou modifié (formats acceptés : {})",
                alternatives
                    .iter()
                    .map(|format| format!(".{format}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }

    if requirements.design_ir {
        let designs = changed_files
            .iter()
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.to_ascii_lowercase().ends_with(".design.json"))
            })
            .collect::<Vec<_>>();
        let mut reasons = Vec::new();
        let valid = designs.iter().any(|path| {
            let result = std::fs::read_to_string(path)
                .map_err(|error| error.to_string())
                .and_then(|raw| {
                    serde_json::from_str::<Value>(&raw).map_err(|error| error.to_string())
                })
                .and_then(|value| {
                    crate::services::designer::validate_design_ir(&value)
                        .map_err(|error| error.to_string())
                });
            if let Err(error) = result.as_ref() {
                reasons.push(error.clone());
            }
            result.is_ok()
        });
        if !valid {
            issues.push(if designs.is_empty() {
                "le fichier source .design.json canonique n’a pas été créé ou modifié".into()
            } else {
                format!(
                    "le fichier .design.json ne respecte pas le contrat Design IR (version 1.0 avec document.pages) : {}",
                    reasons.last().cloned().unwrap_or_else(|| "structure invalide".into())
                )
            });
        }
    }

    issues
}

/// Validate one roadmap step when the agent tries to close it. This keeps a
/// bad Design IR, preview, or export in the current step instead of discovering
/// it after the whole plan has finished and replaying the plan.
pub(crate) fn roadmap_step_issues(
    workspace: &Path,
    baseline: &WorkspaceSnapshot,
    step: &str,
) -> Vec<String> {
    let lower = step.to_lowercase();
    let mut requirements = derive_requirements(step, &[], "");
    if lower.contains("design ir") || lower.contains(".design.json") {
        requirements.design_ir = true;
        requirements.formats.remove("json");
    }
    validate_requirements(workspace, baseline, &requirements)
}

/// Validate files immediately after a write/edit/export tool returns. Only
/// structured user artifacts are checked here; source code may legitimately be
/// incomplete while an implementation step is still in progress.
pub(crate) fn changed_artifact_issues(paths: &[PathBuf]) -> Vec<String> {
    let mut issues = Vec::new();
    for path in paths.iter().filter(|path| path.is_file()) {
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.ends_with(".design.json") {
            let result = std::fs::read_to_string(path)
                .map_err(|error| error.to_string())
                .and_then(|raw| {
                    serde_json::from_str::<Value>(&raw).map_err(|error| error.to_string())
                })
                .and_then(|value| {
                    crate::services::designer::validate_design_ir(&value)
                        .map_err(|error| error.to_string())
                });
            if let Err(error) = result {
                issues.push(format!("{}: Design IR invalide : {error}", path.display()));
            }
            continue;
        }
        let Some(format) = artifact_format(path) else {
            continue;
        };
        if let Err(error) = validate_format(path, format, false) {
            issues.push(format!(
                "{}: livrable .{format} invalide : {error}",
                path.display()
            ));
        }
    }
    issues
}

fn artifact_format(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "html" | "htm" => Some("html"),
        "json" => Some("json"),
        "yaml" | "yml" => Some("yaml"),
        "pdf" => Some("pdf"),
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        "gif" => Some("gif"),
        "webp" => Some("webp"),
        "svg" => Some("svg"),
        "pptx" => Some("pptx"),
        "docx" => Some("docx"),
        "xlsx" => Some("xlsx"),
        "sketch" => Some("sketch"),
        "zip" => Some("zip"),
        "epub" => Some("epub"),
        "odt" => Some("odt"),
        "db" | "sqlite" => Some("sqlite"),
        "wav" => Some("wav"),
        "mp4" => Some("mp4"),
        "m4a" => Some("m4a"),
        "mov" => Some("mov"),
        _ => None,
    }
}

fn validate_requirements(
    workspace: &Path,
    baseline: &WorkspaceSnapshot,
    requirements: &DeliverableRequirements,
) -> Vec<String> {
    if requirements == &DeliverableRequirements::default() {
        return Vec::new();
    }
    let changes = workspace_file_changes(Some(workspace), baseline);
    let files = changes
        .iter()
        .filter(|change| matches!(change.change_type.as_str(), "created" | "modified"))
        .map(|change| PathBuf::from(&change.path))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    let mut issues = Vec::new();
    for (name, format) in &requirements.exact_names {
        let valid = files.iter().any(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.eq_ignore_ascii_case(name))
                && validate_format(path, format, requirements.allow_empty).is_ok()
        });
        if !valid {
            issues.push(format!("l’étape exige un fichier `{name}` valide"));
        }
    }
    for format in &requirements.formats {
        if requirements
            .exact_names
            .values()
            .any(|value| value == format)
        {
            continue;
        }
        if !files.iter().any(|path| {
            path_matches_format(path, format)
                && validate_format(path, format, requirements.allow_empty).is_ok()
        }) {
            issues.push(format!("l’étape exige un livrable .{format} valide"));
        }
    }
    if requirements.design_ir {
        let valid = files.iter().any(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|name| name.to_ascii_lowercase().ends_with(".design.json"))
                && std::fs::read_to_string(path)
                    .ok()
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                    .is_some_and(|value| {
                        crate::services::designer::validate_design_ir(&value).is_ok()
                    })
        });
        if !valid {
            issues.push("l’étape exige un .design.json conforme au contrat Design IR".into());
        }
    }
    issues
}

fn derive_requirements(
    objective: &str,
    plan_steps: &[String],
    capability_context: &str,
) -> DeliverableRequirements {
    derive_requirements_with_plugins(objective, plan_steps, capability_context, &[])
}

fn derive_requirements_with_plugins(
    objective: &str,
    plan_steps: &[String],
    capability_context: &str,
    plugin_manifests: &[Value],
) -> DeliverableRequirements {
    let objective_lower = objective.to_lowercase();
    let mut requirements = DeliverableRequirements::default();
    requirements.allow_empty = ["fichier vide", "empty file", "contenu vide"]
        .iter()
        .any(|needle| objective_lower.contains(needle));

    let mut statements = vec![objective.to_string()];
    statements.extend(plan_steps.iter().cloned());
    for statement in statements {
        for segment in output_segments(&statement) {
            collect_formats(&segment, &mut requirements);
            collect_exact_names(&segment, &mut requirements);
        }
    }

    let designer_selected = capability_context
        .to_lowercase()
        .contains("ibm-agentic-designer");
    let creates_design = [
        "maquette",
        "wireframe",
        "interface",
        "design",
        "mockup",
        "prototype",
    ]
    .iter()
    .any(|needle| objective_lower.contains(needle));
    if designer_selected && creates_design {
        requirements.design_ir = true;
        requirements.formats.insert("html".into());
        requirements.workspace_change = true;
    }

    let positive_objective = positive_output_clauses(&objective_lower).join(" ");
    let file_change_action = [
        "crée",
        "cree",
        "create",
        "écris",
        "ecris",
        "write",
        "génère",
        "genere",
        "générer",
        "generer",
        "generate",
        "génération",
        "generation",
        "création",
        "creation",
        "export",
        "produis",
        "produce",
        "construis",
        "build",
        "fais",
        "faire",
        "make",
        "prépare",
        "prepare",
        "implémente",
        "implemente",
        "implement",
        "modifie",
        "modify",
        "mets à jour",
        "update",
        "corrige",
        "fix",
        "refactor",
        "supprime",
        "delete",
    ]
    .iter()
    .any(|needle| contains_term(&positive_objective, needle));
    let workspace_object = [
        " fichier",
        " file",
        " dossier",
        " folder",
        " projet",
        " project",
        " code",
        " application",
        " app",
        " site",
        " plugin",
        " skill",
        " script",
        " maquette",
        " document",
        " rapport",
        " report",
        " présentation",
        " presentation",
        "tableur",
        "spreadsheet",
    ]
    .iter()
    .any(|needle| positive_objective.contains(needle));
    requirements.workspace_change |= file_change_action && workspace_object;

    for manifest in plugin_manifests {
        apply_plugin_contract(
            manifest,
            &objective_lower,
            file_change_action,
            &mut requirements,
        );
    }

    requirements
}

fn apply_plugin_contract(
    manifest: &Value,
    objective_lower: &str,
    file_change_action: bool,
    requirements: &mut DeliverableRequirements,
) {
    let capabilities = manifest
        .get("capabilities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|value| value.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let can_write_artifact = capabilities.iter().any(|capability| {
        capability == "artifact.create"
            || capability.ends_with(".create")
            || capability.ends_with(".edit")
            || capability.ends_with(".write")
            || capability.ends_with(".convert")
            || capability.ends_with(".export")
    });

    // Safe compatibility fallback for legacy manifests: a selected plugin that
    // advertises an effectful artifact capability must leave durable evidence.
    // A single output format is canonical; a list remains a menu, not a demand
    // to produce every advertised format.
    if file_change_action && can_write_artifact {
        requirements.workspace_change = true;
        let formats = manifest_formats(manifest);
        if formats.len() == 1 {
            requirements.formats.insert(formats[0].clone());
        }
    }

    let Some(contract) = manifest
        .get("deliveryContract")
        .or_else(|| manifest.get("deliverableContract"))
        .and_then(Value::as_object)
    else {
        return;
    };

    apply_contract_clause(contract, objective_lower, file_change_action, requirements);
    if let Some(rules) = contract.get("rules").and_then(Value::as_array) {
        for rule in rules.iter().filter_map(Value::as_object) {
            apply_contract_clause(rule, objective_lower, file_change_action, requirements);
        }
    }
}

fn apply_contract_clause(
    clause: &serde_json::Map<String, Value>,
    objective_lower: &str,
    file_change_action: bool,
    requirements: &mut DeliverableRequirements,
) {
    let when_any = string_list(clause.get("whenAny"));
    let when_all = string_list(clause.get("whenAll"));
    let applies = (when_any.is_empty()
        || when_any
            .iter()
            .any(|term| objective_lower.contains(&term.to_lowercase())))
        && (when_all.is_empty()
            || when_all
                .iter()
                .all(|term| objective_lower.contains(&term.to_lowercase())));
    if !applies {
        return;
    }
    let require_action = clause
        .get("requireAction")
        .and_then(Value::as_bool)
        .unwrap_or(when_any.is_empty() && when_all.is_empty());
    if require_action && !file_change_action {
        return;
    }

    requirements.workspace_change |= clause
        .get("requiresWorkspaceChange")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    requirements.design_ir |= clause
        .get("requireDesignIr")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    for format in string_list(clause.get("requiredFormats")) {
        if let Some(format) = normalize_declared_format(&format) {
            requirements.formats.insert(format);
        }
    }
    if let Some(groups) = clause.get("requiredAnyOf").and_then(Value::as_array) {
        for group in groups {
            let (label, values) = if let Some(object) = group.as_object() {
                (
                    object
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or("livrable alternatif")
                        .to_string(),
                    string_list(object.get("formats")),
                )
            } else {
                ("livrable alternatif".into(), string_list(Some(group)))
            };
            let formats = values
                .iter()
                .filter_map(|value| normalize_declared_format(value))
                .collect::<Vec<_>>();
            if !formats.is_empty() {
                requirements.alternatives.push((label, formats));
            }
        }
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(value)) => vec![value.clone()],
        Some(Value::Array(values)) => values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn manifest_formats(manifest: &Value) -> Vec<String> {
    let values = manifest
        .get("outputFormats")
        .or_else(|| manifest.pointer("/specializedMode/outputFormats"));
    let mut formats = string_list(values)
        .iter()
        .filter_map(|value| normalize_declared_format(value))
        .collect::<Vec<_>>();
    formats.sort();
    formats.dedup();
    formats
}

fn normalize_declared_format(value: &str) -> Option<String> {
    let format = value.trim().trim_start_matches('.').to_ascii_lowercase();
    let format = match format.as_str() {
        "text" => "txt".to_string(),
        "markdown" => "md".to_string(),
        _ => format,
    };
    KNOWN_FORMATS.contains(&format.as_str()).then_some(format)
}

fn positive_output_clauses(statement: &str) -> Vec<String> {
    let clause_pattern = regex::Regex::new(r"(?i)[!?;\n]+|\.\s+|\.$|\s+(?:mais|but)\s+").ok();
    clause_pattern
        .as_ref()
        .map(|pattern| pattern.split(statement).collect::<Vec<_>>())
        .unwrap_or_else(|| vec![statement])
        .into_iter()
        .map(str::trim)
        .filter(|clause| !clause.is_empty() && !is_negated_output_clause(clause))
        .map(str::to_string)
        .collect()
}

fn contains_term(text: &str, term: &str) -> bool {
    let pattern = format!(
        r"(?iu)(?:^|[^\p{{L}}\p{{N}}_]){}(?:$|[^\p{{L}}\p{{N}}_])",
        regex::escape(term)
    );
    regex::Regex::new(&pattern)
        .ok()
        .is_some_and(|pattern| pattern.is_match(text))
}

fn is_negated_output_clause(clause: &str) -> bool {
    let lower = clause.to_lowercase();
    let has_output_action = [
        "crée",
        "cree",
        "create",
        "génère",
        "genere",
        "generate",
        "écris",
        "ecris",
        "write",
        "export",
        "produis",
        "produce",
        "fournis",
        "provide",
        "livre",
        "deliver",
        "sauvegarde",
        "save",
    ]
    .iter()
    .any(|needle| contains_term(&lower, needle));
    if !has_output_action {
        return false;
    }
    [
        "ne crée",
        "ne cree",
        "ne génère",
        "ne genere",
        "ne produis",
        "ne fournis",
        "ne livre",
        "n’écris",
        "n'ecris",
        "aucun",
        "aucune",
        "jamais",
        "sans créer",
        "sans creer",
        "sans générer",
        "sans generer",
        "do not ",
        "don't ",
        "dont ",
        "never ",
        "without creating",
        "without generating",
        "without writing",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn output_segments(statement: &str) -> Vec<String> {
    positive_output_clauses(statement)
        .into_iter()
        .flat_map(|clause| output_segments_for_clause(&clause))
        .collect()
}

fn output_segments_for_clause(statement: &str) -> Vec<String> {
    let lower = statement.to_lowercase();
    let actions = [
        "crée",
        "cree",
        "create",
        "génère",
        "genere",
        "générer",
        "generer",
        "generate",
        "génération",
        "generation",
        "création",
        "creation",
        "export",
        "produis",
        "produce",
        "fournis",
        "provide",
        "livre",
        "deliver",
        "construis",
        "build",
        "écris",
        "ecris",
        "write",
        "sauvegarde",
        "save",
    ];
    let has_action = actions.iter().any(|needle| contains_term(&lower, needle));
    let has_target_marker = [" au format ", " format ", " vers ", " to ", " as ", " en "]
        .iter()
        .any(|needle| lower.contains(needle));
    if !has_action && !has_target_marker {
        return Vec::new();
    }

    let mut candidate = lower.as_str();
    if let Some(index) = [
        " à partir de ",
        " a partir de ",
        " basé sur ",
        " base sur ",
        " depuis ",
        " based on ",
        " from ",
        " using ",
    ]
    .iter()
    .filter_map(|needle| lower.find(needle))
    .min()
    {
        candidate = &candidate[..index];
    }
    if let Some((index, marker)) = [" au format ", " vers ", " to ", " as ", " en "]
        .iter()
        .filter_map(|needle| lower.rfind(needle).map(|index| (index, *needle)))
        .max_by_key(|(index, _)| *index)
    {
        let tail = &lower[index + marker.len()..];
        let conversion = [
            "convert",
            "convertis",
            "conversion",
            "transform",
            "transforme",
            "export",
        ]
        .iter()
        .any(|needle| lower.contains(needle));
        let explicit_target_marker = marker != " en ";
        if looks_like_format_target(tail) && (conversion || explicit_target_marker || !has_action) {
            return vec![tail.to_string()];
        }
    }
    vec![candidate.to_string()]
}

fn looks_like_format_target(text: &str) -> bool {
    let aliases = [
        "html",
        "preview",
        "prévisual",
        "previsual",
        "aperçu",
        "apercu",
        "sketch",
        "powerpoint",
        "pptx",
        "word",
        "docx",
        "excel",
        "xlsx",
        "pdf",
        "csv",
        "json",
        "markdown",
        "yaml",
        "svg",
        "png",
        "jpeg",
        "jpg",
        "zip",
        "d2",
        "graphviz",
        "mermaid",
        "plantuml",
        "mp3",
        "wav",
        "m4a",
        "mp4",
        "webm",
    ];
    aliases.iter().any(|needle| text.contains(needle))
        || KNOWN_FORMATS
            .iter()
            .any(|format| text.contains(&format!(".{format}")))
}

fn collect_formats(segment: &str, requirements: &mut DeliverableRequirements) {
    let aliases: &[(&str, &[&str])] = &[
        (
            "html",
            &[
                ".html",
                " html",
                "preview",
                "prévisual",
                "previsual",
                "aperçu",
                "apercu",
                "site web",
                "dashboard",
                "tableau de bord",
            ],
        ),
        ("sketch", &[".sketch", " sketch"]),
        (
            "pptx",
            &[
                ".pptx",
                "powerpoint",
                "présentation",
                "presentation",
                "diaporama",
                "deck",
                "slides",
            ],
        ),
        ("docx", &[".docx", " word"]),
        ("xlsx", &[".xlsx", " excel", "tableur", "spreadsheet"]),
        ("pdf", &[".pdf", " pdf"]),
        ("csv", &[".csv", " csv"]),
        ("json", &[".json", " json"]),
        ("md", &[".md", " markdown"]),
        ("yaml", &[".yaml", ".yml", " yaml"]),
        ("svg", &[".svg", " svg"]),
        ("png", &[".png", " png"]),
        ("jpg", &[".jpg", ".jpeg", " jpeg", " jpg"]),
        ("zip", &[".zip", " archive zip"]),
        ("d2", &[".d2", " d2"]),
        ("dot", &[".dot", " graphviz"]),
        ("mmd", &[".mmd", " mermaid"]),
        ("puml", &[".puml", " plantuml"]),
        ("bob-map", &[".bob-map", " bob-map"]),
        ("doctags", &[".doctags", " doctags"]),
        ("txt", &[".txt", "fichier texte", "text file"]),
        ("mp3", &[".mp3", " mp3"]),
        ("wav", &[".wav", " wav"]),
        ("m4a", &[".m4a", " m4a"]),
        ("mp4", &[".mp4", " mp4"]),
        ("mov", &[".mov", " quicktime"]),
        ("webm", &[".webm", " webm"]),
    ];
    for (format, words) in aliases {
        if words.iter().any(|needle| segment.contains(needle)) {
            requirements.formats.insert((*format).into());
        }
    }

    if [
        " image",
        "visuel",
        "visual",
        "screenshot",
        "capture d’écran",
        "capture d'ecran",
    ]
    .iter()
    .any(|needle| contains_term(segment, needle.trim()))
        && !["png", "jpg", "jpeg", "gif", "webp", "svg"]
            .iter()
            .any(|format| requirements.formats.contains(*format))
    {
        requirements.alternatives.push((
            "fichier image".into(),
            ["png", "jpg", "jpeg", "gif", "webp", "svg"]
                .into_iter()
                .map(str::to_string)
                .collect(),
        ));
    }
    if [" audio", "enregistrement audio", "sound file"]
        .iter()
        .any(|needle| segment.contains(needle))
    {
        requirements.alternatives.push((
            "fichier audio".into(),
            ["mp3", "wav", "m4a"]
                .into_iter()
                .map(str::to_string)
                .collect(),
        ));
    }
    if [" vidéo", " video"]
        .iter()
        .any(|needle| segment.contains(needle))
    {
        requirements.alternatives.push((
            "fichier vidéo".into(),
            ["mp4", "mov", "webm"]
                .into_iter()
                .map(str::to_string)
                .collect(),
        ));
    }
}

fn collect_exact_names(segment: &str, requirements: &mut DeliverableRequirements) {
    let Ok(pattern) =
        regex::Regex::new(r#"(?i)(?:^|[\s'"`(])([A-Za-z0-9][A-Za-z0-9_.-]*\.([A-Za-z0-9-]+))\b"#)
    else {
        return;
    };
    for capture in pattern.captures_iter(segment) {
        let Some(name_match) = capture.get(1) else {
            continue;
        };
        let name = name_match.as_str().to_string();
        let prefix = segment[..name_match.start()].to_lowercase();
        let explicit_context = prefix.trim().is_empty() || prefix
            .chars()
            .last()
            .is_some_and(|value| matches!(value, '`' | '\'' | '"'))
            || [
                "fichier",
                "file",
                "livrable",
                "deliverable",
                "chemin",
                "path",
                "crée",
                "cree",
                "create",
                "génère",
                "genere",
                "generate",
                "écris",
                "ecris",
                "write",
                "export",
            ]
            .iter()
            .any(|marker| contains_term(&prefix, marker));
        if !explicit_context {
            continue;
        }
        let lower_name = name.to_ascii_lowercase();
        if [
            "node.js",
            "react.js",
            "vue.js",
            "next.js",
            "nuxt.js",
            "express.js",
        ]
        .contains(&lower_name.as_str())
            && !["fichier", "file", "chemin", "path"]
                .iter()
                .any(|marker| prefix.contains(marker))
        {
            continue;
        }
        let Some(format) = capture
            .get(2)
            .map(|value| value.as_str().to_ascii_lowercase())
        else {
            continue;
        };
        if KNOWN_FORMATS.contains(&format.as_str()) {
            requirements.exact_names.insert(name, format);
        }
    }
}

fn path_matches_format(path: &Path, format: &str) -> bool {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if format == "json" && name.ends_with(".design.json") {
        return true;
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match format {
        "html" => matches!(extension.as_str(), "html" | "htm"),
        "jpg" | "jpeg" => matches!(extension.as_str(), "jpg" | "jpeg"),
        "yaml" | "yml" => matches!(extension.as_str(), "yaml" | "yml"),
        "pptx" => matches!(extension.as_str(), "pptx" | "ppt"),
        "docx" => matches!(extension.as_str(), "docx" | "doc"),
        "xlsx" => matches!(extension.as_str(), "xlsx" | "xls"),
        other => extension == other,
    }
}

fn validate_format(path: &Path, format: &str, allow_empty: bool) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    if bytes.is_empty() && !allow_empty {
        return Err("fichier vide".into());
    }
    match format {
        "html" => {
            if !crate::services::bob::is_nontrivial_html_deliverable(path) {
                return Err("HTML vide ou trivial".into());
            }
            let lower = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
            if !lower.contains("<html") || !lower.contains("<body") {
                return Err("document HTML incomplet".into());
            }
        }
        "json" => {
            serde_json::from_slice::<Value>(&bytes).map_err(|error| error.to_string())?;
        }
        "yaml" | "yml" => {
            serde_yaml::from_slice::<serde_yaml::Value>(&bytes)
                .map_err(|error| error.to_string())?;
        }
        "pdf" if !bytes.starts_with(b"%PDF-") => return Err("signature PDF absente".into()),
        "png" if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
            return Err("signature PNG absente".into())
        }
        "jpg" | "jpeg" if !bytes.starts_with(&[0xff, 0xd8, 0xff]) => {
            return Err("signature JPEG absente".into())
        }
        "gif" if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) => {
            return Err("signature GIF absente".into())
        }
        "webp" if !(bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")) => {
            return Err("signature WebP absente".into())
        }
        "svg" => {
            let lower = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
            if !lower.contains("<svg") {
                return Err("racine SVG absente".into());
            }
        }
        "pptx" if path.extension().and_then(|value| value.to_str()) == Some("pptx") => {
            validate_zip_entries(path, &["[Content_Types].xml", "ppt/presentation.xml"])?;
        }
        "docx" if path.extension().and_then(|value| value.to_str()) == Some("docx") => {
            validate_zip_entries(path, &["[Content_Types].xml", "word/document.xml"])?;
        }
        "xlsx" if path.extension().and_then(|value| value.to_str()) == Some("xlsx") => {
            validate_zip_entries(path, &["[Content_Types].xml", "xl/workbook.xml"])?;
        }
        "sketch" => validate_sketch(path)?,
        "zip" => validate_zip_entries(path, &[])?,
        "epub" => validate_zip_entries(path, &["mimetype", "META-INF/container.xml"])?,
        "odt" => validate_zip_entries(path, &["mimetype", "content.xml"])?,
        "db" | "sqlite" if !bytes.starts_with(b"SQLite format 3\0") => {
            return Err("signature SQLite absente".into())
        }
        "wav" if !(bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE")) => {
            return Err("signature WAV absente".into())
        }
        "mp4" | "m4a" | "mov" if bytes.get(4..8) != Some(b"ftyp") => {
            return Err("conteneur média invalide".into())
        }
        format if is_text_format(format) => {
            std::str::from_utf8(&bytes).map_err(|_| "texte UTF-8 invalide".to_string())?;
        }
        _ => {}
    }
    Ok(())
}

fn is_text_format(format: &str) -> bool {
    matches!(
        format,
        "bib"
            | "bob-map"
            | "css"
            | "csv"
            | "d2"
            | "doctags"
            | "dot"
            | "js"
            | "md"
            | "mmd"
            | "puml"
            | "py"
            | "rtf"
            | "sh"
            | "tex"
            | "ts"
            | "txt"
            | "vtt"
    )
}

fn validate_zip_entries(path: &Path, required: &[&str]) -> Result<(), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
    if archive.is_empty() {
        return Err("archive ZIP vide".into());
    }
    for entry in required {
        archive
            .by_name(entry)
            .map_err(|_| format!("entrée ZIP `{entry}` absente"))?;
    }
    Ok(())
}

fn validate_sketch(path: &Path) -> Result<(), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
    archive
        .by_name("document.json")
        .map_err(|_| "document.json absent du package Sketch".to_string())?;
    archive
        .by_name("meta.json")
        .map_err(|_| "meta.json absent du package Sketch".to_string())?;
    if !archive
        .file_names()
        .any(|name| name.starts_with("pages/") && name.ends_with(".json"))
    {
        return Err("aucune page JSON dans le package Sketch".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn empty_baseline() -> WorkspaceSnapshot {
        WorkspaceSnapshot::new()
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn derives_all_explicit_manifest_formats_and_multiple_outputs() {
        let requirements = derive_requirements(
            "Génère report.md, data.json, table.csv, brief.docx, deck.pptx, model.xlsx, export.pdf, diagram.svg, image.png, graph.d2, graph.dot, graph.mmd, graph.puml, map.bob-map, tags.doctags, preview.html et app.sketch",
            &[],
            "",
        );
        for format in [
            "md", "json", "csv", "docx", "pptx", "xlsx", "pdf", "svg", "png", "d2", "dot", "mmd",
            "puml", "bob-map", "doctags", "html", "sketch",
        ] {
            assert!(requirements.formats.contains(format), "missing {format}");
        }
        assert_eq!(requirements.exact_names.len(), 17);
    }

    #[test]
    fn conversion_requires_only_the_target_format() {
        let requirements = derive_requirements("Convertis source.pdf en rapport.docx", &[], "");
        assert!(requirements.formats.contains("docx"));
        assert!(!requirements.formats.contains("pdf"));
        assert!(requirements.exact_names.contains_key("rapport.docx"));
        assert!(!requirements.exact_names.contains_key("source.pdf"));
    }

    #[test]
    fn source_files_are_not_mistaken_for_outputs() {
        let requirements = derive_requirements("Génère rapport.pdf basé sur donnees.csv", &[], "");
        assert!(requirements.exact_names.contains_key("rapport.pdf"));
        assert!(!requirements.exact_names.contains_key("donnees.csv"));
        assert!(!requirements.formats.contains("csv"));
    }

    #[test]
    fn generation_noun_and_language_modifier_keep_requested_outputs() {
        let requirements = derive_requirements(
            "Crée une présentation en français avec génération de la preview et du .sketch",
            &[],
            "",
        );
        assert!(requirements.formats.contains("pptx"));
        assert!(requirements.formats.contains("html"));
        assert!(requirements.formats.contains("sketch"));
    }

    #[test]
    fn analysis_and_external_actions_do_not_invent_file_requirements() {
        assert_eq!(
            derive_requirements("Analyse le PDF joint", &[], ""),
            DeliverableRequirements::default()
        );
        assert_eq!(
            derive_requirements("Envoie le résumé dans Slack", &[], ""),
            DeliverableRequirements::default()
        );
        assert_eq!(
            derive_requirements(
                "@agent:ecc/architect @agent:ecc/code-reviewer Teste une équipe Agno et donne un verdict PASS ou FAIL.",
                &[],
                ""
            ),
            DeliverableRequirements::default()
        );
    }

    #[test]
    fn plugin_mentions_and_no_file_request_do_not_invent_visual_artifacts() {
        let objective = "Retest plugins mono-agent : avec @plugin:builtin-data-analytics et @plugin:builtin-visualize, calcule le total de Janvier 100, Février 120 et Mars 80, puis décris en une seule ligne la barre la plus haute. Sans fichier et sans sous-agent.";
        let plan: Vec<String> = vec![
            "Calculer et vérifier le total des valeurs mensuelles".into(),
            "Identifier la barre maximale et formuler la réponse en une seule ligne".into(),
        ];
        assert_eq!(
            derive_requirements(objective, &plan, ""),
            DeliverableRequirements::default()
        );
        let visualize = serde_json::json!({
            "capabilities": ["artifact.create", "visualization.render"],
            "deliveryContract": {
                "rules": [{
                    "requireAction": true,
                    "requiredFormats": ["html"],
                    "requiresWorkspaceChange": true,
                    "whenAny": ["visualisation", "visualization", "graphique", "chart", "dashboard", "3d"]
                }]
            }
        });
        assert_eq!(
            derive_requirements_with_plugins(objective, &plan, "", &[visualize]),
            DeliverableRequirements::default()
        );
    }

    #[test]
    fn negative_file_instruction_does_not_create_a_deliverable_requirement() {
        let requirements = derive_requirements(
            "Utilise le plugin de carte puis résume brièvement. Ne génère aucun fichier HTML : je veux tester la carte structurée dans la conversation.",
            &[],
            "",
        );
        assert_eq!(requirements, DeliverableRequirements::default());
    }

    #[test]
    fn mixed_positive_and_negative_file_instructions_keep_only_the_requested_output() {
        let requirements = derive_requirements(
            "Génère rapport.md, mais ne crée jamais de fichier HTML.",
            &[],
            "",
        );
        assert!(requirements.workspace_change);
        assert!(requirements.formats.contains("md"));
        assert!(!requirements.formats.contains("html"));
    }

    #[test]
    fn technology_names_and_result_envelope_are_not_invented_deliverables() {
        let requirements = derive_requirements(
            "Conçois une API Node.js avec Express. Crée le livrable final `ecc_delivery_test.md` et un fichier auxiliaire `ecc_helper.py`. Termine par une enveloppe JSON contenant deliverables.",
            &["Conception de l'architecture Node.js/PostgreSQL et création des fichiers `ecc_delivery_test.md` et `ecc_helper.py`.".into()],
            "",
        );
        assert!(requirements
            .exact_names
            .contains_key("ecc_delivery_test.md"));
        assert!(requirements.exact_names.contains_key("ecc_helper.py"));
        assert!(!requirements.exact_names.contains_key("node.js"));
        assert!(!requirements.formats.contains("json"));
    }

    #[test]
    fn unchanged_preexisting_file_does_not_satisfy_current_run() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("report.pdf"), b"%PDF-old").unwrap();
        let baseline = crate::services::bob::snapshot_workspace(Some(dir.path()));
        let issues =
            requested_deliverable_issues(dir.path(), &baseline, "Génère report.pdf", &[], "");
        assert!(issues.iter().any(|issue| issue.contains("report.pdf")));
    }

    #[test]
    fn validates_nested_html_json_pdf_and_office_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let baseline = empty_baseline();
        let nested = dir.path().join("outputs");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(
            nested.join("preview.html"),
            "<!doctype html><html><head><title>Preview</title></head><body><main>Preview content with enough meaningful text to render correctly.</main></body></html>",
        )
        .unwrap();
        std::fs::write(nested.join("data.json"), br#"{"ok":true}"#).unwrap();
        std::fs::write(nested.join("report.pdf"), b"%PDF-1.7\ncontent").unwrap();
        write_zip(
            &nested.join("brief.docx"),
            &[("[Content_Types].xml", b"x"), ("word/document.xml", b"x")],
        );
        write_zip(
            &nested.join("deck.pptx"),
            &[
                ("[Content_Types].xml", b"x"),
                ("ppt/presentation.xml", b"x"),
            ],
        );
        write_zip(
            &nested.join("table.xlsx"),
            &[("[Content_Types].xml", b"x"), ("xl/workbook.xml", b"x")],
        );
        let issues = requested_deliverable_issues(
            dir.path(),
            &baseline,
            "Génère preview.html, data.json, report.pdf, brief.docx, deck.pptx et table.xlsx",
            &[],
            "",
        );
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn designer_contract_rejects_json_only_and_accepts_complete_delivery() {
        let dir = tempfile::tempdir().unwrap();
        let baseline = empty_baseline();
        std::fs::write(
            dir.path().join("jo-app.design.json"),
            r#"{"version":"1.0","id":"root","children":[]}"#,
        )
        .unwrap();
        let prompt = "Crée une maquette avec preview et .sketch";
        let context = "## Bob Work plugin `ibm-agentic-designer`";
        let issues = requested_deliverable_issues(dir.path(), &baseline, prompt, &[], context);
        assert!(issues.iter().any(|issue| issue.contains("document.pages")));
        assert!(issues.iter().any(|issue| issue.contains(".html")));
        assert!(issues.iter().any(|issue| issue.contains(".sketch")));

        let design = serde_json::json!({
            "version": "1.0",
            "document": {"name": "JO", "pages": [{"id": "home", "type": "Page"}]},
            "tokens": {}, "components": {}, "assets": {}, "metadata": {"title": "JO"}
        });
        std::fs::write(
            dir.path().join("jo-app.design.json"),
            serde_json::to_vec(&design).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("jo-app.html"),
            crate::services::designer::render_html(&design).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("jo-app.sketch"),
            crate::services::designer::render_sketch(&design).unwrap(),
        )
        .unwrap();
        let issues = requested_deliverable_issues(dir.path(), &baseline, prompt, &[], context);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn invalid_design_ir_is_rejected_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jo.design.json");
        std::fs::write(&path, r#"{"version":"1.0","document":{"pages":[{"id":"home","type":"FRAME"}]},"tokens":{},"components":{},"assets":{}}"#).unwrap();
        let issues = changed_artifact_issues(&[path]);
        assert!(issues
            .iter()
            .any(|issue| issue.contains("Design IR invalide")));
        assert!(issues
            .iter()
            .any(|issue| issue.contains("Unsupported design node type")));
    }

    #[test]
    fn roadmap_step_closes_only_after_its_artifact_is_valid() {
        let dir = tempfile::tempdir().unwrap();
        let baseline = empty_baseline();
        let missing = roadmap_step_issues(dir.path(), &baseline, "Générer la preview HTML");
        assert!(missing.iter().any(|issue| issue.contains(".html")));

        std::fs::write(
            dir.path().join("preview.html"),
            "<!doctype html><html><body><main>Prévisualisation complète de la maquette mobile olympique.</main></body></html>",
        )
        .unwrap();
        assert!(roadmap_step_issues(dir.path(), &baseline, "Générer la preview HTML").is_empty());
    }

    #[test]
    fn selected_single_format_plugin_requires_its_canonical_artifact() {
        let manifest = serde_json::json!({
            "capabilities": ["pptx.create", "pptx.edit"],
            "outputFormats": ["pptx"]
        });
        let requirements = derive_requirements_with_plugins(
            "Crée une présentation commerciale",
            &[],
            "",
            &[manifest],
        );
        assert!(requirements.workspace_change);
        assert!(requirements.formats.contains("pptx"));
    }

    #[test]
    fn legacy_multi_format_catalog_is_not_treated_as_all_required() {
        let manifest = serde_json::json!({
            "capabilities": ["artifact.create"],
            "outputFormats": ["md", "pdf", "docx"]
        });
        let requirements = derive_requirements_with_plugins(
            "Génère le rapport de conformité",
            &[],
            "",
            &[manifest],
        );
        assert!(requirements.workspace_change);
        assert!(requirements.formats.is_empty());
    }

    #[test]
    fn manifest_contract_rules_apply_only_to_matching_requests() {
        let manifest = serde_json::json!({
            "capabilities": ["artifact.create"],
            "deliveryContract": {
                "rules": [{
                    "whenAny": ["architecture"],
                    "requiredFormats": ["svg", "png"],
                    "requiredAnyOf": [{
                        "label": "source éditable",
                        "formats": ["d2", "mmd", "puml"]
                    }]
                }]
            }
        });
        let matching = derive_requirements_with_plugins(
            "Crée une architecture cloud",
            &[],
            "",
            std::slice::from_ref(&manifest),
        );
        assert!(matching.formats.contains("svg"));
        assert!(matching.formats.contains("png"));
        assert_eq!(matching.alternatives.len(), 1);

        let unrelated =
            derive_requirements_with_plugins("Crée un compte rendu", &[], "", &[manifest]);
        assert!(unrelated.formats.is_empty());
        assert!(unrelated.alternatives.is_empty());
    }
}
