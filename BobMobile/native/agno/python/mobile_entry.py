"""In-process mobile transport for the real Bob Work Agno runtime.

The desktop's runtime.py, agents_factory.py and bridge.py are bundled unchanged.
No subprocess, stdin pipe, desktop URL or replacement LLM agent loop is used.
Tool requests must be authorized and fulfilled by the native mobile harness.
"""
from __future__ import annotations

import json
import threading
import traceback
import uuid
from typing import Callable

from bridge import Bridge
from runtime import _run_agentic

_emit_callback: Callable[[str], None] | None = None
_session_lock = threading.Lock()
_active: EmbeddedBridge | None = None


class RunCancelled(BaseException):
    pass


class EmbeddedBridge(Bridge):
    def __init__(self, session_id: str):
        super().__init__()
        self.session_id = session_id
        self.cancelled = threading.Event()
        self.terminal = None

    def emit(self, payload):
        if self.cancelled.is_set():
            raise RunCancelled()
        if payload.get("op") == "done":
            self.terminal = payload
            return
        emit({**payload, "sessionId": self.session_id})

    def cancel(self):
        self.cancelled.set()
        # Wake every blocked tool call. Cancellation never exits the mobile app.
        with self._lock:
            for key, event in self._pending.items():
                self._results[key] = {"result": "ERROR: session cancelled"}
                event.set()

    def call_tool(self, name, arguments, timeout=120):
        if self.cancelled.is_set():
            raise RunCancelled()
        result = super().call_tool(name, arguments, timeout=timeout)
        if self.cancelled.is_set():
            raise RunCancelled()
        return result


def emit(payload):
    if _emit_callback is None:
        raise RuntimeError("Mobile event bridge has not been initialized")
    _emit_callback(json.dumps(payload, ensure_ascii=False))


def initialize(callback=None):
    global _emit_callback
    if callback is None:
        from _bob_native import emit as callback
    _emit_callback = callback
    import agno
    import platform
    emit({"op": "ready", "runtime": "agno", "version": "2", "runtime_version": "2.0.0",
          "transport": "embedded", "agnoVersion": agno.__version__,
          "pythonVersion": platform.python_version(), "platform": platform.system()})


def _worker(config, bridge):
    global _active
    try:
        # This is the same runner used on Desktop, with a native event transport.
        _run_agentic(config, bridge)
    except RunCancelled:
        bridge.terminal = {"op": "done", "success": False, "cancelled": True, "output": ""}
    except Exception:
        bridge.terminal = {"op": "error", "message": traceback.format_exc()}
    finally:
        with _session_lock:
            if _active is bridge:
                _active = None
        # Publish only after releasing the session slot. Event handlers can
        # immediately start the next run without racing worker cleanup.
        emit({**(bridge.terminal or {"op": "error", "message": "Agno returned without a terminal event"}), "sessionId": bridge.session_id})


def dispatch(raw):
    global _active
    message = json.loads(raw)
    if not isinstance(message, dict):
        raise ValueError("Expected an object")
    op = message.get("op")
    if op == "run":
        config = dict(message)
        # Mobile has no watchdog capable of killing a child process. Bound model
        # requests so cooperative cancellation reaches a finite timeout.
        import agents_factory
        if not getattr(agents_factory._model, "_mobile_bounded", False):
            original = agents_factory._model

            def bounded_model(cfg):
                model = original(cfg)
                model.client_params = {**(model.client_params or {}), "timeout": 60.0, "max_retries": 0}
                return model

            bounded_model._mobile_bounded = True
            agents_factory._model = bounded_model
        with _session_lock:
            if _active is not None:
                raise RuntimeError("An embedded run is still active; wait for its terminal event")
            bridge = EmbeddedBridge(str(message.get("sessionId") or uuid.uuid4()))
            _active = bridge
        threading.Thread(target=_worker, args=(config, bridge), daemon=True, name="bob-mobile-agno").start()
    elif op in {"tool_result", "cancel"}:
        with _session_lock:
            bridge = _active
        if bridge is None or message.get("sessionId") != bridge.session_id:
            raise ValueError("No matching active mobile session")
        if op == "cancel":
            bridge.cancel()
        else:
            bridge.resolve_tool(str(message.get("id") or ""), message)
    else:
        raise ValueError(f"Unsupported embedded operation: {op}")
