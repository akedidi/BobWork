# Capability packs

## Architecture

`packs::adapters` discovers Agent Skills, Agent Plugins v1, ECC,
wshobson/agents, BMad and Superpowers and emits one canonical model.
`packs::manager` owns source resolution, limits, symlink rejection, immutable
snapshots, SHA-256 ownership, inter-process locking, rollback and recovery.

The desktop projects manifests into migration 026's canonical SQLite tables.
Agent Skills are projected with ownership markers into Bob's native skills
directory. Existing plugin, MCP, scheduler and permission services remain the
only projection targets for their respective capabilities.

Storage is `$BOB_WORK_HOME/packs/<id>/<version>` or `~/.bob/packs`; project
scope uses `<project>/.bob-work` and `<project>/.bob/skills`. No package code is
executed during inspect, plan or install.

## UI and CLI

**Plugins → Packs agentiques** is the primary surface: inspect, install, list,
enable/disable, verify integrity, transactionally upgrade and remove. Sensitive
permissions and executable files require a separate confirmation. The composer
resolves visible, typed `@skill:`, `@agent:`, `@team:` and `@workflow:`
references; installed agent/team instructions are loaded through the contained
bundle reader, not from arbitrary paths.

The CLI is a thin façade over the same manager. It is retained for CI,
unattended scripts, generic Agent Skills installers, support/recovery and
repeatable E2E tests while the app is closed:

```text
bob-work pack adapters|search|inspect|plan|install|list|status|doctor
bob-work pack repair|upgrade|disable|enable|remove
bob-work agent list|inspect|run
bob-work team list|inspect|run
bob-work skill list|inspect
bob-work workflow list|inspect|validate|graph|run
bob-work workflow status|logs|suspend|resume|retry|cancel|replay
```

Mutations accept `--dry-run`, `--json`, `--yes`, `--project` and
`--scope user|project`. Executables, sensitive permissions and approval resumes
also require `--approve-sensitive`; `--yes` cannot bypass that boundary.

## Compatibility

| Primitive | Bob Shell | ICA/Agno | Bob Work engine |
|---|---|---|---|
| Skill | native/adapted | adapted | typed registry |
| Agent | adapted through public `bob run` | Agno Agent | typed registry |
| Team | adapted through bounded role prompt | Agno Team runtime implemented; pack routing remains partial pending live per-model probes | bounded orchestration |
| Workflow | agentic nodes only | Agent/Team nodes | emulated Open Workflow IR |
| Graph | unsupported | partial | native read-only graph/state |
| MCP | native | gateway | explicit, collision-checked projection with pack ownership marker |
| Hook | Bob Work | Bob Work | blocked by default |
| Schedule | Bob Work | Bob Work | real scheduler projection, paused by default |

Every component reports `native`, `adapted`, `emulated`, `instruction-only`,
`partial`, `unsupported` or `blocked`. Unsupported executors fail before a run
is created. No synthetic sub-agent event or native-parity claim is produced.

## Agent Plugins v1

Portable v1 fields are limited to Skills and MCP. Agents, teams, workflows,
commands, hooks, rules and schedules are read only under `extensions.bobWork`.
Unknown standard fields never receive invented Bob semantics.

## Open Workflow

The pinned validator identifier is `bob-work-ows-1.0.3-r1`. Implemented IR
nodes include `set`, `do`, `fork`, `switch`, `if`, bounded `while`, `for`,
`try/catch`, `wait`, approval/human input, `raise`, Skill, Agent, Team and
explicitly approved argv-based process execution. Runs checkpoint after every
transition and survive process restarts.

Compatible cron/interval declarations are projected into Bob Work's existing
scheduler in the paused state. Enabling the schedule updates the workflow
trigger and launches the canonical engine directly; it does not ask an LLM to
pretend to run the graph. Unsupported external nodes still fail preflight.
Desktop runs are mirrored idempotently to workflow runs, steps, events,
checkpoints and approvals in SQLite while atomic JSON remains the recovery
source when the app is closed.

HTTP, OpenAPI, MCP, A2A, container, event and artifact executors are declared
in the IR but fail preflight until an approved executor is connected. YAML files
that merely resemble workflows but are not Open Workflow 1.x are registered for
provenance with compatibility `unsupported`.

## Real verification

ECC 2.2.2 was pinned to commit
`934195f955cf0da847d59fcd6f68856bce112d8b` in an isolated `/tmp` home. Bob
Work dynamically found 3,730 files and 582 components: 73 agents, 112 commands,
85 rules, 295 skills and 17 workflow-like files. Install, doctor,
disable/enable, upgrade plan, removal dry-run, real removal and idempotent second
removal passed. Transactional upgrade replacement is also covered offline,
including projection replacement and refusal to overwrite local changes. The
17 files are not Open Workflow 1.x and are marked
`unsupported`.

A real agent launch reached `bob run` and stopped because this shell environment
has no `BOB_API_KEY`; no successful response is claimed. The deterministic Open
Workflow fixture completed validate, graph, run, status, replay, durable
approval pause, denied unapproved resume, approved resume and removal.

## Adding an adapter

Implement `PackAdapter`, keep inspection side-effect free, assign compatibility
per component and return the canonical model. An adapter never writes into Bob
directories. Add offline fixtures covering detection, parsing, invalid paths
and portability warnings.

Generic Agent Skills installers should add a `bob-work` target that delegates
user/project installs to `bob-work pack install`. Upstream contributions must
advertise only portable `SKILL.md` support, not Bob-specific extensions.
