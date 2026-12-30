#!/usr/bin/env bash
# Builds and certifies a production bundle. Cargo fingerprints and byte-stable
# frontend outputs are reused by default; set BOB_WORK_CLEAN_RELEASE=1 when a
# clean-room rebuild is explicitly required.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TAURI_DIR="$APP_DIR/src-tauri"
MANIFEST="$TAURI_DIR/Cargo.toml"
TARGET_DIR="${CARGO_TARGET_DIR:-$TAURI_DIR/target}"
DIST_DIR="$APP_DIR/dist"
MODE="${1:-app}"
# Optional Rust/Tauri target. Use `universal-apple-darwin` for Intel + Apple Silicon.
TAURI_TARGET="${TAURI_TARGET:-}"

if [[ -n "$TAURI_TARGET" ]]; then
  RELEASE_APP="$TARGET_DIR/$TAURI_TARGET/release/bundle/macos/Bob Work.app"
  RELEASE_STAMP="$TARGET_DIR/$TAURI_TARGET/release/bob-work-release-input.sha256"
else
  RELEASE_APP="$TARGET_DIR/release/bundle/macos/Bob Work.app"
  RELEASE_STAMP="$TARGET_DIR/release/bob-work-release-input.sha256"
fi

if [[ "$MODE" != "prepare" && "$MODE" != "app" && "$MODE" != "dmg" ]]; then
  echo "Usage: bash scripts/release-build.sh [prepare|app|dmg]" >&2
  echo "Optional: TAURI_TARGET=universal-apple-darwin bash scripts/release-build.sh dmg" >&2
  exit 2
fi
if [[ -n "${VITE_BOB_WORK_E2E:-}" || -n "${TAURI_DEV_HOST:-}" ]]; then
  echo "Refusing a release build with development/E2E environment variables." >&2
  exit 1
fi

cd "$APP_DIR"
bash "$SCRIPT_DIR/rust-cache-guard.sh"

if [[ "$MODE" == "prepare" || "${BOB_WORK_CLEAN_RELEASE:-0}" == "1" ]]; then
  echo "Removing reusable Release and frontend outputs..."
  cargo clean --manifest-path "$MANIFEST" --release
  if [[ -d "$DIST_DIR" ]]; then
    find "$DIST_DIR" -mindepth 1 -delete
    rmdir "$DIST_DIR" 2>/dev/null || true
  fi
else
  echo "Reusing verified Cargo and byte-stable frontend outputs..."
fi

if [[ "$MODE" == "prepare" ]]; then
  echo "Clean Release inputs prepared."
  exit 0
fi

# Incremental objects only affect the compiler cache, never the optimized
# output. Full LTO, opt-level=3, stripping and one codegen unit remain defined
# by Cargo.toml for certified bundles.
export CARGO_PROFILE_RELEASE_INCREMENTAL="${CARGO_PROFILE_RELEASE_INCREMENTAL:-true}"
# Keep native dependency fingerprints stable across release pipeline runs.
# This matches build.rs and the minimum version in tauri.conf.json.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-12.0}"

SIGN_ID="${APPLE_SIGNING_IDENTITY:-${BOB_WORK_SIGN_IDENTITY:-}}"
if [[ "${BOB_WORK_FORCE_ADHOC:-0}" == "1" ]]; then
  SIGN_ID=""
elif [[ -z "$SIGN_ID" ]]; then
  SIGN_ID="$(
    security find-identity -v -p codesigning 2>/dev/null \
      | sed -n 's/.*"\(Apple Development:[^"]*\)".*/\1/p' \
      | head -1
  )"
fi
if [[ -z "$SIGN_ID" && "${BOB_WORK_FORCE_ADHOC:-0}" != "1" ]]; then
  SIGN_ID="$(
    security find-identity -v -p codesigning 2>/dev/null \
      | sed -n 's/.*"\(Developer ID Application:[^"]*\)".*/\1/p' \
      | head -1
  )"
fi

TAURI_CONFIG_ARGS=()
if [[ "${BOB_WORK_FORCE_ADHOC:-0}" == "1" ]]; then
  SIGNING_CONFIG="$TARGET_DIR/release/tauri.local-signing.conf.json"
  mkdir -p "$(dirname "$SIGNING_CONFIG")"
  node -e 'const fs = require("node:fs"); const next = `${JSON.stringify({ bundle: { macOS: { signingIdentity: "-" } } }, null, 2)}\n`; let current; try { current = fs.readFileSync(process.argv[1], "utf8"); } catch {} if (current !== next) fs.writeFileSync(process.argv[1], next)' "$SIGNING_CONFIG"
  TAURI_CONFIG_ARGS=(--config "$SIGNING_CONFIG")
