"""Contract tests for Agno TOOL_SPECS (parity with Rust harness tools)."""

from __future__ import annotations

from agents_factory import TOOL_SPECS

CORE_TOOLS = {
    "read_file",
    "list_dir",
    "glob",
    "grep",
    "write_file",
    "edit_file",
    "run_command",
    "todo_write",
    "web_fetch",
    "list_mcp_tools",
    "use_mcp_tool",
    "list_skills",
    "load_skill",
}


def test_core_tools_are_registered() -> None:
    assert CORE_TOOLS.issubset(TOOL_SPECS.keys())


def test_todo_write_matches_execution_plan_contract() -> None:
    desc, params = TOOL_SPECS["todo_write"]
    assert "implementation plan" in desc.lower() or "Bob Shell" in desc
    assert "todos" in params["properties"]
    assert set(params["required"]) == {"todos"}
    item_props = params["properties"]["todos"]["items"]["properties"]
    assert {"id", "content", "status"}.issubset(item_props.keys())


def test_mcp_tool_schemas() -> None:
    _, list_params = TOOL_SPECS["list_mcp_tools"]
    assert "server" in list_params["properties"]
    _, use_params = TOOL_SPECS["use_mcp_tool"]
    assert set(use_params["required"]) == {"server", "tool"}


def test_skill_progressive_disclosure_schemas() -> None:
    desc, load_params = TOOL_SPECS["load_skill"]
    assert set(load_params["required"]) == {"slug"}
    assert "SKILL.md" in desc or "skill" in desc.lower()
    _, list_params = TOOL_SPECS["list_skills"]
    assert "query" in list_params["properties"]


def test_moves_control_schema_is_registered_for_the_real_runner():
    description, params = TOOL_SPECS["manage_moves"]
    assert "owner chat" in description
    assert {"remember", "watch_file", "launch", "pause", "approve"}.issubset(params["properties"]["action"]["enum"])
    assert params["required"] == ["action"]


def test_calculator_is_a_bounded_arithmetic_tool_not_a_shell():
    description, params = TOOL_SPECS["calculate"]
    assert "deterministically" in description
    assert params["required"] == ["expression"]
    assert params["properties"]["expression"]["maxLength"] == 512
    assert params["additionalProperties"] is False
