# Bob Work

Bob Work brings the macOS desktop application and its mobile client together in one repository.

- macOS downloads and version history are on [GitHub Releases](https://github.com/akedidi/BobWork/releases).
- The [BobMobile guide](BobMobile/README.md) covers building the iOS and Android client from source.

## Repository layout

```text
Git root
├── BobDesktop/              macOS application, local backend, and runtimes
│   ├── apps/macos/          React frontend and Tauri/Rust shell
│   ├── packages/            shared desktop types, UI, and chat-display rules
│   ├── docs/                architecture, security, and operations
│   └── README.md            complete desktop guide
├── BobMobile/               Expo client for iOS and Android
│   ├── src/                 screens, remote API, and application state
│   ├── assets/              visual resources
│   └── README.md            complete mobile guide
├── .github/workflows/       verification, release, and smoke tests
└── README.md                product overview
```

Shared chat display rules (`normalizeAssistantMarkdown`, `formatMessageTimestamp`) live in
`BobDesktop/packages/chat-display` (`@bob-work/chat-display`). BobMobile consumes that package
so message formatting stays aligned with Desktop.

## Product architecture

```text
┌──────────────────── BobMobile ────────────────────┐
│ React Native / Expo                               │
│ conversations · projects · files · settings       │
│ opt-in location · notifications · SSE             │
└───────────────────────┬───────────────────────────┘
                        │ authenticated HTTPS
                        │ REST + Server-Sent Events
                        ▼
┌──────────────────── BobDesktop ───────────────────┐
│ React / TypeScript / Vite                         │
│ chat · previews · plugins · integrations          │
├───────────────────────┬───────────────────────────┤
│ Tauri IPC             │ mobile API / MCP gateway │
├───────────────────────▼───────────────────────────┤
│ Rust backend                                      │
│ services · permissions · scheduler · SQLite       │
│ local vault · artifacts · runtime management      │
└───────────┬───────────────────────┬───────────────┘
            │ bob run              │ stdio / HTTP
            ▼                      ▼
┌────────────────────┐   ┌─────────────────────────┐
│ IBM Bob Shell      │   │ MCP · APIs · SSH        │
│ agent · modes      │   │ specialized tools       │
│ skills · sessions  │   │ remote systems          │
└────────────────────┘   └─────────────────────────┘
```

BobDesktop is the source of truth. It runs Bob Shell, stores SQLite history, enforces permissions, and manages local resources. In remote mode, BobMobile uses the authenticated Mac API. It also provides an independent on-device workspace with its own local history and files, connecting directly to IBM for model inference.

## Runtime architecture

A plugin describes a product capability; a runtime supplies the executables and libraries required to run that capability. These concepts remain separate.

```text
                          user request
                               │
                               ▼
                     selected plugin / tool
                               │
                       capability resolution
                               │
              ┌────────────────┼────────────────┐
              ▼                ▼                ▼
       shared runtime    managed external   private runtime
       bundled/reused    optional runtime   explicitly bundled
       by Bob Work       managed by Bob     by a personal plugin
              │                │                │
              └────────────────┴────────────────┘
                               │
                    controlled local process
                  timeout · environment · logs
```

| Class | Example | Lifecycle |
|---|---|---|
| Shared | visualization, diagrams, LaTeX, Pandoc, PDF.js, compatible Python | Shared by multiple capabilities; not removable when it belongs to the application core |
| Managed external | isolated Qiskit or CodeGraph | Suggested only when a task needs it; installed, integrity-checked, and removable when the strategy is supported |
| Plugin private | dependency explicitly bundled by the author of a personal plugin | Deployed with that plugin and isolated from the shared platform |

External dependencies that cannot be managed safely remain detectable and documented. Bob Work then asks for manual installation instead of silently taking ownership of a system runtime.

## Current source snapshot — 2026-12-30

- Desktop: Bob Shell and ICA integration, runtime management, task permissions, and durable receipts for mobile-delegated work.
- Mobile: independent IBM agent, activity and plans, projects with opt-in memory, iPhone/Duo layouts, and explicit delegation to a connected desktop.
- Bot proactive follow-ups are withdrawn: startup disables persisted Bot background settings and no Bot supervisor is registered. Existing history is preserved.
- Delegated work needs the Mac awake, connected, and Bob Work running. Phone-local work pauses in the background. Live IBM, physical devices, network-loss recovery, and Mac-restart behavior require separate validation.

## Quick start

### BobDesktop

```bash
cd BobDesktop
pnpm install --frozen-lockfile
python3 apps/macos/scripts/build-document-runtimes.py
pnpm dev
```

Main requirements: macOS 12+, Node.js 24.21 or newer, pnpm 10, stable Rust, and IBM Bob Shell available on `PATH`.

### BobMobile

```bash
cd BobMobile
npm ci
npm start
```

For the independent workspace, open **This iPhone** and configure IBM model access in account settings. To use the Mac workspace, open Bob Work on the Mac, enable **Settings → Remote Control**, and use the secure link in BobMobile.

## Verification commands

```bash
# Desktop
cd BobDesktop
pnpm mac:verify
pnpm mac:test:rust

# Mobile
cd ../BobMobile
npm run typecheck
npx expo prebuild --platform ios --no-install
npm run test:i18n
npm run test:visualization
npm run test:maps
```

## Detailed documentation

- [BobDesktop architecture and development](BobDesktop/README.md)
- [BobMobile architecture and development](BobMobile/README.md)
- [Shared LaTeX, Pandoc, and PDF runtimes](BobDesktop/docs/shared-document-runtimes.md)
- [Desktop technical documents](BobDesktop/docs/)

## Security overview

- Secrets remain on the Mac in the local encrypted vault.
- The mobile API uses a revocable bearer token controlled by Remote Control.
- Sensitive actions follow Bob Work permission and approval policies.
- Local sandbox mode can restrict disk access.
- Current location is disabled by default and used only after explicit consent.
- Secrets and `.env` files must never be committed.

## Contributing

Work inside the relevant project directory, run that project's tests, and update its README whenever architecture, commands, or runtime lifecycles change. Root GitHub workflows currently verify and publish BobDesktop.
