#!/usr/bin/env bash
# Build a local Release « Bob Work.app » with a stable ad-hoc signature (no Apple
# Developer certificate) and replace /Applications/Bob Work.app.
#
# Unlike `release-build.sh`, this path intentionally skips Apple Development
# signing and the certified-release verifier (which rejects cdhash ad-hoc DRs).
# Use it for local smoke installs only — not for GHES updater / notarized ships.
#
# Usage (from apps/macos or via pnpm):
#   bash scripts/install-adhoc-release.sh
#   bash scripts/install-adhoc-release.sh --incremental
#   bash scripts/install-adhoc-release.sh --open
#   bash scripts/install-adhoc-release.sh --incremental --open
#
# Env:
#   TAURI_TARGET=universal-apple-darwin   # optional multi-arch
#   INSTALL_PATH=/Applications/Bob Work.app
#   SKIP_OPEN=1                          # ignore --open
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
# shellcheck source=app-identity.sh
source "$SCRIPT_DIR/app-identity.sh"

TAURI_DIR="$APP_DIR/src-tauri"
MANIFEST="$TAURI_DIR/Cargo.toml"
TARGET_DIR="${CARGO_TARGET_DIR:-$TAURI_DIR/target}"
DIST_DIR="$APP_DIR/dist"
TAURI_TARGET="${TAURI_TARGET:-}"
INSTALL_PATH="${INSTALL_PATH:-/Applications/$BOB_WORK_PROD_PRODUCT_NAME.app}"
EXECUTABLE="$BOB_WORK_PROD_EXECUTABLE"
IDENTIFIER="$BOB_WORK_PROD_IDENTIFIER"

INCREMENTAL=0
DO_OPEN=0
for arg in "$@"; do
  case "$arg" in
    --incremental|-i) INCREMENTAL=1 ;;
    --open|-o) DO_OPEN=1 ;;
    --help|-h)
      cat <<EOF
Build an unsigned (stable ad-hoc) Release and install it to:
  $INSTALL_PATH

Options:
  --incremental, -i   Skip cargo clean / dist wipe (faster local loop)
  --open, -o          Launch the installed app when done
  --help, -h          Show this help

Environment:
  TAURI_TARGET        e.g. universal-apple-darwin
  INSTALL_PATH        Override install destination
  CARGO_PROFILE_RELEASE_LTO / CODEGEN_UNITS / INCREMENTAL
                      Override the fast local Release defaults
EOF
      exit 0
      ;;
    *)
      echo "Unknown argument: $arg (try --help)" >&2
      exit 2
      ;;
  esac
done

if [[ -n "${VITE_BOB_WORK_E2E:-}" || -n "${TAURI_DEV_HOST:-}" ]]; then
  echo "Refusing an ad-hoc release build with development/E2E environment variables." >&2
  exit 1
fi

cd "$APP_DIR"
export BOB_WORK_FORCE_ADHOC=1
# Local smoke builds keep release optimizations and stripping, while thin LTO,
# parallel code generation and incremental objects make repeated install/test
# loops substantially faster. Certified builds still use Cargo.toml's full LTO
# profile through release-build.sh.
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-8}"
export CARGO_PROFILE_RELEASE_INCREMENTAL="${CARGO_PROFILE_RELEASE_INCREMENTAL:-true}"
# An empty APPLE_SIGNING_IDENTITY makes Tauri attempt `codesign --sign ""`
# and fail. Prefer unset so the local config's "-" ad-hoc identity wins.
unset APPLE_SIGNING_IDENTITY BOB_WORK_SIGN_IDENTITY

bash "$SCRIPT_DIR/rust-cache-guard.sh"

if [[ "$INCREMENTAL" != "1" ]]; then
  echo "▶  Cleaning Release outputs (ad-hoc local install)…"
  cargo clean --manifest-path "$MANIFEST" --release
  if [[ -d "$DIST_DIR" ]]; then
    find "$DIST_DIR" -mindepth 1 -delete
    rmdir "$DIST_DIR" 2>/dev/null || true
  fi
else
  echo "▶  Incremental ad-hoc Release (reusing cargo/vite caches)…"
fi
echo "▶  Local Release profile: LTO=$CARGO_PROFILE_RELEASE_LTO, codegen-units=$CARGO_PROFILE_RELEASE_CODEGEN_UNITS, incremental=$CARGO_PROFILE_RELEASE_INCREMENTAL"

