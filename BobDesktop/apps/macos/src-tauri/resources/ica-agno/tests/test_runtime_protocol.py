"""Process-level JSON-line protocol tests for runtime.py."""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
PYTHON = ROOT / ".venv" / "bin" / "python3"
RUNTIME = ROOT / "runtime.py"


def _python() -> str:
    if PYTHON.is_file():
        return str(PYTHON)
    return sys.executable


@pytest.fixture
def runtime_proc():
    env = os.environ.copy()
    env["PYTHONUNBUFFERED"] = "1"
    env["PYTHONPATH"] = str(ROOT)
    proc = subprocess.Popen(
        [_python(), str(RUNTIME)],
        cwd=str(ROOT),
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
        bufsize=1,
    )
    assert proc.stdout is not None and proc.stdin is not None
    try:
        yield proc
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=5)


@pytest.mark.protocol
def test_runtime_emits_ready_then_handles_cancel(runtime_proc) -> None:
    line = runtime_proc.stdout.readline()
    ready = json.loads(line)
    assert ready["op"] == "ready"
    assert ready["runtime"] == "agno"
    assert ready.get("version") == "2"
    assert ready.get("runtime_version") == "2.0.0"

    runtime_proc.stdin.write(json.dumps({"op": "cancel"}) + "\n")
    runtime_proc.stdin.flush()
    done_line = runtime_proc.stdout.readline()
    assert done_line.strip(), "runtime must emit done after cancel"
    done = json.loads(done_line)
    assert done["op"] == "done"
    assert done.get("cancelled") is True
    assert done.get("success") is False
    runtime_proc.wait(timeout=2)
    assert runtime_proc.poll() is not None


@pytest.mark.protocol
def test_runtime_rejects_invalid_json_with_error_op(runtime_proc) -> None:
    _ = json.loads(runtime_proc.stdout.readline())  # ready
    runtime_proc.stdin.write("not-json\n")
    runtime_proc.stdin.flush()
    err_line = runtime_proc.stdout.readline()
    payload = json.loads(err_line)
    assert payload["op"] == "error"
    assert "invalid json" in payload["message"].lower()


@pytest.mark.protocol
def test_runtime_unknown_op_logs(runtime_proc) -> None:
    _ = json.loads(runtime_proc.stdout.readline())
    runtime_proc.stdin.write(json.dumps({"op": "ping"}) + "\n")
    runtime_proc.stdin.flush()
    log_line = runtime_proc.stdout.readline()
    payload = json.loads(log_line)
    assert payload["op"] == "log"
    assert "unknown op" in payload["message"]
