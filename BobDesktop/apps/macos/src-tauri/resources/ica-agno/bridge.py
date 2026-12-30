"""JSON-line bridge between Agno tools and the Bob Work Rust harness."""

from __future__ import annotations

import json
import sys
import threading
import uuid
from typing import Any

from agno.tools.function import Function


class Bridge:
    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._pending: dict[str, threading.Event] = {}
        self._results: dict[str, dict[str, Any]] = {}
        self._tool_limits: dict[str, int] = {}
        self._tool_counts: dict[str, int] = {}
        self._out_lock = threading.Lock()

    def begin_run(self, tool_limits: dict[str, int] | None = None) -> None:
        """Reset bounded tool usage for a new top-level run."""
        with self._lock:
            self._tool_limits = {
                name: max(0, int(limit))
                for name, limit in (tool_limits or {}).items()
            }
            self._tool_counts = {}

    def emit(self, payload: dict[str, Any]) -> None:
        with self._out_lock:
            sys.stdout.write(json.dumps(payload, ensure_ascii=False) + "\n")
            sys.stdout.flush()

    def call_tool(self, name: str, arguments: dict[str, Any], timeout: float = 300) -> str:
        req_id = str(uuid.uuid4())
        event = threading.Event()
        with self._lock:
            used = self._tool_counts.get(name, 0)
            limit = self._tool_limits.get(name)
            if limit is not None and used >= limit:
                return (
                    f"ERROR: {name} budget exhausted after {limit} calls. "
                    "Stop calling this tool and finish from the evidence already collected."
                )
            self._tool_counts[name] = used + 1
            self._pending[req_id] = event
        self.emit(
            {
                "op": "tool_request",
                "id": req_id,
                "name": name,
                "arguments": arguments or {},
            }
        )
        if not event.wait(timeout=timeout):
            with self._lock:
                self._pending.pop(req_id, None)
            return "ERROR: tool bridge timed out"
        with self._lock:
            result = self._results.pop(req_id, {"result": "ERROR: missing tool result"})
            self._pending.pop(req_id, None)
        return str(result.get("result") or "")

    def resolve_tool(self, req_id: str, payload: dict[str, Any]) -> None:
        with self._lock:
            self._results[req_id] = payload
            event = self._pending.get(req_id)
        if event:
            event.set()


def make_tool(bridge: Bridge, name: str, description: str, parameters: dict[str, Any]) -> Function:
    def _entrypoint(**kwargs: Any) -> str:
        return bridge.call_tool(name, dict(kwargs))

    _entrypoint.__name__ = name
    _entrypoint.__doc__ = description
    return Function(
        name=name,
        description=description,
        parameters=parameters
        or {"type": "object", "properties": {}, "additionalProperties": True},
        entrypoint=_entrypoint,
        skip_entrypoint_processing=True,
    )
