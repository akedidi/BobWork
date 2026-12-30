#!/usr/bin/env python3
"""Bob Work ICA Agno runtime — stdin/stdout JSON-line protocol."""

from __future__ import annotations

import json
import sys
import threading
import traceback
from typing import Any

from agents_factory import build_runner
from bridge import Bridge

PROTOCOL_VERSION = "2"
RUNTIME_VERSION = "2.0.0"


def _emit(bridge: Bridge, payload: dict[str, Any]) -> None:
    bridge.emit(payload)


def _coerce_text(value: Any) -> str:
    if value is None:
        return ""
    if isinstance(value, str):
        return value
    if isinstance(value, list):
        parts: list[str] = []
        for item in value:
            if isinstance(item, str) and item:
                parts.append(item)
            elif isinstance(item, dict):
                chunk = item.get("text") or item.get("content") or item.get("delta")
                coerced = _coerce_text(chunk)
                if coerced:
                    parts.append(coerced)
            else:
                coerced = _coerce_text(
                    getattr(item, "text", None) or getattr(item, "content", None)
                )
                if coerced:
                    parts.append(coerced)
        return "".join(parts)
    if isinstance(value, dict):
        return _coerce_text(value.get("text") or value.get("content") or value.get("delta"))
    return str(value)


def _content_from_event(event: Any) -> str:
    for attr in ("content", "delta", "reasoning_content", "thinking"):
        value = getattr(event, attr, None)
        text = _coerce_text(value)
        if text.strip():
            # reasoning_content alone is thought, not final answer — skip here unless
            # it is the only non-empty field handled by the caller via kind=thought.
            if attr == "reasoning_content" or attr == "thinking":
                continue
            return text
    data = getattr(event, "data", None)
    if isinstance(data, dict):
        for key in ("content", "delta", "text"):
            text = _coerce_text(data.get(key))
            if text.strip():
                return text
    # TeamRunCompleted may stash member answers without a top-level content string.
    members = getattr(event, "member_responses", None) or []
    parts: list[str] = []
    for member in members:
        text = _coerce_text(getattr(member, "content", None))
        if text.strip():
            parts.append(text.strip())
    if parts:
        return "\n\n".join(parts)
    # RunError / TeamRunError
    for attr in ("error", "error_type", "reason"):
        text = _coerce_text(getattr(event, attr, None))
        if text.strip():
            return f"ERROR: {text.strip()}"
    return ""


def _thought_from_event(event: Any) -> str:
    for attr in ("reasoning_content", "thinking"):
        text = _coerce_text(getattr(event, attr, None))
        if text.strip():
            return text
    return ""


def _event_kind(event: Any) -> str:
    name = type(event).__name__.lower()
    event_type = str(getattr(event, "event", getattr(event, "type", "")) or "").lower()
    blob = f"{name} {event_type}"
    if "error" in blob and "tool" not in blob:
        return "token"  # surface model/runtime errors as assistant text
    if "reason" in blob or "think" in blob:
        return "thought"
    if "tool" in blob and ("start" in blob or "call" in blob):
        return "tool_meta"
    # Member lifecycle only — not TeamRunContent / TeamRunCompleted.
    if "member" in blob or (
        "team" in blob and "start" in blob and "content" not in blob and "completed" not in blob
    ):
        return "subagent"
    # Final payloads (RunCompleted / RunOutput / TeamRun*) carry the full answer when
    # the provider does not stream RunContent deltas — treat them as tokens.
    if "runoutput" in blob or "completed" in blob:
        return "token"
    if "content" in blob or "delta" in blob or "message" in blob:
        return "token"
    return "step"


def _event_name(event: Any) -> str:
    value = getattr(event, "event", getattr(event, "type", ""))
    return str(getattr(value, "value", value) or "").lower()


def _is_member_event(event: Any) -> bool:
    """Agno forwards member events without `Member` in their class name."""
    return bool(
        getattr(event, "parent_run_id", None)
        and (getattr(event, "agent_id", None) or getattr(event, "agent_name", None))
    )


