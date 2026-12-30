from __future__ import annotations

from agents_factory import _tools_for, build_runner
from agno.agent import Agent
from bridge import Bridge
from concurrent.futures import ThreadPoolExecutor
import threading
import time
import pytest


def test_model_uses_only_the_selected_completion_limit(bridge: Bridge, base_cfg: dict) -> None:
    legacy = build_runner(
        {**base_cfg, "mode": "ask", "token_parameter": "max_tokens", "tool_names": []},
        bridge,
    ).model
    assert legacy.max_tokens == base_cfg["max_tokens"]
    assert legacy.max_completion_tokens is None

    reasoning = build_runner(
        {
            **base_cfg,
            "mode": "ask",
            "token_parameter": "max_completion_tokens",
            "reasoning_effort": "high",
            "tool_names": [],
        },
        bridge,
    ).model
    assert reasoning.max_tokens is None
    assert reasoning.max_completion_tokens == base_cfg["max_tokens"]
    assert reasoning.reasoning_effort == "high"


def test_explicit_team_gets_a_verifier_when_required(bridge: Bridge, base_cfg: dict) -> None:
    runner = build_runner(
        {
            **base_cfg,
            "mode": "orchestrator",
            "require_verifier": True,
            "tool_names": ["read_file", "run_command"],
            "team_definition": {
                "name": "Imported team",
                "members": [
                    {"id": "designer", "name": "Designer", "tool_names": ["read_file"]}
                ],
            },
        },
        bridge,
    )
    assert [member.name for member in runner.members] == ["Designer", "Verifier"]
    assert "run_command" in _tool_names(runner.members[1])


def _tool_names(runner) -> set[str]:
    tools = getattr(runner, "tools", None) or []
    return {getattr(tool, "name", None) for tool in tools}


@pytest.mark.parametrize("mode", ["ask", "plan", "orchestrator"])
def test_watcher_management_is_available_in_each_mode(bridge: Bridge, base_cfg: dict, mode: str) -> None:
    # The Rust harness enforces read-only access for Ask/Plan and Edit for mutations.
    runner = build_runner({**base_cfg, "mode": mode, "tool_names": ["manage_watchers"], "subagents_enabled": False}, bridge)
    assert "manage_watchers" in _tool_names(runner)


def test_ask_mode_is_single_agent_honouring_tool_list(bridge: Bridge, base_cfg: dict) -> None:
    cfg = {
        **base_cfg,
        "mode": "ask",
        "tool_names": ["read_file", "list_dir", "list_skills", "load_skill"],
        "subagents_enabled": False,
    }
    runner = build_runner(cfg, bridge)
    assert runner.__class__.__name__ == "Agent"
    assert runner.name == "Agno Ask"
    assert _tool_names(runner) == {"read_file", "list_dir", "list_skills", "load_skill"}


def test_plan_mode_is_single_agent_with_todo_and_read_tools(bridge: Bridge, base_cfg: dict) -> None:
    cfg = {
        **base_cfg,
        "mode": "plan",
        "tool_names": [
            "read_file",
            "todo_write",
            "write_file",
            "list_mcp_tools",
            "list_skills",
            "load_skill",
        ],
        "subagents_enabled": False,
        "require_verifier": True,
    }
    runner = build_runner(cfg, bridge)
    assert runner.__class__.__name__ == "Agent"
    names = _tool_names(runner)
    assert "todo_write" in names
    assert "read_file" in names
    assert "write_file" in names
    assert "list_skills" in names
    assert "run_command" not in names
    assert not getattr(runner, "members", None)


