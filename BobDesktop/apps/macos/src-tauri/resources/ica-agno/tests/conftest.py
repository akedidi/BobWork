"""Shared fixtures for ICA Agno sidecar tests."""

from __future__ import annotations

import pytest

from bridge import Bridge


@pytest.fixture
def bridge() -> Bridge:
    return Bridge()


@pytest.fixture
def base_cfg() -> dict:
    return {
        "model": "gpt-4o",
        "api_url": "https://example.invalid/v1",
        "api_key": "test-key",
        "effort": "medium",
        "max_tokens": 2048,
        "instructions": "test",
        "subagents_enabled": True,
    }