def _accept_lifecycle_transition(
    label: str,
    kind: str,
    active_labels: set[str],
    completed_labels: set[str],
) -> bool:
    """Collapse duplicate task/member events for one active named member."""
    normalized = label.strip().lower()
    if not normalized:
        return True
    if kind == "subagent_started":
        if normalized in active_labels:
            return False
        active_labels.add(normalized)
        completed_labels.discard(normalized)
        return True
    if kind in {"subagent_finished", "subagent_failed"}:
        if normalized in completed_labels and normalized not in active_labels:
            return False
        active_labels.discard(normalized)
        completed_labels.add(normalized)
        return True
    return True


def _is_terminal_run_event(event: Any) -> bool:
    """Return true only for the top-level Agno run/team terminal event.

    Some OpenAI-compatible routers keep the streaming iterator open after
    RunCompleted/TeamRunCompleted. Waiting for iterator EOF then leaves Bob Work
    in a thinking state even though Agno has already delivered the final answer.
    Member completion events are lifecycle events and must not end the team run.
    """
    name = type(event).__name__.lower()
    event_type = str(getattr(event, "event", getattr(event, "type", "")) or "").lower()
    blob = f"{name} {event_type}"
    if "member" in blob or _is_member_event(event):
        return False
    return any(marker in blob for marker in (
        "runcompleted",
        "run_completed",
        "runfinished",
        "run_finished",
        "teamruncompleted",
        "team_run_completed",
        "runerror",
        "run_error",
        "teamrunerror",
        "team_run_error",
        "runcancelled",
        "run_cancelled",
        "teamruncancelled",
        "team_run_cancelled",
    ))


def _terminal_run_failure(event: Any) -> str:
    """Return a failure message for a top-level error/cancellation event."""
    if not _is_terminal_run_event(event):
        return ""
    name = type(event).__name__.lower()
    event_type = str(getattr(event, "event", getattr(event, "type", "")) or "").lower()
    blob = f"{name} {event_type}"
    if "error" in blob:
        return _content_from_event(event) or "Agno model run failed."
    if "cancel" in blob:
        return _content_from_event(event) or "Agno model run was cancelled."
    return ""


def _append_output(
    output_parts: list[str],
    text: str,
    bridge: Bridge,
    *,
    terminal: bool = False,
) -> None:
    if not text:
        return
    joined = "".join(output_parts)
    # A terminal Agno event is the authoritative final snapshot. Providers may
    # publish an earlier complete-looking draft and then return a corrected
    # TeamRunCompleted payload. Replacing the accumulated value prevents the
    # two answers from being persisted back-to-back. The UI receives the
    # authoritative value through bob-session-done moments later.
    if terminal:
        if text == joined:
            _emit(bridge, {"op": "event", "kind": "token", "chunk": text})
            return
        if text.startswith(joined):
            output_parts[:] = [text]
            _emit(bridge, {"op": "event", "kind": "token", "chunk": text})
            return
        output_parts[:] = [text]
        _emit(bridge, {"op": "event", "kind": "token", "chunk": text})
        return
    # Avoid duplicating a full completed snapshot after streamed deltas.
    if joined and (text == joined or joined.endswith(text) or text.startswith(joined)):
        if len(text) > len(joined):
            # Completed event has more than streamed so far — take the delta only.
            extra = text[len(joined) :]
            if extra:
                output_parts.append(extra)
        return
    if joined and text in joined:
        return
    output_parts.append(text)


