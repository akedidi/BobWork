"""Bridge JSON-line protocol unit tests."""

from __future__ import annotations

import threading

from bridge import Bridge, make_tool


def test_make_tool_exposes_name_and_entrypoint(bridge: Bridge) -> None:
    tool = make_tool(
        bridge,
        "read_file",
        "Read a file",
        {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]},
    )
    assert tool.name == "read_file"
    assert callable(tool.entrypoint)


def test_bridge_resolves_todo_write_like_harness(bridge: Bridge) -> None:
    captured: list[dict] = []

    def fake_emit(payload: dict) -> None:
        captured.append(payload)
        if payload.get("op") == "tool_request":
            assert payload["name"] == "todo_write"
            assert "todos" in payload["arguments"]
            bridge.resolve_tool(
                payload["id"],
                {
                    "ok": True,
                    "result": "Todos:\n- [-] Inspect (in_progress)\n- [ ] Draft (pending)",
                },
            )

    bridge.emit = fake_emit  # type: ignore[method-assign]
    result = bridge.call_tool(
        "todo_write",
        {
            "todos": [
                {"id": "1", "content": "Inspect", "status": "in_progress"},
                {"id": "2", "content": "Draft", "status": "pending"},
            ]
        },
    )
    assert "Inspect" in result
    assert captured[0]["op"] == "tool_request"
    assert captured[0]["id"]


def test_bridge_resolves_mcp_and_skill_tools(bridge: Bridge) -> None:
    def fake_emit(payload: dict) -> None:
        if payload.get("op") != "tool_request":
            return
        name = payload["name"]
        if name == "use_mcp_tool":
            bridge.resolve_tool(payload["id"], {"result": '{"ok":true}'})
        elif name == "load_skill":
            bridge.resolve_tool(
                payload["id"],
                {"result": "## Skill `planning`\nRoot: /tmp\n\n# Plan\n"},
            )
        else:
            bridge.resolve_tool(payload["id"], {"result": "ERROR: unexpected"})

    bridge.emit = fake_emit  # type: ignore[method-assign]
    assert (
        bridge.call_tool(
            "use_mcp_tool",
            {"server": "bob-work-github", "tool": "gh_status", "arguments": {}},
        )
        == '{"ok":true}'
    )
    loaded = bridge.call_tool("load_skill", {"slug": "planning"})
    assert "Skill `planning`" in loaded


def test_make_tool_entrypoint_forwards_kwargs_to_bridge(bridge: Bridge) -> None:
    seen: dict = {}

    def fake_emit(payload: dict) -> None:
        if payload.get("op") == "tool_request":
            seen["payload"] = payload
            bridge.resolve_tool(payload["id"], {"result": "ok-path"})

    bridge.emit = fake_emit  # type: ignore[method-assign]
    tool = make_tool(
        bridge,
        "read_file",
        "Read",
        {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]},
    )
    assert tool.entrypoint(path="README.md") == "ok-path"
    assert seen["payload"]["arguments"] == {"path": "README.md"}


def test_bridge_times_out_when_harness_never_answers(bridge: Bridge) -> None:
    bridge.emit = lambda _payload: None  # type: ignore[method-assign]
    assert bridge.call_tool("read_file", {"path": "x"}, timeout=0.05) == "ERROR: tool bridge timed out"


def test_bridge_resolve_wakes_waiting_caller(bridge: Bridge) -> None:
    results: list[str] = []

    def worker() -> None:
        results.append(bridge.call_tool("list_dir", {"path": "."}, timeout=2))

    thread = threading.Thread(target=worker)
    thread.start()
    # Wait until the pending request is registered.
    for _ in range(50):
        with bridge._lock:
            pending = list(bridge._pending.keys())
        if pending:
            bridge.resolve_tool(pending[0], {"result": ".\nsrc\n"})
            break
        thread.join(0.01)
    thread.join(timeout=2)
    assert results == [".\nsrc\n"]


def test_bridge_enforces_and_resets_per_run_tool_limits(bridge: Bridge) -> None:
    emitted: list[dict] = []

    def fake_emit(payload: dict) -> None:
        emitted.append(payload)
        if payload.get("op") == "tool_request":
            bridge.resolve_tool(payload["id"], {"result": "ok"})

    bridge.emit = fake_emit  # type: ignore[method-assign]
    bridge.begin_run({"web_fetch": 1})
    assert bridge.call_tool("web_fetch", {"url": "https://example.com"}) == "ok"
    exhausted = bridge.call_tool("web_fetch", {"url": "https://example.org"})
    assert "budget exhausted after 1 calls" in exhausted
    assert len(emitted) == 1

    bridge.begin_run({"web_fetch": 1})
    assert bridge.call_tool("web_fetch", {"url": "https://example.net"}) == "ok"
    assert len(emitted) == 2
