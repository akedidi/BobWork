#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TEST_DIR="$(mktemp -d "${TMPDIR:-/tmp}/bob-watcher-native.XXXXXX")"
trap 'rm -rf "$TEST_DIR"' EXIT
xcrun clang -fobjc-arc -fblocks -framework AppKit -framework Foundation \
  "$SCRIPT_DIR/../src-tauri/native/watcher_events.m" \
  "$SCRIPT_DIR/../src-tauri/tests/native/watcher_events_test.m" -o "$TEST_DIR/wake-test"
"$TEST_DIR/wake-test"