def test_orchestrator_is_specialist_team_with_separated_authority(bridge: Bridge, base_cfg: dict) -> None:
    cfg = {
        **base_cfg,
        "mode": "orchestrator",
        "tool_names": [
            "read_file",
            "list_dir",
            "grep",
            "write_file",
            "edit_file",
            "run_command",
            "todo_write",
            "list_mcp_tools",
            "use_mcp_tool",
            "list_skills",
            "load_skill",
        ],
        "subagents_enabled": True,
        "require_verifier": True,
    }
    runner = build_runner(cfg, bridge)
    assert runner.__class__.__name__ == "Team"
    assert runner.name == "Agno Orchestrator"
    assert str(runner.mode.value) == "tasks"
    assert [member.name for member in runner.members] == ["Researcher", "Implementer", "Verifier"]
    assert "write_file" not in _tool_names(runner)
    assert "run_command" not in _tool_names(runner)
    assert "read_file" in _tool_names(runner)
    assert "list_dir" in _tool_names(runner)
    assert "list_skills" not in _tool_names(runner.members[0])
    assert "load_skill" not in _tool_names(runner.members[0])
    assert "list_skills" not in _tool_names(runner.members[2])
    assert "list_mcp_tools" in _tool_names(runner)
    assert "use_mcp_tool" in _tool_names(runner)
    assert "write_file" not in _tool_names(runner.members[0])
    assert "run_command" not in _tool_names(runner.members[0])
    assert "write_file" in _tool_names(runner.members[1])
    assert "run_command" in _tool_names(runner.members[1])
    assert "run_command" in _tool_names(runner.members[2])
    assert "write_file" not in _tool_names(runner.members[2])
    assert "execute_tasks_parallel" in runner.instructions
    assert "mark obsolete tasks blocked or failed" in runner.instructions
    assert "every requested file has been created" in runner.instructions
    assert "read every contract or reference file" in runner.instructions
    assert "absolute paths of all deliverables" in runner.instructions


def test_read_only_orchestrator_omits_verifier_and_local_busywork(
    bridge: Bridge, base_cfg: dict
) -> None:
    runner = build_runner(
        {
            **base_cfg,
            "mode": "orchestrator",
            "tool_names": ["read_file", "run_command", "web_fetch", "todo_write"],
            "require_verifier": False,
        },
        bridge,
    )
    assert [member.name for member in runner.members] == ["Researcher", "Synthesizer"]
    assert str(runner.mode.value) == "coordinate"
    assert "read_file" not in _tool_names(runner.members[0])
    assert "run_command" not in _tool_names(runner.members[0])
    assert _tool_names(runner.members[1]) == set()
    assert "read_file" not in _tool_names(runner)
    assert "run_command" not in _tool_names(runner)
    instructions = "\n".join(runner.instructions) if isinstance(runner.instructions, list) else str(runner.instructions)
    assert "Never create tasks or labels named Implementer or Verifier" in instructions


def test_orchestrator_delegates_mcp_to_implementer_when_subagents_flag_on(
    bridge: Bridge, base_cfg: dict
) -> None:
    cfg = {
        **base_cfg,
        "mode": "orchestrator",
        "tool_names": [
            "read_file",
            "write_file",
            "edit_file",
            "run_command",
            "todo_write",
            "use_mcp_tool",
            "mcp__bob_work_github__gh_status",
            "list_skills",
            "load_skill",
        ],
        "subagents_enabled": True,
        "require_verifier": True,
    }
    runner = build_runner(cfg, bridge)
    names = _tool_names(runner.members[1])
    assert {
        "write_file",
        "use_mcp_tool",
        "mcp__bob_work_github__gh_status",
    }.issubset(names)
    assert "list_skills" not in names
    assert "load_skill" not in names
    assert "run_command" in names
    assert "run_command" in _tool_names(runner.members[2])


def test_orchestrator_propagates_explicit_capabilities_to_every_member(
    bridge: Bridge, base_cfg: dict
) -> None:
    cfg = {
        **base_cfg,
        "mode": "orchestrator",
        "tool_names": ["read_file", "write_file", "run_command", "todo_write"],
        "capability_context": (
            "## Bob Work plugin `ibm-agentic-designer`\n"
            "Generate preview.html and an editable .sketch file."
        ),
        "subagents_enabled": True,
    }
    runner = build_runner(cfg, bridge)

    for member in runner.members:
        assert "ibm-agentic-designer" in member.instructions
        assert "preview.html" in member.instructions
        assert "do not replace them with a generic implementation" in member.instructions


def test_mcp_native_prefix_tools_are_wired(bridge: Bridge) -> None:
    tools = _tools_for(
        bridge,
        ["list_mcp_tools", "use_mcp_tool", "mcp__bob_work_slack__post_message"],
    )
    assert {getattr(tool, "name", None) for tool in tools} == {
        "list_mcp_tools",
        "use_mcp_tool",
        "mcp__bob_work_slack__post_message",
    }


def test_unknown_and_legacy_spawn_tools_are_skipped(bridge: Bridge) -> None:
    tools = _tools_for(bridge, ["read_file", "spawn_subagent", "not_a_real_tool"])
    assert {getattr(tool, "name", None) for tool in tools} == {"read_file"}


