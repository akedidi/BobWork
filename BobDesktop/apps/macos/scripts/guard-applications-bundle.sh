#!/usr/bin/env bash
# Warn / refuse if /Applications/Bob Work.app looks like a bare cargo overwrite.
# Prefer install via: bash scripts/install-adhoc-release.sh --incremental --open
set -euo pipefail
APP="${1:-/Applications/Bob Work.app}"
EXECUTABLE="${BOB_WORK_PROD_EXECUTABLE:-bob-work}"
BIN="$APP/Contents/MacOS/$EXECUTABLE"
STAMP="$APP/Contents/Resources/.bob-work-tauri-bundle"

if [[ ! -d "$APP" ]]; then
  echo "No app at $APP" >&2
  exit 0
fi

if [[ ! -x "$BIN" ]]; then
  echo "Missing executable in $APP" >&2
  exit 1
fi

BIN_SIZE="$(stat -f%z "$BIN" 2>/dev/null || echo 0)"
ok=1
if [[ ! -f "$APP/Contents/Resources/icon.icns" ]]; then
  echo "WARNING: missing icon.icns in $APP" >&2
  ok=0
fi
if [[ "$BIN_SIZE" -lt 40000000 ]]; then
  echo "WARNING: $BIN is only ${BIN_SIZE} bytes — likely a bare cargo binary (white screen)." >&2
  ok=0
fi
if [[ ! -f "$STAMP" ]]; then
  echo "WARNING: missing $STAMP — app was not installed via ensure-dev-app / install-adhoc-release." >&2
  echo "If the UI is a white screen, reinstall with: bash scripts/install-adhoc-release.sh --incremental --open" >&2
  ok=0
fi

if [[ "$ok" -eq 1 ]]; then
  echo "OK: $APP looks like a Tauri-bundled install (${BIN_SIZE} bytes, stamp present)"
  exit 0
fi
exit 2
