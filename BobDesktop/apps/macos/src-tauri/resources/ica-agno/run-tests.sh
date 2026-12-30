#!/usr/bin/env bash
# Run the ICA Agno sidecar pytest suite.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

PYTHON="${ROOT}/.venv/bin/python3"
if [[ ! -x "$PYTHON" ]]; then
  echo "Creating Agno venv…"
  python3 -m venv .venv
  PYTHON="${ROOT}/.venv/bin/python3"
fi

"$PYTHON" -m pip install -q -r requirements.lock -r requirements-dev.txt
exec "$PYTHON" -m pytest "$@"
