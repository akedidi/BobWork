// ============================================================
// Native Bob slash-command catalog
// Parsed from the installed bob.js when possible; otherwise fallback.
// ============================================================

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BobSlashCommand {
    pub name: String,
    pub description: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alt_names: Vec<String>,
}

/// Built-ins shipped with Bob Shell 2.0 (`YEu` in bob.js). Used only when
/// the installed binary cannot be parsed.
pub fn fallback_slash_commands() -> Vec<BobSlashCommand> {
    [
        ("help", "Show available commands"),
        (
            "init",
            "Analyze codebase and create concise AGENTS.md files for AI assistants",
        ),
        ("clear", "Clear the screen and reset conversation history"),
        (
            "copy",
            "Copy an item from conversation history to the clipboard",
        ),
        ("condense", "Intelligently condense the context window"),
        ("exit", "Exit the CLI"),
        ("resume", "Browse and resume previous conversations"),
        ("team", "Select team"),
        ("manage-secrets", "Manage secrets for MCP configurations"),
        ("mcp", "Manage configured MCP servers"),
        ("mode", "Switch the active mode"),
        ("skills", "Insert a skill reference into the prompt"),
        (
            "status",
            "View Bob Shell task status, along with usage and version information",
        ),
        ("docs", "Open Bob Shell documentation in your browser"),
        ("logs", "Open the latest log file with system viewer"),
        ("bug", "Submit a bug report"),
        ("settings", "View and edit Bob Shell settings"),
        ("permissions", "View and change this folder's trust level"),
    ]
    .into_iter()
    .map(|(name, description)| BobSlashCommand {
        name: name.to_string(),
        description: description.to_string(),
        source: "fallback".into(),
        alt_names: Vec::new(),
    })
    .collect()
}

/// A versioned fallback avoids advertising new interactive commands on an old
/// or unidentified CLI. Source parsing is best effort, not a public Bob API.
pub fn fallback_slash_commands_for_version(version: Option<&str>) -> Vec<BobSlashCommand> {
    let mut commands = fallback_slash_commands();
    for command in &mut commands {
        command.alt_names = match command.name.as_str() {
            "condense" => vec!["compact".into()],
            "resume" => vec!["history".into()],
            "permissions" => vec!["trust".into()],
            "status" => vec!["info".into()],
            _ => Vec::new(),
        };
    }
    let Some(version) = version.and_then(|value| semver::Version::parse(value).ok()) else { return commands; };
    let additions = [
        ((2, 0, 2), "hooks", "Manage lifecycle hooks"),
        ((2, 0, 2), "editor", "Set external editor preference"),
        ((2, 0, 3), "processes", "Manage background processes"),
        ((2, 0, 6), "export", "Export the active task to JSON or Markdown"),
        ((2, 0, 6), "vim", "Toggle Vim input bindings"),
        ((2, 0, 6), "terminal-setup", "Configure multiline input in macOS Terminal"),
        ((2, 1, 0), "login", "Sign in through your browser or with an API key"),
        ((2, 1, 0), "logout", "Sign out of Bob Shell"),
        ((2, 2, 0), "review", "Review code changes against a base branch"),
        ((2, 2, 0), "undo", "Undo the last prompt and its file changes"),
        ((2, 2, 0), "rollback", "Roll back to an earlier prompt"),
        ((2, 2, 0), "sandbox", "Manage sandbox network settings"),
    ];
    for ((major, minor, patch), name, description) in additions {
        if version >= semver::Version::new(major, minor, patch) {
            commands.push(BobSlashCommand {
                name: name.into(), description: description.into(), source: "fallback-version".into(),
                alt_names: if name == "rollback" { vec!["rewind".into()] } else { vec![] },
            });
        }
    }
    commands
}

pub fn list_slash_commands(bob_path: Option<&str>, version: Option<&str>) -> Vec<BobSlashCommand> {
    let fallback = fallback_slash_commands_for_version(version);
    if let Some(path) = bob_path {
        if let Some(source) = read_bob_js(Path::new(path)) {
            let mut parsed = parse_builtin_slash_commands(&source);
            if !parsed.is_empty() {
                for command in fallback {
                    if !parsed.iter().any(|item| item.name == command.name) { parsed.push(command); }
                }
                return parsed;
            }
        }
    }
    fallback
}

fn read_bob_js(bob_path: &Path) -> Option<String> {
    let resolved = std::fs::canonicalize(bob_path).ok()?;
    let bytes = std::fs::read(&resolved).ok()?;
    if bytes.len() > 40_000_000 {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    if !text.contains("kind:\"built-in\"") {
        return None;
    }
    Some(text.into_owned())
}

pub fn parse_builtin_slash_commands(source: &str) -> Vec<BobSlashCommand> {
    let init_description = extract_quoted_assignment(source, "INIT_COMMAND_DESCRIPTION")
        .unwrap_or_else(|| "Initialize project context".into());
    let mut commands = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let needle = "name:\"";
    let mut from = 0;
    while let Some(rel) = source[from..].find(needle) {
        let name_start = from + rel + needle.len();
        let Some(name_end) = source[name_start..].find('"') else {
            break;
        };
        let name = &source[name_start..name_start + name_end];
        from = name_start + name_end + 1;
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            continue;
        }
        // Stop at this object's closing brace, not in the next command. New
        // releases use getters, so a fixed-size window can both miss metadata
        // and accidentally attach another command's kind/description.
        let mut depth = 1usize;
        let mut quote = None;
        let mut escaped = false;
        let mut window_end = (from + 4096).min(source.len());
        for (index, character) in source[from..].char_indices().take(4096) {
            if let Some(delimiter) = quote {
                if escaped { escaped = false; }
                else if character == '\\' { escaped = true; }
                else if character == delimiter { quote = None; }
            } else {
                match character {
                    '"' | '\'' | '`' => quote = Some(character),
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 { window_end = from + index; break; }
                    }
                    _ => {}
                }
            }
        }
        while !source.is_char_boundary(window_end) { window_end -= 1; }
        let window = &source[from..window_end];
        if !window.contains("kind:\"built-in\"") {
            continue;
        }
        if !seen.insert(name.to_string()) {
            continue;
        }
        let description = extract_description(window, name, &init_description);
        let alt_names = extract_alt_names(window);
        commands.push(BobSlashCommand {
            name: name.to_string(),
            description,
            source: "bob".into(),
            alt_names,
        });
    }
    commands
}