SIGNING_CONFIG="$TARGET_DIR/release/tauri.local-signing.conf.json"
mkdir -p "$(dirname "$SIGNING_CONFIG")"
node -e 'const fs = require("node:fs"); fs.writeFileSync(process.argv[1], `${JSON.stringify({ bundle: { macOS: { signingIdentity: "-" } } }, null, 2)}\n`)' "$SIGNING_CONFIG"

TAURI_TARGET_ARGS=()
if [[ -n "$TAURI_TARGET" ]]; then
  TAURI_TARGET_ARGS=(--target "$TAURI_TARGET")
fi

echo "▶  Building Release .app (Tauri signingIdentity = ad-hoc \"-\")…"
pnpm exec tauri build --bundles app --features custom-protocol \
  --config "$SIGNING_CONFIG" \
  ${TAURI_TARGET_ARGS[@]+"${TAURI_TARGET_ARGS[@]}"}

if [[ -n "$TAURI_TARGET" ]]; then
  RELEASE_APP="$TARGET_DIR/$TAURI_TARGET/release/bundle/macos/$BOB_WORK_PROD_PRODUCT_NAME.app"
else
  RELEASE_APP="$TARGET_DIR/release/bundle/macos/$BOB_WORK_PROD_PRODUCT_NAME.app"
fi

if [[ ! -d "$RELEASE_APP" || ! -x "$RELEASE_APP/Contents/MacOS/$EXECUTABLE" ]]; then
  echo "Missing packaged application: $RELEASE_APP" >&2
  exit 1
fi

echo "▶  Re-signing with a stable ad-hoc designated requirement ($IDENTIFIER)…"
# ensure-dev-app applies identifier-based DR (not cdhash) so TCC grants survive rebuilds.
TAURI_TARGET="$TAURI_TARGET" BOB_WORK_FORCE_ADHOC=1 INSTALL_APPS=0 \
  bash "$SCRIPT_DIR/ensure-dev-app.sh" release >/dev/null

echo "▶  Stopping running copies…"
pkill -TERM -f "^${INSTALL_PATH}/Contents/MacOS/${EXECUTABLE}$" 2>/dev/null || true
pkill -TERM -f "^${RELEASE_APP}/Contents/MacOS/${EXECUTABLE}$" 2>/dev/null || true
# Give the process a moment to exit before ditto overwrites the bundle.
sleep 1

echo "▶  Installing → $INSTALL_PATH"
# Replace in place: remove destination first so leftover Mach-O / resources cannot linger.
rm -rf "$INSTALL_PATH"
ditto "$RELEASE_APP" "$INSTALL_PATH"
# Stamp so guard-applications-bundle.sh can detect a real Tauri install vs bare cargo.
printf '%s\n' "bob-work-tauri-bundle" "via=install-adhoc-release" "built=$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  > "$INSTALL_PATH/Contents/Resources/.bob-work-tauri-bundle"

# Sign again at the final path (Gatekeeper / TCC bind to the installed bundle).
ENTITLEMENTS="$TAURI_DIR/entitlements.plist"
DEV_REQUIREMENT="=designated => identifier \"$IDENTIFIER\""
if [[ -f "$ENTITLEMENTS" ]]; then
  codesign --force --deep --options runtime --entitlements "$ENTITLEMENTS" \
    --requirements "$DEV_REQUIREMENT" --sign - "$INSTALL_PATH"
else
  codesign --force --deep --options runtime \
    --requirements "$DEV_REQUIREMENT" --sign - "$INSTALL_PATH"
fi
xattr -cr "$INSTALL_PATH" 2>/dev/null || true

VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$INSTALL_PATH/Contents/Info.plist" 2>/dev/null || true)"
echo ""
echo "✓  Ad-hoc Release installed"
echo "   App     → $INSTALL_PATH"
echo "   Version → ${VERSION:-unknown}"
echo "   Identity→ ad-hoc ($IDENTIFIER)"
echo ""
echo "⚠  Not Apple-signed / not notarized. First launch may need right-click → Open."
echo "   Do not publish this build to GHES updater."

if [[ "$DO_OPEN" == "1" && "${SKIP_OPEN:-0}" != "1" ]]; then
  echo "▶  Opening $INSTALL_PATH"
  open -na "$INSTALL_PATH"
fi
