"""Phase A characterization: document CURRENT Agno wiring gaps.

These tests lock behavior that AgentState migration must either preserve
or intentionally change (with matching Rust/Python updates).
"""

from __future__ import annotations

from agents_factory import build_runner
from bridge import Bridge


def test_characterization_max_turns_caps_orchestrator_iterations(
    bridge: Bridge, base_cfg: dict
) -> None:
    """The manager gets a bounded iteration budget from the Rust run payload."""
    cfg = {
        **base_cfg,
        "mode": "orchestrator",
        "max_turns": 100,
        "tool_names": ["read_file", "run_command"],
    }
    runner = build_runner(cfg, bridge)
    assert runner.__class__.__name__ == "Team"
    assert runner.max_iterations == 100


def test_characterization_agno_memory_and_compression_remain_off(
    bridge: Bridge, base_cfg: dict
) -> None:
    """Bob Work owns compaction; Agno memory APIs must stay disabled by default."""
    cfg = {
        **base_cfg,
        "mode": "orchestrator",
        "tool_names": ["read_file"],
    }
    runner = build_runner(cfg, bridge)
    assert getattr(runner, "enable_agentic_memory", None) is False
    assert getattr(runner, "enable_session_summaries", None) is False
    assert getattr(runner, "compress_tool_results", None) is False
    assert getattr(runner, "add_history_to_context", None) is False
    assert getattr(runner, "db", "missing") is None


def test_characterization_ollama_and_custom_urls_use_compatible_agno_openai_chat(
    bridge: Bridge, base_cfg: dict
) -> None:
    """Ollama and custom HTTPS endpoints are still Agno (OpenAIChat), not Bob Shell."""
    from agno.models.openai import OpenAIChat

    for api_url, model, reasoning_effort, token_parameter in (
        ("http://127.0.0.1:11434/v1", "llama3.2", None, "max_tokens"),
        ("https://models.example.com/v1", "gpt-5.4", "high", "max_completion_tokens"),
    ):
        cfg = {
            **base_cfg,
            "mode": "ask",
            "api_url": api_url,
            "effort": "high",
            "reasoning_effort": reasoning_effort,
            "token_parameter": token_parameter,
            "model": model,
            "tool_names": [],
        }
        runner = build_runner(cfg, bridge)
        assert runner.__class__.__name__ == "Agent"
        assert isinstance(runner.model, OpenAIChat)
        assert runner.model.base_url == api_url
        assert runner.model.reasoning_effort == reasoning_effort
        if token_parameter == "max_completion_tokens":
            assert runner.model.max_completion_tokens == cfg["max_tokens"]
            assert runner.model.max_tokens is None
        else:
            assert runner.model.max_tokens == cfg["max_tokens"]
            assert runner.model.max_completion_tokens is None