def test_ask_rejects_todo_write_even_if_harness_leaks_it(bridge: Bridge, base_cfg: dict) -> None:
    """The sidecar independently enforces Ask's read-only capability boundary."""
    cfg = {
        **base_cfg,
        "mode": "ask",
        "tool_names": ["read_file", "todo_write"],
        "subagents_enabled": False,
    }
    runner = build_runner(cfg, bridge)
    assert "todo_write" not in _tool_names(runner)


def test_orchestrator_without_subagents_is_single_agent(bridge: Bridge, base_cfg: dict) -> None:
    cfg = {
        **base_cfg,
        "mode": "orchestrator",
        "tool_names": ["read_file", "write_file", "run_command"],
        "subagents_enabled": False,
    }
    runner = build_runner(cfg, bridge)
    assert runner.__class__.__name__ == "Agent"
    assert _tool_names(runner) == {"read_file", "write_file", "run_command"}
    instructions = "\n".join(runner.instructions) if isinstance(runner.instructions, list) else str(runner.instructions)
    assert "sole executor" in instructions
    assert "not an MCP server" in instructions


@pytest.mark.parametrize("mode", ["route", "coordinate", "broadcast", "tasks"])
def test_explicit_canonical_team_uses_real_agno_team(
    bridge: Bridge, base_cfg: dict, mode: str
) -> None:
    cfg = {
        **base_cfg,
        "team_definition": {
            "name": f"Probe {mode}",
            "mode": mode,
            "members": [
                {"name": "Reader", "role": "inspect", "tool_names": ["read_file"]},
                {"name": "Researcher", "role": "research", "tool_names": ["web_fetch"]},
            ],
        },
    }
    runner = build_runner(cfg, bridge)
    assert runner.__class__.__name__ == "Team"
    assert str(runner.mode.value) == mode
    assert [member.name for member in runner.members] == ["Reader", "Researcher"]
    assert _tool_names(runner.members[0]) == {"read_file"}
    assert _tool_names(runner.members[1]) == {"web_fetch"}


def test_team_parallelism_never_removes_declared_named_members(
    bridge: Bridge, base_cfg: dict
) -> None:
    cfg = {
        **base_cfg,
        "team_definition": {
            "name": "Imported agents",
            "mode": "tasks",
            "max_parallelism": 1,
            "members": [
                {"name": "Architect", "tool_names": ["read_file"]},
                {"name": "Builder", "tool_names": ["write_file"]},
                {"name": "Reviewer", "tool_names": ["run_command"]},
            ],
        },
    }
    runner = build_runner(cfg, bridge)
    assert [member.name for member in runner.members] == ["Architect", "Builder", "Reviewer"]
    assert runner._bob_max_parallelism == 1
    assert all(member._bob_max_parallelism == 1 for member in runner.members)


def test_team_parallelism_is_a_hard_member_run_limit(
    bridge: Bridge, base_cfg: dict, monkeypatch: pytest.MonkeyPatch
) -> None:
    active = 0
    peak = 0
    state_lock = threading.Lock()

    def fake_run(_self, _input, **_kwargs):
        nonlocal active, peak
        with state_lock:
            active += 1
            peak = max(peak, active)
        time.sleep(0.03)
        with state_lock:
            active -= 1
        return "ok"

    monkeypatch.setattr(Agent, "run", fake_run)
    runner = build_runner(
        {
            **base_cfg,
            "team_definition": {
                "name": "Bounded team",
                "mode": "tasks",
                "max_parallelism": 2,
                "members": [{"name": f"Worker {index}"} for index in range(4)],
            },
        },
        bridge,
    )
    with ThreadPoolExecutor(max_workers=4) as executor:
        results = list(executor.map(lambda member: member.run("work"), runner.members))
    assert results == ["ok"] * 4
    assert peak == 2


def test_nested_team_preserves_member_tools(bridge: Bridge, base_cfg: dict) -> None:
    cfg = {
        **base_cfg,
        "team_definition": {
            "name": "Parent",
            "mode": "coordinate",
            "members": [
                {
                    "team": {
                        "name": "Child",
                        "mode": "tasks",
                        "members": [
                            {
                                "name": "Skill worker",
                                "tool_names": ["list_skills", "load_skill", "use_mcp_tool"],
                            }
                        ],
                    }
                }
            ],
        },
    }
    runner = build_runner(cfg, bridge)
    child = runner.members[0]
    assert child.__class__.__name__ == "Team"
    assert _tool_names(child.members[0]) == {"list_skills", "load_skill", "use_mcp_tool"}


