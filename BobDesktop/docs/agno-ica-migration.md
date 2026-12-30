# ICA harness → Agno migration

**Scope:** ICA agent runtime only. Bob Shell path (`agent_provider=bob`) is unchanged.

**Status (2026-09):** Agno is the **only** ICA runtime. `drive_turns` legacy removed. Flag `BOB_ICA_RUNTIME=legacy|off|drive_turns` now errors. Bob Shell unchanged.

---

## Phase checklist

| # | Phase | Status |
|---|--------|--------|
| 1 | Mapping | **Done** (this document) |
| 2 | Sidecar Python + Agno adapter + flag | **Done** — `services/ica_agno.rs` + `resources/ica-agno/` |
| 3 | IcaModelGateway (effort, modèles) | **Done** — session `run_payload` + `OpenAIChat` (inline) |
| 4 | Tool bridge + PermissionEngine | **Done** — JSON bridge → Rust `execute_tool` / `require_permission` |
| 5 | Skills progressive disclosure | **Done** — `list_skills` / `load_skill` + catalog hint; mentions still auto-load |
| 6 | Modes Ask / Plan | **Done** — Ask read-only; Plan may edit (no shell); Orchestrator full |
| 7 | Mode Orchestrator + Team | **Done** — single Agent (Team disabled: empty Gemini / no MCP) |
| 8 | EventTranslator → UI Bob | **Done** — tokens/activity/subagents + `bob-context-usage` / `ica-usage-updated` estimate |
| 9 | Tests parité + bypass permissions | **Done** — Rust unit + pytest sidecar (`pnpm mac:test:agno`) |
| 10 | Retirer `drive_turns` legacy | **Done** — Agno-only path |

---

## Architecture (shipped)

```text
UI → send_message → ica_agent::run_agent
                         │
                         ▼
              IcaHarnessSession (tools, perms, plan)
                         │
                         ▼
              ica_agno::run_session (sidecar IPC)
                         │
                         ▼
              resources/ica-agno (Agent | Team)
                         │ tool_request
                         ▼
              execute_tool → PermissionEngine (hard-deny)
```

## Permissions

Same Composer groups: `read|edit|execute|mcp|skill|todo|subagent`. Denied tools return `ERROR: permission '…'`. Agno never touches the host FS/shell itself.

## Skills

1. Short catalog injected when `skill` is allowed.
2. `@skill:` / `@plugin:` / integrations still auto-load truncated guides.
3. Agent calls `list_skills` → `load_skill(slug)` for full SKILL.md + resource list (adds skill root to `allowed_roots`).

## Events

| Event | Agno path |
|-------|-----------|
| `bob-token` | stream chunks |
| `bob-activity` | step / thought / tool_* / subagent_* |
| `bob-session-done` | success + fileChanges |
| `bob-context-usage` | estimate at session end |
| `ica-usage-updated` | estimate recorded per model |

## Non-goals (unchanged)

- Replacing Bob Shell
- Rewriting skill packs as Agno-only packages
- RuntimeManager chaining for ICA
- Apple-notarized / GHES updater from ad-hoc local installs