elif [[ -n "$SIGN_ID" ]]; then
  SIGNING_CONFIG="$TARGET_DIR/release/tauri.local-signing.conf.json"
  mkdir -p "$(dirname "$SIGNING_CONFIG")"
  node -e 'const fs = require("node:fs"); const next = `${JSON.stringify({ bundle: { macOS: { signingIdentity: process.argv[2] } } }, null, 2)}\n`; let current; try { current = fs.readFileSync(process.argv[1], "utf8"); } catch {} if (current !== next) fs.writeFileSync(process.argv[1], next)' "$SIGNING_CONFIG" "$SIGN_ID"
  TAURI_CONFIG_ARGS=(--config "$SIGNING_CONFIG")
elif [[ "$MODE" == "dmg" ]]; then
  echo "A stable Apple Development or Developer ID signing identity is required to package a DMG." >&2
  exit 1
fi

TAURI_TARGET_ARGS=()
if [[ -n "$TAURI_TARGET" ]]; then
  TAURI_TARGET_ARGS=(--target "$TAURI_TARGET")
fi

RELEASE_INPUT_HASH="$(python3 "$SCRIPT_DIR/release-input-fingerprint.py" "$APP_DIR")"
if [[ "$MODE" == "app" && "${BOB_WORK_CLEAN_RELEASE:-0}" != "1" && -d "$RELEASE_APP" && -f "$RELEASE_STAMP" ]] \
  && [[ "$(cat "$RELEASE_STAMP")" == "$RELEASE_INPUT_HASH" ]]; then
  echo "Release inputs unchanged; reusing the certified application bundle."
  TAURI_TARGET="$TAURI_TARGET" INSTALL_APPS="${INSTALL_APPS:-0}" bash "$SCRIPT_DIR/ensure-dev-app.sh" release >/dev/null
  node "$SCRIPT_DIR/verify-release-bundle.mjs" "$RELEASE_APP"
  exit 0
fi

if [[ "$MODE" == "app" ]]; then
  # bash 3.2 + set -u rejects empty "${arr[@]}" — use ${arr[@]+"${arr[@]}"}
  pnpm exec tauri build --bundles app --features custom-protocol \
    ${TAURI_CONFIG_ARGS[@]+"${TAURI_CONFIG_ARGS[@]}"} \
    ${TAURI_TARGET_ARGS[@]+"${TAURI_TARGET_ARGS[@]}"}
else
  pnpm exec tauri build --features custom-protocol \
    ${TAURI_CONFIG_ARGS[@]+"${TAURI_CONFIG_ARGS[@]}"} \
    ${TAURI_TARGET_ARGS[@]+"${TAURI_TARGET_ARGS[@]}"}
fi

# Tauri's ad-hoc signature uses the executable cdhash as its designated
# requirement. That identity changes after every build, so macOS keeps showing
# Bob Work as enabled in Privacy & Security while AXIsProcessTrusted rejects the
# new executable. Re-sign every local Release with a stable Apple Development
# identity (or the stable local fallback used by development builds).
TAURI_TARGET="$TAURI_TARGET" INSTALL_APPS="${INSTALL_APPS:-0}" bash "$SCRIPT_DIR/ensure-dev-app.sh" release >/dev/null

node "$SCRIPT_DIR/verify-release-bundle.mjs" "$RELEASE_APP"
mkdir -p "$(dirname "$RELEASE_STAMP")"
python3 "$SCRIPT_DIR/release-input-fingerprint.py" "$APP_DIR" > "$RELEASE_STAMP"

if [[ -n "$TAURI_TARGET" ]]; then
  DMG_DIR="$TARGET_DIR/$TAURI_TARGET/release/bundle/dmg"
else
  DMG_DIR="$TARGET_DIR/release/bundle/dmg"
fi
if [[ "$MODE" == "dmg" ]]; then
  DMG="$(find "$DMG_DIR" -maxdepth 1 -name '*.dmg' -print 2>/dev/null | head -1 || true)"
  if [[ -n "$DMG" ]]; then
    echo "DMG: $DMG"
    lipo -archs "$RELEASE_APP/Contents/MacOS/bob-work" 2>/dev/null || true
  fi
fi
