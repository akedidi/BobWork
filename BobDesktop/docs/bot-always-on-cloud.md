# Bot / Dot — always-on cloud (honest limits)

## What exists today

Dot (Bot proactivity) runs **inside Bob Work on this Mac** (sidebar → Bot):

- Supervisor ~60s while the app is open
- Local SQLite context (projects, pending approvals, MCP status, watches)
- Discovery + digests only when the process is alive
- **macOS-only surface** — Telegram is a remote Bob client, not a Dot destination

Turning the Mac off, quitting Bob Work, or sleeping without a wake path stops Dot.

## Feature flag (client readiness)

`MovesSettings.cloudAlwaysOnOptIn` is a **local preference only**.

- Snapshot field `cloudAlwaysOnAvailable` is always `false` in this repo
- Settings shows an honest note + optional “remember my interest” toggle
- No hosted worker, queue, or remote inference is provisioned by that flag

## Target architecture (not shipped)

```
Mac (Bob Work) ──sync encrypted context──► Always-on worker
                                           ├─ discovery budgets
                                           ├─ push to Desktop Bot chat / Inbox
                                           └─ never silent agent:start
                                           (Telegram remains remote chat/control only)
```

Required before claiming always-on:

1. Hosted runtime with the same permission model as Desktop
2. Encrypted sync of goals / source fingerprints (not raw secrets)
3. Explicit user opt-in separate from local proactivity
4. Kill switch + budget parity (1–2 tips/day, quiet hours)

## Local hooks / stubs in-repo

| Piece | Status |
| --- | --- |
| Settings opt-in + copy | Shipped |
| `cloudAlwaysOnAvailable: false` | Shipped |
| Telemetry silence vs tips | Local SQLite `moves_telemetry` |
| Hosted worker | **Not in this tree** |

Do not advertise cloud always-on as available until a real worker lands.
