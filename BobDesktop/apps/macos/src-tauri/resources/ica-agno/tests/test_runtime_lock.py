"""Runtime dependency and protocol version contract."""

from __future__ import annotations

from importlib.metadata import version
from pathlib import Path

from runtime import PROTOCOL_VERSION, RUNTIME_VERSION

ROOT = Path(__file__).resolve().parents[1]


def _pins(path: Path) -> dict[str, str]:
    pins: dict[str, str] = {}
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        assert "==" in line, f"Unpinned runtime dependency: {line}"
        name, pinned = line.split("==", 1)
        pins[name.lower()] = pinned
    return pins


def test_runtime_dependencies_are_exact_and_match_installed_core() -> None:
    direct = _pins(ROOT / "requirements.txt")
    locked = _pins(ROOT / "requirements.lock")
    assert direct.items() <= locked.items()
    assert version("agno") == locked["agno"]
    assert version("openai") == locked["openai"]


def test_runtime_and_protocol_have_explicit_versions() -> None:
    assert PROTOCOL_VERSION == "2"
    assert RUNTIME_VERSION == "2.0.0"
