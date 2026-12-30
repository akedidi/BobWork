//! Read-only MCP / OAuth integration status for Bot discovery.
//! Status only — never secrets, tokens, headers, or live tool calls.
use super::{models::*, store::bounded};
use crate::{
    error::AppResult,
    models::workspace::McpServer,
    services::{
        integration_oauth::IntegrationOAuthService, workspace::WorkspaceService,
    },
};

const CATALOG: &[&str] = &[
    "github",
    "slack",
    "monday",
    "outlook-mail",
    "teams",
    "outlook-calendar",
    "onedrive",
    "onenote",
];

pub(super) fn collect(settings: &MovesSettings) -> AppResult<Vec<MoveSource>> {
    if !settings.include_integrations {
        return Ok(vec![]);
    }
    let mut sources = mcp_sources(&WorkspaceService::new().list_mcp_servers());
    sources.extend(integration_sources(&IntegrationOAuthService::new()));
    Ok(sources)
}

pub(super) fn mcp_sources(servers: &[McpServer]) -> Vec<MoveSource> {
    let mut sources = Vec::new();
    for server in servers.iter().take(14) {
        let state = if server.enabled {
            "enabled"
        } else {
            "disabled"
        };
        let detail = format!(
            "MCP connector « {} ». Transport: {}. State: {}. Built-in: {}. Config status: {}. Evidence only — do not invent tools or claim a live probe. Never lecture the user to configure Integrations, install a connector, or upsell MCP when empty. Only ground a tip in this connector when it enables a concrete next step from history or an active project. Never request new secrets or silent access grants.",
            server.name,
            bounded(&server.transport, 40),
            state,
            server.builtin,
            bounded(&server.status, 40)
        );
        sources.push(MoveSource {
            id: format!("mcp:{}", server.name),
            kind: "mcp".into(),
            title: bounded(&format!("MCP · {}", server.name), 160),
            detail: bounded(&detail, 900),
            project_id: None,
            conversation_id: None,
        });
    }
    // Empty catalog → silence. Never invent an mcp:catalog source that invites
    // « configure Integrations » nagware when nothing is connected.
    sources
}

pub(super) fn integration_sources(oauth: &IntegrationOAuthService) -> Vec<MoveSource> {
    CATALOG
        .iter()
        .filter_map(|id| {
            let status = oauth.connection_status(id, false);
            // Only established connections are evidence. Unconnected / not_configured
            // catalog rows are setup bait — prefer silence over « brancher X » tips.
            if !status.connected {
                return None;
            }
            let state = if status.scope_satisfied {
                "connected"
            } else {
                "connected_but_scopes_incomplete"
            };
            let account = status
                .account_label
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .map(|value| format!(" Account: {}.", bounded(value, 80)))
                .unwrap_or_default();
            let detail = format!(
                "Integration « {id} ». State: {state}.{account} Auth method: {}. Evidence only — do not claim inbox/API contents were read. Use this established connection for a concrete next step tied to history or a project; never request tokens or lecture about setup.",
                status.auth_method.as_deref().unwrap_or("none")
            );
            Some(MoveSource {
                id: format!("integration:{id}"),
                kind: "integration".into(),
                title: bounded(&format!("Integration · {id}"), 160),
                detail: bounded(&detail, 900),
                project_id: None,
                conversation_id: None,
            })
        })
        .collect()
}
