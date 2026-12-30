# ADR-0007 — Universal capability packs

Status: accepted and implemented

## Context

Bob Work already has plugins, deployed Bob Shell skills, MCP configuration,
schedules and ICA/Agno integration. Treating every external ecosystem as a
Bob Work plugin would erase distinctions between skills, agents, teams and
workflows, and would make uninstall ownership unsafe.

## Decision

External sources are normalized into a versioned `CapabilityPack`. Adapters are
read-only: they detect, inspect and translate, but never write to Bob storage.
The pack manager alone resolves sources, enforces limits, creates an immutable
snapshot, records every owned file and checksum, and updates the active registry
atomically. Existing plugin, MCP, permission and scheduler services remain the
projection/execution targets; no competing subsystem is introduced.

Every component records one honest compatibility level: `native`, `adapted`,
`emulated`, `instruction-only`, `partial`, `unsupported` or `blocked`.
Agent Plugins v1 portable fields are limited to Skills and MCP. Bob-specific
agents, teams and workflows live under `extensions.bobWork`.

The desktop UI is the primary user experience. A deliberately thin CLI is
dispatched by the existing `bob-work` binary before the desktop runtime starts.
It exists for unattended automation, CI, generic installer integration,
recovery and reproducible E2E tests. Both façades call the same Rust manager and
use `BOB_WORK_HOME` for isolated tests.

Open Workflow 1.x is compiled into a provider-independent IR. The Bob Work
engine, rather than Agno or Bob Shell, owns durable execution state. Agent and
Team nodes may delegate to provider executors; unsupported node executors fail
preflight before a run is created.

Open Workflow cron/interval triggers are projected into the existing scheduler,
paused by default. Once explicitly enabled, the scheduler invokes the canonical
workflow engine directly and mirrors its durable checkpoint into SQLite. Pack
upgrades stage the new snapshot and projections, swap the active registry only
after validation, and roll back on failure; detected local modifications block
the upgrade rather than being overwritten.

## Consequences

- New catalogs are added as adapters without changing transaction logic.
- Inspection and dry-run never execute pack code.
- Modified installed files are preserved in a timestamped recovery directory
  during removal.
- Open Workflow support is explicitly `emulated`; workflow-like YAML from
  other ecosystems is `unsupported`, never presented as executable.
- SQLite migration 026 stores the desktop pack registry and workflow relational
  model. The standalone CLI uses atomic JSON checkpoints so it operates while
  the application is closed; the desktop projects manifests into SQLite.