def _authoritative_run_output(runner: Any, *, final_message_only: bool = False) -> str:
    """Return Agno's finalized top-level snapshot after streaming completes."""
    if not hasattr(runner, "get_last_run_output"):
        return ""
    try:
        last = runner.get_last_run_output()
    except Exception:
        return ""
    if final_message_only:
        # Owner-chat tool narration belongs to activity, not the saved answer.
        # Stop at the user boundary so a tool-only run cannot reuse old replies.
        for message in reversed(getattr(last, "messages", None) or []):
            role = getattr(message, "role", "")
            if role == "user":
                break
            if role == "assistant" and not getattr(message, "tool_calls", None):
                final = _coerce_text(getattr(message, "content", None)).strip()
                if final:
                    return final
    members_out = getattr(last, "member_responses", None) or []
    runner_members = {
        str(getattr(member, "name", "")).strip().lower()
        for member in (getattr(runner, "members", None) or [])
    }
    if "synthesizer" in runner_members and "implementer" not in runner_members:
        for member in reversed(members_out):
            label = str(
                getattr(member, "agent_name", None)
                or getattr(member, "member_name", None)
                or getattr(member, "name", None)
                or ""
            ).strip().lower()
            content = _coerce_text(getattr(member, "content", None)).strip()
            if label == "synthesizer" and content:
                return content
    output = _coerce_text(getattr(last, "content", None)).strip()
    if output:
        return output
    chunks = [
        _coerce_text(getattr(member, "content", None)).strip()
        for member in members_out
    ]
    return "\n\n".join(chunk for chunk in chunks if chunk)


def _event_member_label(event: Any) -> str:
    return str(
        getattr(event, "agent_name", None)
        or getattr(event, "member_name", None)
        or getattr(event, "name", None)
        or "subagent"
    )


def _event_member_id(event: Any) -> str:
    value = (
        getattr(event, "run_id", None)
        or getattr(event, "agent_id", None)
        or _event_member_label(event)
    )
    return f"agno-{value}"


def _completed_member_labels(event: Any) -> set[str]:
    labels: set[str] = set()
    for member in getattr(event, "member_responses", None) or []:
        label = (
            getattr(member, "agent_name", None)
            or getattr(member, "member_name", None)
            or getattr(member, "name", None)
        )
        if label:
            labels.add(str(label).strip().lower())
    return labels


def _runner_member_labels(runner: Any) -> set[str]:
    labels: set[str] = set()
    pending = list(getattr(runner, "members", None) or [])
    while pending:
        member = pending.pop()
        label = str(getattr(member, "name", "")).strip().lower()
        if label:
            labels.add(label)
        pending.extend(getattr(member, "members", None) or [])
    return labels


def _ensure_verifier_passed(
    cfg: dict[str, Any],
    runner: Any,
    candidate_output: str,
    bridge: Bridge,
    completed_members: set[str],
) -> str:
    """Run the real Verifier member if the manager did not delegate to it."""
    if not bool(cfg.get("require_verifier")) or "verifier" in completed_members:
        return ""
    verifier = next(
        (
            member
            for member in (getattr(runner, "members", None) or [])
            if str(getattr(member, "name", "")).strip().lower() == "verifier"
        ),
        None,
    )
    if verifier is None:
        return "Required Verifier member is missing from the Agno team."
    _emit(
        bridge,
        {
            "op": "event",
            "kind": "subagent_started",
            "agent_id": "agno-Verifier",
            "label": "Verifier",
            "name": "Verifier",
            "objective": "Independent terminal verification of the integrated result",
        },
    )
    try:
        result = verifier.run(
            "Independently verify the completed work for the original request below. "
            "Inspect the workspace and run relevant checks. Do not edit files. Report "
            "concrete evidence and any remaining failure.\n\n"
            f"Original request:\n{cfg.get('prompt') or ''}\n\n"
            f"Manager result:\n{candidate_output}"
        )
        evidence = _coerce_text(getattr(result, "content", None)).strip()
    except Exception as error:
        evidence = ""
        failure = f"Verifier execution failed: {error}"
    else:
        failure = "" if evidence else "Verifier returned no verification evidence."
    _emit(
        bridge,
        {
            "op": "event",
            "kind": "subagent_finished" if not failure else "subagent_failed",
            "agent_id": "agno-Verifier",
            "label": "Verifier",
            "name": "Verifier",
            "status": "ok" if not failure else "failed",
            "result": evidence[:4000] if evidence else failure,
        },
    )
    if not failure:
        completed_members.add("verifier")
    return failure