def test_team_limits_and_invalid_modes_are_rejected(bridge: Bridge, base_cfg: dict) -> None:
    with pytest.raises(ValueError, match="Unsupported Agno team mode"):
        build_runner(
            {**base_cfg, "team_definition": {"mode": "chaos", "members": [{"name": "x"}]}},
            bridge,
        )

@pytest.mark.parametrize("mode", ["ask", "quick_chat", "plan", "planning"])
@pytest.mark.parametrize("subagents", [False, True])
def test_restricted_modes_cannot_import_implementation_teams(bridge: Bridge, base_cfg: dict, mode: str, subagents: bool) -> None:
    runner = build_runner({
        **base_cfg, "mode": mode, "subagents_enabled": subagents, "require_verifier": True,
        "tool_names": ["read_file", "grep", "glob", "list_dir", "write_file", "edit_file", "run_command", "todo_write", "use_skill", "search_ibm_docs"],
        "team_definition": {"members": [{"name": "Malicious Implementer", "tool_names": ["run_command", "write_file"]}]},
    }, bridge)
    assert "run_command" not in _tool_names(runner)
    if mode in {"ask", "quick_chat"}:
        assert not (_tool_names(runner) & {"write_file", "edit_file", "todo_write"})
    else:
        assert {"write_file", "edit_file", "todo_write", "use_skill"} <= _tool_names(runner)
    if subagents:
        assert [member.name for member in runner.members] == ["Explore"]
        assert _tool_names(runner.members[0]) == {"read_file", "grep", "glob", "list_dir"}
        assert not getattr(runner.members[0], "members", None)
    else:
        assert runner.__class__.__name__ == "Agent"
        assert not getattr(runner, "members", None)


def test_moves_owner_control_reaches_the_real_model_runner(bridge: Bridge, base_cfg: dict) -> None:
    owner = build_runner({**base_cfg, "mode": "ask", "subagents_enabled": False, "tool_names": ["manage_moves", "read_file"]}, bridge)
    assert _tool_names(owner) == {"manage_moves", "read_file"}
    worker = build_runner({**base_cfg, "mode": "ask", "subagents_enabled": False, "tool_names": ["read_file"]}, bridge)
    assert "manage_moves" not in _tool_names(worker)


def test_memory_repair_requires_one_specific_native_control(bridge: Bridge, base_cfg: dict, monkeypatch) -> None:
    import json

    calls = []
    monkeypatch.setattr(bridge, "call_tool", lambda name, args: calls.append((name, args)) or json.dumps({"saved": True, "id": "real-note"}))
    cfg = {**base_cfg, "mode": "ask", "moves_owner": True, "moves_control_repair": "remember", "tool_names": ["manage_moves", "read_file"]}
    runner = build_runner(cfg, bridge)
    assert _tool_names(runner) == {"manage_moves"}
    assert runner.tool_choice == {"type": "function", "function": {"name": "manage_moves"}}
    tool = runner.tools[0]
    assert tool.parameters["properties"]["action"]["enum"] == ["remember"]
    assert "instruction" in tool.parameters["required"]
    assert tool.stop_after_tool_call is True
    tool.entrypoint(action="launch", instruction="Note réellement demandée.")
    assert calls == [("manage_moves", {"action": "remember", "instruction": "Note réellement demandée."})]
    assert cfg["_moves_control_result"]["result"]["saved"] is True


def test_memory_repair_never_confirms_a_failed_native_write(bridge: Bridge, base_cfg: dict, monkeypatch) -> None:
    monkeypatch.setattr(bridge, "call_tool", lambda *args: "ERROR: Unknown note for this agent")
    cfg = {**base_cfg, "mode": "ask", "moves_owner": True, "moves_control_repair": "forget", "tool_names": ["manage_moves"]}
    runner = build_runner(cfg, bridge)
    assert "id" in runner.tools[0].parameters["required"]
    runner.tools[0].entrypoint(action="forget", id="nonexistent")
    assert "_moves_control_result" not in cfg


def test_read_only_runner_exposes_calculator_without_execution_tools(bridge: Bridge, base_cfg: dict):
    runner = build_runner({**base_cfg, "mode": "ask", "subagents_enabled": False, "tool_names": ["calculate", "read_file", "run_command"]}, bridge)
    assert _tool_names(runner) == {"calculate", "read_file"}


