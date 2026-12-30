"""Unit tests for runtime event helpers (no LLM)."""

from __future__ import annotations

from types import SimpleNamespace

from runtime import (
    _accept_lifecycle_transition,
    _append_output,
    _authoritative_run_output,
    _coerce_text,
    _content_from_event,
    _event_kind,
    _is_member_event,
    _ensure_verifier_passed,
    _is_terminal_run_event,
    _runner_member_labels,
    _terminal_run_failure,
)


def test_runner_member_labels_include_nested_real_members() -> None:
    runner = SimpleNamespace(
        members=[
            SimpleNamespace(
                name="Research Team",
                members=[SimpleNamespace(name="Researcher"), SimpleNamespace(name="Synthesizer")],
            )
        ]
    )

    assert _runner_member_labels(runner) == {
        "research team",
        "researcher",
        "synthesizer",
    }


class _Named:
    def __init__(self, type_name: str, **attrs):
        self.__class__ = type(type_name, (), {})
        for key, value in attrs.items():
            setattr(self, key, value)


class _FakeBridge:
    def __init__(self) -> None:
        self.payloads: list[dict] = []

    def emit(self, payload: dict) -> None:
        self.payloads.append(payload)


class _FakeVerifier:
    name = "Verifier"

    def __init__(self, content: str = "Checks passed") -> None:
        self.content = content
        self.calls = 0

    def run(self, _prompt: str):
        self.calls += 1
        return SimpleNamespace(content=self.content)


def test_event_kind_classifies_thought_token_tool_and_subagent() -> None:
    assert _event_kind(SimpleNamespace()) == "step"
    assert _event_kind(SimpleNamespace(event="reasoning_content", content="x")) == "thought"
    assert _event_kind(SimpleNamespace(event="thinking_delta")) == "thought"
    assert _event_kind(SimpleNamespace(event="ToolCallStarted", tool="read_file")) == "tool_meta"
    assert _event_kind(SimpleNamespace(event="TeamMemberStarted", name="Researcher")) == "subagent"
    assert _event_kind(SimpleNamespace(event="RunContent", content="hi")) == "token"
    assert _event_kind(SimpleNamespace(event="TeamRunContent", content="hi")) == "token"
    assert _event_kind(SimpleNamespace(event="message_delta")) == "token"
    assert _event_kind(_Named("RunCompletedEvent", event="RunCompleted", content="full")) == "token"
    assert _event_kind(_Named("RunCompletedEvent", event="TeamRunCompleted", content="full")) == "token"
    assert _event_kind(_Named("RunOutput", content="full")) == "token"
    assert _event_kind(SimpleNamespace(event="TeamRunError", content="boom")) == "token"


def test_content_from_event_prefers_string_fields() -> None:
    assert _content_from_event(SimpleNamespace(content=" hello ")) == " hello "
    assert _content_from_event(SimpleNamespace(delta="chunk")) == "chunk"
    assert _content_from_event(SimpleNamespace(data={"content": "from-data"})) == "from-data"
    assert _content_from_event(SimpleNamespace(content="")) == ""
    assert _content_from_event(SimpleNamespace()) == ""
    # reasoning alone is not treated as assistant text
    assert _content_from_event(SimpleNamespace(reasoning_content="think")) == ""
    member = SimpleNamespace(content="From member")
    assert _content_from_event(SimpleNamespace(member_responses=[member])) == "From member"
    assert _content_from_event(SimpleNamespace(event="TeamRunError", error="nope")).startswith(
        "ERROR:"
    )


def test_coerce_text_flattens_openai_style_parts() -> None:
    assert _coerce_text([{"type": "text", "text": "Bonjour"}, {"type": "text", "text": " !"}]) == "Bonjour !"
    assert _coerce_text({"content": "nested"}) == "nested"


def test_append_output_avoids_duplicating_completed_snapshot() -> None:
    bridge = _FakeBridge()
    parts: list[str] = []
    _append_output(parts, "Hello", bridge)
    _append_output(parts, " there", bridge)
    _append_output(parts, "Hello there", bridge)  # completed snapshot
    assert "".join(parts) == "Hello there"
    assert len([p for p in bridge.payloads if p.get("kind") == "token"]) == 0


def test_terminal_output_replaces_a_divergent_preliminary_answer() -> None:
    bridge = _FakeBridge()
    parts: list[str] = []
    _append_output(parts, "Première réponse avec un mauvais chemin.", bridge)
    _append_output(
        parts,
        "Réponse finale avec le chemin corrigé.",
        bridge,
        terminal=True,
    )
    assert "".join(parts) == "Réponse finale avec le chemin corrigé."
    assert len([p for p in bridge.payloads if p.get("kind") == "token"]) == 1
    assert bridge.payloads[0]["chunk"] == "Réponse finale avec le chemin corrigé."