def _is_omlx_session_race(error: BaseException | str) -> bool:
    """Local oMLX can unload mid-stream and raise NoneType.config."""
    text = str(error).lower()
    return "nonetype" in text and "config" in text


def _run_agentic(cfg: dict[str, Any], bridge: Bridge) -> None:
    budgets=dict(cfg.get("tool_budgets") or {})
    from agents_factory import _is_career_lookup
    if _is_career_lookup(cfg):
        for name,limit in [('web_search',8),('web_fetch',8)]:
            budgets[name]=min(int(budgets.get(name,limit)),limit)
    bridge.begin_run(budgets)
    if isinstance(cfg.get("bot_scan_context"), dict):
        from bot_scanner import run as run_bot_scan
        context = cfg["bot_scan_context"]
        _emit(bridge, {"op":"event","kind":"step","turn":1,"model":cfg.get("model"),"runtime":"agno","mode":"ask"})
        result = {"records":[],"rejected":[]} if context.get("superseded") else run_bot_scan(cfg,context)
        _emit(bridge, {"op":"done","success":True,"output":"Analyse des sources terminée.","bot_scan_result":result})
        return
    if cfg.get("moves_owner") and "current_user_prompt" in cfg:
        from bot_native import run as run_native_bot
        output = run_native_bot(cfg, bridge)
        if output is not None:
            _emit(bridge, {"op": "event", "kind": "step", "turn": 1, "model": cfg.get("model"), "runtime": "agno", "mode": cfg.get("mode")})
            _emit(bridge, {"op": "event", "kind": "token", "chunk": output})
            _emit(bridge, {"op": "done", "success": True, "output": output, "agents_executed": []})
            return
    runner = build_runner(cfg, bridge)
    prompt = cfg.get("prompt") or ""
    _emit(
        bridge,
        {
            "op": "event",
            "kind": "step",
            "turn": 1,
            "model": cfg.get("model"),
            "mode": cfg.get("mode"),
            "runtime": "agno",
        },
    )

    # Emit subagent lifecycle from real Team member events only (not pre-declared).
    members = getattr(runner, "members", None) or []
    final_message_only = bool(cfg.get("moves_owner")) or (
        not members and str(cfg.get("mode") or "").lower() in {"ask", "quick_chat"}
    )
    configured_member_labels = _runner_member_labels(runner)
    started_members: dict[str, str] = {}
    completed_members: set[str] = set()
    active_lifecycle_labels: set[str] = set()
    completed_lifecycle_labels: set[str] = set()
    seen_lifecycle: set[tuple[str, str]] = set()

    output_parts: list[str] = []
    last_error = ""
    terminal_failure = ""
    try:
        try:
            stream = runner.run(prompt, stream=True, stream_events=True)
        except Exception as error:
            if not _is_omlx_session_race(error):
                raise
            # Model unload race: wait for the oMLX pool to settle, then retry once.
            import time

            time.sleep(1.5)
            stream = runner.run(prompt, stream=True, stream_events=True)
        if hasattr(stream, "__iter__") and not isinstance(stream, (str, bytes)):
            for event in stream:
                kind = _event_kind(event)
                text = _content_from_event(event)
                thought = _thought_from_event(event)
                terminal_event = _is_terminal_run_event(event)
                event_blob = (
                    f"{type(event).__name__} {getattr(event, 'event', '')}".lower()
                )
                member_event = _is_member_event(event) or "member" in event_blob
                if final_message_only and not member_event and kind == "tool_meta":
                    # Agno may stop before saving its run snapshot. Keep only
                    # the owner's response segment after the last tool call.
                    output_parts.clear()
                event_name = _event_name(event).replace("_", "")
                member_id = _event_member_id(event)
                if member_event and "started" in event_name:
                    label = _event_member_label(event)
                    if label.strip().lower() not in configured_member_labels:
                        continue
                    lifecycle_key = (member_id, "subagent_started")
                    if lifecycle_key not in seen_lifecycle:
                        seen_lifecycle.add(lifecycle_key)
                        if _accept_lifecycle_transition(
                            label,
                            "subagent_started",
                            active_lifecycle_labels,
                            completed_lifecycle_labels,
                        ):
                            started_members[member_id] = label
                            _emit(
                                bridge,
                                {
                                    "op": "event",
                                    "kind": "subagent_started",
                                    "agent_id": member_id,
                                    "label": label,
                                    "name": label,
                                    "objective": _coerce_text(
                                        getattr(event, "role", None)
                                        or getattr(event, "objective", None)
                                    ),
                                },
                            )
                if member_event and any(
                    marker in event_name
                    for marker in ("completed", "error", "cancelled", "finished")
                ):
                    label = _event_member_label(event)
                    if label.strip().lower() not in configured_member_labels:
                        continue
                    failed = "error" in event_name or "cancelled" in event_name
                    lifecycle_kind = "subagent_failed" if failed else "subagent_finished"
                    lifecycle_key = (member_id, lifecycle_kind)
                    if lifecycle_key not in seen_lifecycle:
                        seen_lifecycle.add(lifecycle_key)
                        if _accept_lifecycle_transition(
                            label,
                            lifecycle_kind,
                            active_lifecycle_labels,
                            completed_lifecycle_labels,
                        ):
                            _emit(
                                bridge,
                                {
                                    "op": "event",
                                    "kind": lifecycle_kind,
                                    "agent_id": member_id,
                                    "label": label,
                                    "name": label,
                                    "status": "failed" if failed else "ok",
                                    "result": text[:4000],
                                },
                            )
                            started_members = {
                                started_id: started_label
                                for started_id, started_label in started_members.items()
                                if started_label.strip().lower() != label.strip().lower()
                            }
                            if not failed:
                                completed_members.add(label.strip().lower())
                if member_event:
                    # Member output is evidence for the manager. Only the
                    # top-level team content belongs in the assistant answer.
                    continue
                if kind == "thought" and (thought or text):
                    _emit(
                        bridge,
                        {
                            "op": "event",
                            "kind": "thought",
                            "content": (thought or text)[:4000],
                        },
                    )
                elif text and kind in {"token", "step"}:
                    if text.startswith("ERROR:"):
                        last_error = text
                    if not (final_message_only and terminal_event and output_parts):
                        _append_output(output_parts, text, bridge, terminal=terminal_event)
                elif kind == "step":
                    _emit(
                        bridge,
                        {
                            "op": "event",
                            "kind": "step",
                            "turn": getattr(event, "turn", None),
                            "model": cfg.get("model"),
                            "mode": cfg.get("mode"),
                            "runtime": "agno",
                        },
                    )
                if terminal_event:
                    completed_members.update(_completed_member_labels(event))
                    terminal_failure = _terminal_run_failure(event)
                    break
        else:
            # Non-streaming fallback
            content = _coerce_text(getattr(stream, "content", None)) or str(stream or "")
            if content.strip():
                _append_output(output_parts, content, bridge)
    finally:
        for member_id, label in list(started_members.items()):
            _emit(
                bridge,
                {
                    "op": "event",
                    "kind": "subagent_failed",
                    "agent_id": member_id,
                    "label": label,
                    "name": label,
                    "status": "interrupted",
                },
            )

    output = "".join(output_parts).strip()
    # Stream events from some providers mix deltas with partial snapshots. The
    # finalized Agno run object is authoritative and preserves whitespace,
    # Markdown numbering, and complete URLs.
    finalized_output = _authoritative_run_output(
        runner, final_message_only=final_message_only
    )
    if finalized_output and not (cfg.get("moves_owner") and output):
        output = finalized_output

    confirmed_control = cfg.get("_moves_control_result")
    if cfg.get("moves_owner") and isinstance(confirmed_control, dict):
        action = confirmed_control.get("action")
        result = confirmed_control.get("result") or {}
        language = str(cfg.get("language") or "en").split("-")[0]
        if action == "remember" and result.get("saved") is True:
            output = {"fr": "La note est enregistrée.", "es": "La nota está guardada."}.get(language, "The note is saved.")
        elif action == "forget" and result.get("forgotten") is True:
            output = {"fr": "La note est oubliée.", "es": "La nota se ha olvidado."}.get(language, "The note is forgotten.")

    if terminal_failure:
        _emit(
            bridge,
            {
                "op": "done",
                "success": False,
                "output": output,
                "message": terminal_failure,
            },
        )
        return

    if not output:
        message = last_error or "Le runtime Agno s’est terminé sans texte assistant."
        _emit(
            bridge,
            {
                "op": "done",
                "success": False,
                "output": "",
                "message": message,
            },
        )
        return

    verifier_failure = _ensure_verifier_passed(
        cfg, runner, output, bridge, completed_members
    )
    if verifier_failure:
        _emit(
            bridge,
            {
                "op": "done",
                "success": False,
                "output": output,
                "message": verifier_failure,
            },
        )
        return

    _emit(
        bridge,
        {
            "op": "done",
            "success": True,
            "output": output,
            "agents_executed": sorted(completed_members),
        },
    )