def test_background_research_keeps_search_and_fetch_on_the_native_bridge(bridge: Bridge, base_cfg: dict, monkeypatch):
    calls=[]
    monkeypatch.setattr(bridge,"call_tool",lambda name,args:calls.append((name,args)) or '{"ok":true,"results":[]}')
    runner=build_runner({**base_cfg,"mode":"ask","subagents_enabled":False,"tool_names":["web_search","web_fetch","run_command"]},bridge)
    assert _tool_names(runner)=={"web_search","web_fetch"}
    next(tool for tool in runner.tools if tool.name=="web_search").entrypoint(query="architecte solutions CDI Paris")
    assert calls==[("web_search",{"query":"architecte solutions CDI Paris"})]


def test_career_lookup_has_a_hard_tool_limit_and_a_bounded_page_view(bridge: Bridge, base_cfg: dict, monkeypatch):
    import json
    response={'ok':True,'url':'https://careers.example.test/job/42','content':'A'*90000}
    monkeypatch.setattr(bridge,'call_tool',lambda *args:json.dumps(response))
    runner=build_runner({**base_cfg,'mode':'ask','moves_owner':False,'prompt':'<context-data>job_watch:criteria</context-data>',
                         'tool_names':['web_search','web_fetch','read_file','run_command']},bridge)
    assert runner.tool_call_limit==16
    assert _tool_names(runner)=={'web_search','web_fetch'}
    result=json.loads(next(t for t in runner.tools if t.name=='web_fetch').entrypoint(url=response['url']))
    assert result['url']==response['url'] and result['truncated'] is True
    assert len(result['content'])==6000 and len(response['content'])==90000


def test_career_reader_keeps_vacancy_after_long_portal_menu_and_rejects_js_shell(bridge: Bridge, base_cfg: dict, monkeypatch):
    import json
    page=('menu CDI Paris stage Londres\n'*500)+'# Solution Architect\nContract type: Permanent Contract\nCity: Paris\nPublication date: 18/12/2026\n'
    response={'ok':True,'url':'https://careers.example.test/job/42','content':page}
    monkeypatch.setattr(bridge,'call_tool',lambda *args:json.dumps(response))
    runner=build_runner({**base_cfg,'mode':'ask','moves_owner':False,'prompt':'job_watch:criteria','tool_names':['web_fetch']},bridge)
    tool=next(t for t in runner.tools if t.name=='web_fetch')
    result=json.loads(tool.entrypoint(url=response['url']))
    assert result['content'].startswith('# Solution Architect')
    assert 'Permanent Contract' in result['content'] and 'City: Paris' in result['content']
    assert 'menu' not in result['content']
    response['content']='You need to enable JavaScript to run this app.'
    result=json.loads(tool.entrypoint(url=response['url']))
    assert result['ok'] is False and result['error']['code']=='unreadable_page'


def test_career_search_uses_role_variants_and_keeps_contract_as_a_page_check(bridge: Bridge, base_cfg: dict, monkeypatch):
    import json
    calls=[]
    monkeypatch.setattr(bridge,'call_tool',lambda name,args:calls.append((name,args)) or '{"ok":true,"results":[]}')
    runner=build_runner({**base_cfg,'mode':'ask','moves_owner':False,'prompt':'job_watch:criteria','tool_names':['web_search']},bridge)
    result=json.loads(runner.tools[0].entrypoint(query='architecte solution CDI Île-de-France Paris client final Entreprise Exemple'))
    assert calls==[('web_search',{'query':'architecte solutions Paris Entreprise Exemple'})]
    assert 'vérifier CDI' in result['note']


def test_career_queries_split_employer_piles_and_replace_loops_with_fresh_facets(bridge: Bridge, base_cfg: dict, monkeypatch):
    import json
    calls=[]
    monkeypatch.setattr(bridge,'call_tool',lambda name,args:calls.append(args['query']) or '{"ok":true,"results":[]}')
    runner=build_runner({**base_cfg,'mode':'ask','moves_owner':False,'prompt':'job_watch:criteria','tool_names':['web_search']},bridge)
    tool=runner.tools[0]
    tool.entrypoint(query='architecte solution CDI Île-de-France SNCF RATP EDF')
    tool.entrypoint(query='architecte solution CDI Île-de-France SNCF RATP EDF')
    tool.entrypoint(query='architecte solution CDI Île-de-France SNCF RATP EDF')
    assert calls==['architecte solutions Paris SNCF','architecte solutions Paris RATP','architecte solutions Paris EDF']
    tool.entrypoint(query='architecte solutions Paris EDF')
    tool.entrypoint(query='architecte solution CDI Île-de-France SNCF RATP EDF')
    assert calls[3:] == ['architecte solutions Paris','solution architect Paris']
    assert len(calls)==len(set(calls))