def test_authoritative_run_output_preserves_final_markdown_snapshot() -> None:
    expected = "## Actualités IA\n\n1. **AWS** publie un modèle — [source](https://example.com/a)."
    runner = SimpleNamespace(
        get_last_run_output=lambda: SimpleNamespace(content=expected)
    )

    assert _authoritative_run_output(runner) == expected


def test_read_only_team_prefers_synthesizer_member_snapshot() -> None:
    expected = "1. **AWS** publie un modèle — [source](https://example.com/a)."
    runner = SimpleNamespace(
        members=[SimpleNamespace(name="Researcher"), SimpleNamespace(name="Synthesizer")],
        get_last_run_output=lambda: SimpleNamespace(
            content="garbledmanageroutput",
            member_responses=[
                SimpleNamespace(agent_name="Researcher", content="raw evidence"),
                SimpleNamespace(agent_name="Synthesizer", content=expected),
            ],
        ),
    )

    assert _authoritative_run_output(runner) == expected


def test_owner_answer_uses_final_message_without_tool_narration_or_old_replies() -> None:
    last = SimpleNamespace(content="Je vais enregistrer. Mauvais champ. Note enregistrée.", messages=[
        SimpleNamespace(role="user", content="Retiens cette note."),
        SimpleNamespace(role="assistant", content="Je vais enregistrer.", tool_calls=[{}]),
        SimpleNamespace(role="tool", content='{"saved":true}'),
        SimpleNamespace(role="assistant", content="Note enregistrée.", tool_calls=None),
    ])
    runner = SimpleNamespace(get_last_run_output=lambda: last)
    assert _authoritative_run_output(runner, final_message_only=True) == "Note enregistrée."
    assert _authoritative_run_output(runner) == last.content
    last.messages = [SimpleNamespace(role="assistant", content="Ancienne réponse."), SimpleNamespace(role="user", content="Nouvelle demande.")]
    last.content = ""
    assert _authoritative_run_output(runner, final_message_only=True) == ""


def test_owner_run_keeps_only_the_post_tool_answer_without_a_stored_snapshot(monkeypatch) -> None:
    import runtime

    events = [
        SimpleNamespace(event="RunContent", content="Je vais retirer le suivi."),
        SimpleNamespace(event="ToolCallStarted", content=None),
        SimpleNamespace(event="ToolCallCompleted", content=None),
        SimpleNamespace(event="RunContent", content="Le suivi temporaire est retiré."),
        SimpleNamespace(event="RunCompleted", content="Je vais retirer le suivi.\n\nLe suivi temporaire est retiré."),
    ]
    runner = SimpleNamespace(run=lambda *a, **kw: iter(events))
    monkeypatch.setattr(runtime, "build_runner", lambda cfg, bridge: runner)
    emitted = []
    bridge = SimpleNamespace(begin_run=lambda budgets: None, emit=emitted.append)
    runtime._run_agentic({"moves_owner": True, "mode": "ask", "prompt": "Retire le suivi."}, bridge)
    assert emitted[-1]["op"] == "done"
    assert emitted[-1]["success"] is True
    assert emitted[-1]["output"] == "Le suivi temporaire est retiré."


def test_memory_repair_returns_a_short_confirmation_only_after_native_success(monkeypatch) -> None:
    import runtime

    cfg = {"moves_owner": True, "moves_control_repair": "remember", "language": "fr", "mode": "ask", "prompt": "Retiens cette note."}
    def run(*args, **kwargs):
        cfg["_moves_control_result"] = {"action": "remember", "result": {"saved": True, "id": "native-note"}}
        return iter([SimpleNamespace(event="RunCompleted", content="")])
    monkeypatch.setattr(runtime, "build_runner", lambda cfg, bridge: SimpleNamespace(run=run))
    emitted = []
    runtime._run_agentic(cfg, SimpleNamespace(begin_run=lambda budgets: None, emit=emitted.append))
    assert emitted[-1]["success"] is True
    assert emitted[-1]["output"] == "La note est enregistrée."