fn extract_description(window: &str, name: &str, init_description: &str) -> String {
    if name == "init" {
        return init_description.to_string();
    }
    // New releases localize descriptions through functions and getters.
    if let Ok(pattern) = regex::Regex::new(r#"(?:description:\s*|get description\(\)\s*\{\s*return\s+)(?:[\w$]+\()?"((?:\\.|[^"\\])*)""#) {
        if let Some(found) = pattern.captures(window).and_then(|capture| capture.get(1)) {
            if let Ok(text) = serde_json::from_str::<String>(&format!("\"{}\"", found.as_str())) { return text; }
        }
    }
    if let Some(start) = window.find("description:\"") {
        let rest = &window[start + "description:\"".len()..];
        if let Some(end) = rest.find('"') {
            return rest[..end].to_string();
        }
    }
    name.to_string()
}

fn extract_alt_names(window: &str) -> Vec<String> {
    let Some(start) = window.find("altNames:[") else {
        return Vec::new();
    };
    let rest = &window[start + "altNames:[".len()..];
    let Some(end) = rest.find(']') else {
        return Vec::new();
    };
    rest[..end]
        .split(',')
        .filter_map(|item| {
            let item = item.trim().trim_matches('"');
            (!item.is_empty()).then(|| item.to_string())
        })
        .collect()
}

fn extract_quoted_assignment(source: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let start = source.find(&needle)? + needle.len();
    let end = source[start..].find('"')?;
    Some(source[start..start + end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bob_shell_builtin_catalog() {
        let source = r#"
            B5e.INIT_COMMAND_DESCRIPTION="Analyze codebase and create concise AGENTS.md files for AI assistants";
            var oAo={name:"bug",kind:"built-in",description:"Submit a bug report",directInvocation:!0,content:""};
            var sAo={name:"clear",description:"Clear the screen and reset conversation history",directInvocation:!0,kind:"built-in",content:""};
            var lAo={name:"condense",description:"Intelligently condense the context window",directInvocation:!0,kind:"built-in",content:""};
            var dAo={name:"exit",altNames:["quit","close"],description:"Exit the CLI",directInvocation:!0,kind:"built-in",content:""};
            var hAo={name:"init",kind:"built-in",description:zGt.INIT_COMMAND_DESCRIPTION,directInvocation:!0,content:zGt.INIT_BASE_PROMPT};
            var YEu=[fAo,hAo,sAo,lAo,dAo,oAo];
        "#;
        let commands = parse_builtin_slash_commands(source);
        let names: Vec<_> = commands.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"condense"));
        assert!(names.contains(&"init"));
        assert!(names.contains(&"exit"));
        assert!(!names.contains(&"review"));
        let init = commands.iter().find(|c| c.name == "init").unwrap();
        assert!(init.description.contains("AGENTS.md"));
        let exit = commands.iter().find(|c| c.name == "exit").unwrap();
        assert_eq!(exit.alt_names, vec!["quit", "close"]);
    }

    #[test]
    fn fallback_includes_condense() {
        assert!(fallback_slash_commands()
            .iter()
            .any(|command| command.name == "condense"));
    }

    #[test]
    fn fallback_catalog_follows_the_installed_version() {
        let names = |version| fallback_slash_commands_for_version(version).into_iter().map(|command| command.name).collect::<Vec<_>>();
        assert!(!names(None).iter().any(|name| name == "review"));
        assert!(!names(Some("2.0.7")).iter().any(|name| name == "login"));
        assert!(names(Some("2.1.0")).iter().any(|name| name == "login"));
        assert!(!names(Some("2.1.0")).iter().any(|name| name == "review"));
        for name in ["review", "undo", "rollback", "sandbox", "login", "logout"] {
            assert!(names(Some("2.2.0")).iter().any(|item| item == name));
        }
    }

    #[test]
    fn parses_translated_descriptions_and_multibyte_source_boundaries() {
        let source = format!(r#"var x={{name:"undo",kind:"built-in",get description(){{return f("Undo the last prompt")}},content:""}};{}"#, "é".repeat(400));
        let commands = parse_builtin_slash_commands(&source);
        assert_eq!(commands[0].name, "undo");
        assert_eq!(commands[0].description, "Undo the last prompt");
    }

    #[test]
    fn unrelated_objects_do_not_inherit_the_next_commands_metadata() {
        let commands = parse_builtin_slash_commands(r#"var a={name:"unrelated",description:"Other object"};var b={name:"help",kind:"built-in",description:"Help"};"#);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].name, "help");
    }
}
