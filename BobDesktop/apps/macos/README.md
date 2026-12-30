# Bob Work macOS application

Tauri 2 and React 19 desktop application shipped as part of the BobDesktop workspace.

For installation, architecture, testing, security, and platform support, see the [BobDesktop README](../../README.md).

## Current source snapshot

Updated 2026-12-30. Bot proactive follow-ups are withdrawn: startup disables their persisted settings and the Bot supervisor is not registered. Explicit user tasks and mobile-delegated work remain separate services. Delegated execution requires Bob Work running on an awake, connected Mac. See the [desktop guide](../../README.md) for limitations.

Source publication on [GitHub.com](https://github.com/akedidi/BobWork) does not change the enterprise updater endpoint documented below or publish signed binaries.

## Local commands

Run these commands from `BobDesktop/`:

```bash
pnpm install --frozen-lockfile # install workspace dependencies
pnpm dev                     # start Tauri development mode
pnpm mac:release             # clean, build, and certify the Release app
pnpm mac:release:adhoc       # clean Release + stable ad-hoc sign → /Applications/Bob Work.app
pnpm mac:install:adhoc       # incremental ad-hoc Release install + launch
pnpm mac:install:test        # incremental Bob Work-test rebuild + install + launch
pnpm mac:release:test        # same pipeline for Bob Work-test + install to /Applications
pnpm mac:dmg                 # clean, build, and certify the Release DMG
pnpm mac:test:ts             # frontend unit tests
pnpm mac:test:agno           # ICA Agno sidecar pytest suite
pnpm mac:test:rust           # Rust unit tests
pnpm mac:test:e2e            # WebdriverIO end-to-end suite
pnpm mac:smoke:bob           # smoke test against a real Bob Shell
pnpm mac:verify              # typecheck, unit tests, and Vite build
pnpm mac:cache:guard         # invalidate stale Rust artifacts when inputs change
pnpm mac:cache:trim          # trim the Rust cache only after its size threshold
```

### Recent Integrations & Quality Checks
Scripts have been added for automated E2E capabilities and Engine verification:
- `apps/macos/scripts/run-bob-vs-ica-parity.sh`: Run task comparisons and execution parity between Bob Shell and ICA.
- `apps/macos/scripts/run-ica-plugin-validation.sh`: Validates internal ICA plugin behaviors using Agno agents (E.g. testing `python` E2E capabilities directly through MCP).

Run these from `BobDesktop/` (workspace root). `pnpm mac:release` and `pnpm mac:release:test` always rebuild from clean Release inputs. Use `pnpm mac:install:test` for a faster incremental Bob Work-test install.

### Bob Work vs Bob Work-test

| Field | Bob Work | Bob Work-test |
|---|---|---|
| Command | `pnpm mac:release` | `pnpm mac:install:test` / `pnpm mac:release:test` |
| Product / window title | Bob Work | Bob Work-test |
| Bundle id | `com.bobwork.desktop` | `com.bobwork.desktop.test` |
| Executable | `Contents/MacOS/bob-work` | `Contents/MacOS/bob-work-test` |
| CFBundleName | Bob Work | Bob Work-test |
| Info.plist | `Info.plist` | `Info.test.plist` |
| Icons | `icons/` | `icons/test/` (amber **T** badge) |
| App data | `~/Library/Application Support/com.bobwork.desktop/` | `…/com.bobwork.desktop.test/` |
| Automation socket | `~/.bob/run/applescript.sock` | `~/.bob/run/applescript-test.sock` |

Identity constants live in `scripts/app-identity.sh`, `src-tauri/src/app_identity.rs`, `tauri.conf.json`, and `tauri.test.conf.json`. Never ship the same `Contents/MacOS` binary name for both apps — macOS Automation / TCC conflates them.

After `pnpm mac:release:test` or `pnpm mac:install:test`, launch the side-by-side build with:

```bash
pnpm --filter macos run open:test-app
```

Use Bob Work-test when you need a clean install scenario or to compare sessions against production Bob Work on the same machine.

`pnpm mac:release` selects a stable Apple Development signing identity when available and rejects an ad-hoc designated requirement during certification. The current internal release workflow uses an Apple Development/Personal Team identity and signed Tauri updater artifacts; it is not Apple-notarized.

For a **local-only** install without a Developer certificate, use `pnpm mac:release:adhoc` (clean) or `pnpm mac:install:adhoc` (incremental + launch). These force a stable ad-hoc signature (`identifier "com.bobwork.desktop"`), replace `/Applications/Bob Work.app`, and skip the certified-release verifier. Do not publish ad-hoc builds to the GHES updater.

**Never** copy a bare `cargo build --release` binary into `/Applications/Bob Work.app` — that drops the embedded frontend and yields a white screen. Prefer `bash scripts/install-adhoc-release.sh --incremental --open`, or `INSTALL_APPS=1 bash scripts/ensure-dev-app.sh release` after a real Tauri bundle. `bash scripts/guard-applications-bundle.sh` checks the installed app.

The Rust backend lives in `src-tauri/` and can also be tested directly:

```bash
cargo test --manifest-path apps/macos/src-tauri/Cargo.toml
```

The cache threshold can be overridden for one run, for example:

```bash
BOB_WORK_CACHE_MAX_GIB=6 pnpm mac:cache:trim
```

Threshold-based trimming preserves incremental compilation while the cache remains reasonable. Release commands use the stricter clean-build and bundle-certification pipeline documented in the main README.

## Publishing a GitHub Enterprise release (automatic updates)

Shipped builds poll `https://github.ibm.com/AKedidi/BobWork/releases/latest/download/latest.json` (see `scripts/updater-endpoint.mjs`). The sidebar shows an update icon beside **Settings** only when that manifest advertises a newer signed version. Private GHES assets are fetched with a Bearer token when available (`BOBWORK_UPDATER_TOKEN`, GitHub integration / `GH_TOKEN`, or `gh auth token --hostname github.ibm.com`). Override the endpoint with `BOBWORK_UPDATER_ENDPOINT` if releases are mirrored elsewhere.

To publish when you want users to receive an update (not on every local build):

1. Bump `version` in `package.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.
2. Commit and push, then create and push the matching tag, for example: `git tag v0.1.11 && git push origin v0.1.11`.
3. The [Release macOS](../../../.github/workflows/release.yml) workflow signs and certifies the bundle, uploads the DMG, and publishes signed updater artifacts including `latest.json`. It does not perform Apple notarization with the current Personal Team certificate.

The updater replaces only the application bundle. User data under `~/Library/Application Support/com.bobwork.desktop/` (SQLite, settings, backups, plugins) is untouched.
