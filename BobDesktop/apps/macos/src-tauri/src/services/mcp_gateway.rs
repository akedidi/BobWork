use crate::error::{AppError, AppResult};
use crate::services::workspace::WorkspaceService;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub struct McpGatewayService;
mod stdio;

#[derive(Debug, Clone)]
pub struct DiscoveredMcpTool {
    pub server: String,
    pub tool: String,
    pub description: String,
    pub native_name: String,
    pub effect: McpToolEffect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpToolEffect {
    Read,
    Write,
    Destructive,
}

impl McpToolEffect {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "external_write",
            Self::Destructive => "destructive",
        }
    }
}

pub(crate) fn tool_effect(tool: &Value, name: &str) -> McpToolEffect {
    let annotations = tool.get("annotations");
    if annotations
        .and_then(|value| value.get("destructiveHint"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return McpToolEffect::Destructive;
    }
    if annotations
        .and_then(|value| value.get("readOnlyHint"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return McpToolEffect::Read;
    }
    let lower = name.to_ascii_lowercase();
    if [
        "delete", "remove", "drop", "destroy", "merge", "purge", "revoke",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        McpToolEffect::Destructive
    } else if [
        "get", "list", "read", "search", "find", "fetch", "query", "select", "status", "diff",
        "inspect", "describe",
    ]
    .iter()
    .any(|marker| lower.starts_with(marker) || lower.contains(&format!("_{marker}")))
    {
        McpToolEffect::Read
    } else {
        // Missing MCP annotations are treated conservatively. Ask may only
        // call tools positively identified as read-only.
        McpToolEffect::Write
    }
}

/// OpenAI-compatible function name mirroring Bob Shell `mcp__server__tool`.
pub fn native_mcp_tool_name(server: &str, tool: &str) -> String {
    format!("mcp__{}__{}", safe_name(server), safe_name(tool))
}

impl McpGatewayService {
    pub fn shutdown() {
        stdio::shutdown();
    }
    pub(crate) fn list_local_resources(
        server: &str,
        extra_env: &HashMap<String, String>,
    ) -> AppResult<Value> {
        let mut config = local_config(server)?;
        merge_extra_env(&mut config, extra_env);
        exchange(&config, "resources/list", json!({}))
    }

    /// UI resource reads use the same configured process and credential handling
    /// as ordinary tools. Only the MCP Apps service may authorize the URI.
    pub(crate) fn read_local_resource(
        server: &str,
        uri: &str,
        extra_env: &HashMap<String, String>,
    ) -> AppResult<Value> {
        let mut config = local_config(server)?;
        merge_extra_env(&mut config, extra_env);
        exchange(&config, "resources/read", json!({"uri": uri}))
    }
    pub fn handle(allowed: &[String], request: &Value) -> AppResult<Value> {
        Self::handle_with_config(allowed, request, &local_config)
    }

    /// Call a local stdio MCP server by its configured name (same catalog Bob Shell uses).
    pub fn call_local_tool(
        server: &str,
        tool: &str,
        arguments: Value,
        extra_env: &HashMap<String, String>,
    ) -> AppResult<Value> {
        let mut config = local_config(server)?;
        merge_extra_env(&mut config, extra_env);
        let list = tool.trim().is_empty()
            || tool.eq_ignore_ascii_case("list")
            || tool.eq_ignore_ascii_case("tools/list");
        if list {
            exchange(&config, "tools/list", json!({}))
        } else {
            exchange(
                &config,
                "tools/call",
                json!({"name": tool, "arguments": arguments}),
            )
        }
    }

    /// List tools for a configured local MCP server.
    pub fn list_local_tools(
        server: &str,
        extra_env: &HashMap<String, String>,
    ) -> AppResult<Vec<Value>> {
        let result = Self::call_local_tool(server, "list", json!({}), extra_env)?;
        Ok(result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Discover tools across selected host MCP servers (stdio only).
    pub fn discover_catalog(
        server_names: &[String],
        extra_env: &HashMap<String, String>,
        max_tools: usize,
    ) -> Vec<DiscoveredMcpTool> {
        let mut out = Vec::new();
        for server in server_names {
            if out.len() >= max_tools {
                break;
            }
            let Ok(tools) = Self::list_local_tools(server, extra_env) else {
                continue;
            };
            for tool in tools {
                if !model_visible(&tool) {
                    continue;
                }
                if out.len() >= max_tools {
                    break;
                }
                let Some(name) = tool.get("name").and_then(Value::as_str).map(str::trim) else {
                    continue;
                };
                if name.is_empty() {
                    continue;
                }
                let description = tool
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                out.push(DiscoveredMcpTool {
                    server: server.clone(),
                    tool: name.to_string(),
                    description,
                    native_name: native_mcp_tool_name(server, name),
                    effect: tool_effect(&tool, name),
                });
            }
        }
        out
    }

    fn handle_with_config<F>(
        allowed: &[String],
        request: &Value,
        config_for: &F,
    ) -> AppResult<Value>
    where
        F: Fn(&str) -> AppResult<Value>,
    {
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let result: AppResult<Value> = match method {
            "initialize" => Ok(json!({
                "protocolVersion": request.get("params").and_then(|value| value.get("protocolVersion")).and_then(Value::as_str).unwrap_or("2025-06-18"),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "bob-work-mcp-gateway", "version": "1.0.0"}
            })),
            "ping" => Ok(json!({})),
            "tools/list" => {
                Self::listed_tools_with(allowed, config_for).map(|tools| json!({"tools": tools}))
            }
            "tools/call" => (|| -> AppResult<Value> {
                let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
                let external = params.get("name").and_then(Value::as_str).unwrap_or("");
                let (server, tool) = allowed
                    .iter()
                    .filter_map(|entry| split_qualified(entry))
                    .find(|(server, tool)| external_name(server, tool) == external)
                    .ok_or_else(|| {
                        AppError::PermissionDenied(
                            "Cet outil n’est pas exposé par la passerelle MCP.".into(),
                        )
                    })?;
                let config = config_for(server)?;
                exchange(
                    &config,
                    "tools/call",
                    json!({"name": tool, "arguments": params.get("arguments").cloned().unwrap_or_else(|| json!({}))}),
                )
            })(),
            "notifications/initialized" => return Ok(Value::Null),
            _ => {
                return Ok(
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Méthode MCP non prise en charge"}}),
                )
            }
        };
        Ok(match result {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(error) => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":error.to_string()}})
            }
        })
    }

    fn listed_tools_with<F>(allowed: &[String], config_for: &F) -> AppResult<Vec<Value>>
    where
        F: Fn(&str) -> AppResult<Value>,
    {
        let mut result = Vec::new();
        let mut servers = allowed
            .iter()
            .filter_map(|entry| split_qualified(entry).map(|v| v.0.to_string()))
            .collect::<Vec<_>>();
        servers.sort();
        servers.dedup();
        for server in servers {
            let config = config_for(&server)?;
            let response = exchange(&config, "tools/list", json!({}))?;
            for tool in response
                .get("tools")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
            {
                if !model_visible(&tool) {
                    continue;
                }
                let Some(name) = tool.get("name").and_then(Value::as_str).map(str::to_string)
                else {
                    continue;
                };
                if !allowed
                    .iter()
                    .any(|entry| entry == &format!("{server}::{name}"))
                {
                    continue;
                }
                let mut exposed = tool;
                if let Some(object) = exposed.as_object_mut() {
                    object.insert("name".into(), Value::String(external_name(&server, &name)));
                    object.insert(
                        "title".into(),
                        Value::String(format!("{} · {}", server, name)),
                    );
                }
                result.push(exposed);
            }
        }
        Ok(result)
    }
}

pub(crate) fn model_visible(tool: &Value) -> bool {
    tool.pointer("/_meta/ui/visibility")
        .and_then(Value::as_array)
        .is_none_or(|values| values.iter().any(|value| value == "model"))
}

pub(crate) fn app_visible(tool: &Value) -> bool {
    tool.pointer("/_meta/ui/visibility")
        .and_then(Value::as_array)
        .is_none_or(|values| values.iter().any(|value| value == "app"))
}

pub(crate) fn ui_resource_uri(tool: &Value) -> Option<&str> {
    tool.pointer("/_meta/ui/resourceUri")
        .or_else(|| tool.pointer("/_meta/ui~1resourceUri"))
        .and_then(Value::as_str)
        .filter(|uri| uri.starts_with("ui://") && uri.len() <= 2048)
}

pub(crate) fn ui_capabilities() -> Value {
    json!({"extensions":{"io.modelcontextprotocol/ui":{"mimeTypes":["text/html;profile=mcp-app"]}}})
}

fn split_qualified(value: &str) -> Option<(&str, &str)> {
    let (server, tool) = value.split_once("::")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}
fn external_name(server: &str, tool: &str) -> String {
    let digest = Sha256::digest(format!("{server}::{tool}").as_bytes());
    let suffix = digest[..4]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{}__{}__{}", safe_name(server), safe_name(tool), suffix)
}
fn safe_name(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn merge_extra_env(config: &mut Value, extra_env: &HashMap<String, String>) {
    if extra_env.is_empty() {
        return;
    }
    let Some(object) = config.as_object_mut() else {
        return;
    };
    let env = object
        .entry("env")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(env) = env.as_object_mut() else {
        return;
    };
    for (key, value) in extra_env {
        // Per-session credentials come from the encrypted integration store
        // and must replace host placeholders or stale inherited tokens.
        env.insert(key.clone(), Value::String(value.clone()));
    }
}

fn local_config(server: &str) -> AppResult<Value> {
    let workspace = WorkspaceService::new();
    let config = workspace
        .read_mcp_server_config(server)
        .ok_or_else(|| AppError::NotFound(format!("Serveur MCP {server} introuvable")))?;
    if config["disabled"] == true || config["enabled"] == false {
        return Err(AppError::PermissionDenied("Ce serveur MCP est désactivé.".into()));
    }
    if config.get("url").is_some()
        || config
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .is_empty()
    {
        return Err(AppError::ValidationFailed(
            "La passerelle expose uniquement les MCP locaux stdio.".into(),
        ));
    }
    Ok(config)
}

fn exchange(config: &Value, method: &str, params: Value) -> AppResult<Value> {
    stdio::exchange(config, method, params)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_stable_and_safe() {
        assert_eq!(
            external_name("my-server", "read.file"),
            "my_server__read_file__978ad942"
        );
        assert_eq!(
            native_mcp_tool_name("bob-work-github", "gh_status"),
            "mcp__bob_work_github__gh_status"
        );
    }
    #[test]
    fn qualified_allowlist_is_strict() {
        assert_eq!(split_qualified("server::tool"), Some(("server", "tool")));
        assert!(split_qualified("tool").is_none());
    }

    #[test]
    fn session_credentials_replace_host_placeholders() {
        let mut config = json!({
            "env": {
                "GITHUB_TOKEN": "${env:GITHUB_TOKEN}",
                "UNCHANGED": "value"
            }
        });
        let extra = HashMap::from([("GITHUB_TOKEN".to_string(), "fresh-token".to_string())]);
        merge_extra_env(&mut config, &extra);
        assert_eq!(config["env"]["GITHUB_TOKEN"], "fresh-token");
        assert_eq!(config["env"]["UNCHANGED"], "value");
    }

    #[test]
    fn classifies_each_mcp_tool_by_its_own_effect() {
        assert_eq!(
            tool_effect(
                &json!({"annotations":{"readOnlyHint":true}}),
                "create_pull_request"
            ),
            McpToolEffect::Read,
        );
        assert_eq!(
            tool_effect(&json!({}), "get_pull_request"),
            McpToolEffect::Read
        );
        assert_eq!(
            tool_effect(&json!({}), "create_pull_request"),
            McpToolEffect::Write
        );
        assert_eq!(
            tool_effect(&json!({}), "merge_pull_request"),
            McpToolEffect::Destructive
        );
        assert_eq!(tool_effect(&json!({}), "select_rows"), McpToolEffect::Read);
        assert_eq!(tool_effect(&json!({}), "update_rows"), McpToolEffect::Write);
        assert_eq!(
            tool_effect(&json!({}), "delete_rows"),
            McpToolEffect::Destructive
        );
    }

    #[test]
    fn returns_json_rpc_errors_for_non_allowlisted_calls() {
        let response = McpGatewayService::handle(
            &[],
            &json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"private__tool","arguments":{}}}),
        )
        .unwrap();
        assert_eq!(response["id"], 7);
        assert_eq!(response["error"]["code"], -32000);
    }

    #[test]
    fn exchanges_json_lines_with_a_stdio_server() {
        let response = exchange(
            &json!({
                "command": "/bin/sh",
                "args": ["-c", "IFS= read -r a; printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}'; IFS= read -r b; IFS= read -r c; printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[{\"name\":\"echo\"}]}}'"],
                "cwd": "/tmp"
            }),
            "tools/list",
            json!({}),
        )
        .unwrap();
        assert_eq!(response["tools"][0]["name"], "echo");
    }

    #[test]
    fn gateway_lists_and_calls_a_real_python_mcp_process() {
        let root = tempfile::tempdir().expect("temporary MCP directory");
        let script = root.path().join("echo_mcp.py");
        std::fs::write(
            &script,
            include_str!("../../../e2e/fixtures/mcp-echo-server.py"),
        )
        .expect("write MCP fixture");
        let config = json!({
            "command": "python3",
            "args": [script.to_string_lossy()],
            "cwd": root.path().to_string_lossy()
        });
        let resolve = |server: &str| {
            if server == "echo-live" {
                Ok(config.clone())
            } else {
                Err(AppError::NotFound(server.into()))
            }
        };
        let allowed = vec!["echo-live::echo_text".to_string()];

        let listed = McpGatewayService::handle_with_config(
            &allowed,
            &json!({"jsonrpc":"2.0","id":10,"method":"tools/list"}),
            &resolve,
        )
        .expect("list tools through gateway");
        let exposed_name = listed["result"]["tools"][0]["name"]
            .as_str()
            .expect("external tool name")
            .to_string();
        assert!(exposed_name.starts_with("echo_live__echo_text__"));

        let called = McpGatewayService::handle_with_config(
            &allowed,
            &json!({
                "jsonrpc":"2.0",
                "id":11,
                "method":"tools/call",
                "params":{"name":exposed_name,"arguments":{"text":"passerelle-réelle"}}
            }),
            &resolve,
        )
        .expect("call tool through gateway");
        assert_eq!(
            called["result"]["structuredContent"]["echo"],
            "passerelle-réelle"
        );
    }
}