def _stdin_loop() -> None:
    bridge = Bridge()
    active: dict[str, Any] = {"bridge": bridge}

    def reader() -> None:
        for raw in sys.stdin:
            line = raw.strip()
            if not line:
                continue
            try:
                msg = json.loads(line)
            except json.JSONDecodeError as error:
                _emit(bridge, {"op": "error", "message": f"invalid json: {error}"})
                continue
            op = msg.get("op")
            if op == "tool_result":
                bridge.resolve_tool(str(msg.get("id") or ""), msg)
            elif op == "cancel":
                _emit(bridge, {"op": "done", "success": False, "output": "", "cancelled": True})
                # The agent runs in a daemon worker and third-party providers do
                # not expose one uniform cooperative cancellation API. Ending
                # the sidecar after the terminal event guarantees the worker
                # and any provider-owned background threads cannot keep running.
                return
            elif op == "run":
                # Run in this thread so tool_result can be interleaved on stdin
                # via the background reader — use a worker for the agent itself.
                worker = threading.Thread(
                    target=_safe_run, args=(msg, bridge), daemon=True, name="agno-run"
                )
                active["worker"] = worker
                worker.start()
            else:
                _emit(bridge, {"op": "log", "message": f"unknown op {op}"})

    def _safe_run(msg: dict[str, Any], b: Bridge) -> None:
        try:
            _run_agentic(msg, b)
        except Exception as error:
            if _is_omlx_session_race(error):
                # oMLX unload race during orchestrator/streaming — one settle+retry.
                import time

                time.sleep(1.5)
                try:
                    _run_agentic(msg, b)
                    return
                except Exception as retry_error:
                    error = retry_error
            _emit(
                b,
                {
                    "op": "error",
                    "message": (
                        f"Le runtime local (oMLX) a interrompu la session (NoneType.config). "
                        f"Réessayez quand le modèle est chargé.\n{error}\n{traceback.format_exc()}"
                        if _is_omlx_session_race(error)
                        else f"{error}\n{traceback.format_exc()}"
                    ),
                },
            )

    # Single-threaded protocol: process stdin; agent runs on a worker thread
    # while this thread continues to feed tool_result messages.
    reader()


def main() -> None:
    try:
        _emit_boot = {
            "op": "ready",
            "runtime": "agno",
            "version": PROTOCOL_VERSION,
            "runtime_version": RUNTIME_VERSION,
        }
        sys.stdout.write(json.dumps(_emit_boot) + "\n")
        sys.stdout.flush()
        _stdin_loop()
    except Exception as error:
        sys.stdout.write(
            json.dumps({"op": "error", "message": f"fatal: {error}"}, ensure_ascii=False) + "\n"
        )
        sys.stdout.flush()
        raise


if __name__ == "__main__":
    main()