def test_single_ask_worker_saves_the_post_calculation_answer(monkeypatch) -> None:
    import runtime

    final = "Totaux : 500 EUR et 540 EUR. Écart : 40 EUR."
    last = SimpleNamespace(content="Je vais calculer.\\n"+final, messages=[
        SimpleNamespace(role="user", content="Comparer", tool_calls=None),
        SimpleNamespace(role="assistant", content="Je vais calculer.", tool_calls=[{}]),
        SimpleNamespace(role="tool", content="500, 540, 40", tool_calls=None),
        SimpleNamespace(role="assistant", content=final, tool_calls=None),
    ])
    events = [SimpleNamespace(event="RunContent", content="Je vais calculer."),
              SimpleNamespace(event="ToolCallCompleted", content=None),
              SimpleNamespace(event="RunContent", content=final),
              SimpleNamespace(event="RunCompleted", content=last.content)]
    runner = SimpleNamespace(run=lambda *a, **kw: iter(events), get_last_run_output=lambda:last)
    monkeypatch.setattr(runtime,"build_runner",lambda cfg,bridge:runner)
    emitted=[]
    runtime._run_agentic({"moves_owner":False,"mode":"ask","prompt":"Comparer"},
                         SimpleNamespace(begin_run=lambda budgets:None,emit=emitted.append))
    assert emitted[-1]["output"] == final


def test_career_lookup_caps_web_calls_without_expanding_a_lower_configured_limit(monkeypatch):
    import runtime
    budgets=[];emitted=[]
    runner=SimpleNamespace(run=lambda *a,**kw:iter([SimpleNamespace(event='RunCompleted',content='Aucune offre vérifiée.')]))
    monkeypatch.setattr(runtime,'build_runner',lambda cfg,bridge:runner)
    runtime._run_agentic({'mode':'ask','moves_owner':False,'prompt':'job_watch:criteria','tool_budgets':{'web_search':3}},
                         SimpleNamespace(begin_run=budgets.append,emit=emitted.append))
    assert budgets==[{'web_search':3,'web_fetch':8}]
    assert emitted[-1]['success'] is True


def test_only_top_level_completion_ends_the_stream() -> None:
    assert _is_terminal_run_event(_Named("RunCompletedEvent", event="RunCompleted"))
    assert _is_terminal_run_event(_Named("TeamRunCompletedEvent", event="TeamRunCompleted"))
    assert _is_terminal_run_event(_Named("TeamRunErrorEvent", event="TeamRunError"))
    assert not _is_terminal_run_event(
        _Named("TeamMemberCompletedEvent", event="TeamMemberCompleted")
    )
    assert not _is_terminal_run_event(SimpleNamespace(event="RunContent"))
    forwarded_member = SimpleNamespace(
        event="RunCompleted",
        parent_run_id="team-run",
        run_id="member-run",
        agent_id="verifier",
        agent_name="Verifier",
    )
    assert _is_member_event(forwarded_member)
    assert not _is_terminal_run_event(forwarded_member)


def test_repeated_real_member_runs_have_distinct_visible_lifecycles() -> None:
    active: set[str] = set()
    completed: set[str] = set()
    assert _accept_lifecycle_transition("Architect", "subagent_started", active, completed)
    assert not _accept_lifecycle_transition("architect", "subagent_started", active, completed)
    assert _accept_lifecycle_transition("Architect", "subagent_finished", active, completed)
    assert not _accept_lifecycle_transition("architect", "subagent_finished", active, completed)

    # A later task delegated to the same named member remains visible.
    assert _accept_lifecycle_transition("Architect", "subagent_started", active, completed)
    assert _accept_lifecycle_transition("Architect", "subagent_finished", active, completed)


def test_only_top_level_errors_fail_the_run() -> None:
    failure = _terminal_run_failure(
        SimpleNamespace(event="TeamRunError", error="provider quota exhausted")
    )
    assert "quota exhausted" in failure
    assert _terminal_run_failure(
        SimpleNamespace(event="TeamMemberError", error="member retry")
    ) == ""
    assert _terminal_run_failure(SimpleNamespace(event="TeamRunCompleted")) == ""
    assert "cancelled" in _terminal_run_failure(
        SimpleNamespace(event="TeamRunCancelled")
    ).lower()


def test_missing_verifier_is_run_before_success() -> None:
    bridge = _FakeBridge()
    verifier = _FakeVerifier()
    completed: set[str] = set()
    failure = _ensure_verifier_passed(
        {"require_verifier": True, "prompt": "Implement feature"},
        SimpleNamespace(members=[verifier]),
        "Implementation completed",
        bridge,
        completed,
    )
    assert failure == ""
    assert verifier.calls == 1
    assert "verifier" in completed
    assert [payload["kind"] for payload in bridge.payloads] == [
        "subagent_started",
        "subagent_finished",
    ]


def test_completed_verifier_is_not_run_twice() -> None:
    verifier = _FakeVerifier()
    failure = _ensure_verifier_passed(
        {"require_verifier": True},
        SimpleNamespace(members=[verifier]),
        "done",
        _FakeBridge(),
        {"verifier"},
    )
    assert failure == ""
    assert verifier.calls == 0
