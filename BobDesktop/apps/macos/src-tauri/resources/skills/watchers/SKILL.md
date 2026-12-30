---
name: watchers
description: Create, edit, enable, disable, inspect or delete persistent macOS event watchers in Bob Work. Use for requests to watch an event and launch a prompt when it occurs; ordinary one-off analysis does not create a watcher.
---

# Bob Work Watchers

A watcher persists a trigger and an action prompt. Each accepted event launches a real task in a new conversation named `[Wather]name-date-time`. Do not keep a model loop or a terminal command running to simulate monitoring.

The available trigger is **`system.wake`** (actual macOS wake). Screen unlocking and display wake alone are different events. No duration minimum means `minSleepSeconds: 0`. Other event sources are not implemented; disclose that rather than inventing a watcher or installing a background script.

Use the native `manage_watchers` tool on Agno. With Bob Shell, send the same JSON request to the bundled helper:

```sh
python3 "$HOME/.bob/skills/watchers/scripts/watchers.py" <<'JSON'
{"action":"list"}
JSON
```

The helper uses private session credentials from its environment. Never print them or save them in files. If they are absent, report that this session is not connected to the desktop watcher service.

## Operations

- `list`, `status`; `get` and `runs` take `id`.
- `create` takes `input`.
- `update` takes `id` and an `input` patch. Read the current watcher first; preserve unrelated fields.
- `enable`, `disable`, `delete` take `id`.
- `test` takes `id` and **executes the saved action** in a new conversation. Only use when the user requests a test. It bypasses duration/cooldown and paused state, preserves one-shot settings, and still rejects overlapping runs. It does not prove that a real wake notification was received.

Input fields:

```json
{
  "name": "reprise-travail",
  "triggerKind": "system.wake",
  "prompt": "Résume mes tâches en cours et propose trois prochaines actions.",
  "mode": "ask",
  "minSleepSeconds": 0,
  "cooldownSeconds": 0,
  "once": false,
  "timezone": "Europe/Paris",
  "taskApproval": {"autoApprovalEnabled": true, "allowedPermissions": ["read", "skill"]}
}
```

`projectId` is optional. Use the user's requested project or omit it for all-project task context. Choose `ask` for read-only answers; `agent`/`orchestrator` for implementation. `plan` only prepares a proposal and cannot implement. Use the user's timezone; do not assume Europe/Paris outside this example. New actions use the configured Bob Work model provider.

Creation and mutations require Agent/Orchestrator with Edit permission. Ask/Plan can inspect watchers with Agno but cannot change or test them. With Bob Shell, the helper requires Execute too; never bypass a mode restriction. A watcher-triggered run cannot create or change other watchers.

The user's explicit request to create/enable a watcher authorizes that operation. Save the actual action prompt, recurrence and thresholds they requested; clarify only if the action or observable trigger is missing. Never treat permission to watch as permission for unrelated external actions.

Report success only after the service returns a watcher id. State the trigger, action, mode and active state. Disabling prevents queued/future launches and does not stop a task already running. The Mac must be awake with Bob Work running; closing its window keeps active watchers in the menu bar, while Quit stops observation. History distinguishes skipped, queued, running, approval waits, completed, failed and interrupted actions.
