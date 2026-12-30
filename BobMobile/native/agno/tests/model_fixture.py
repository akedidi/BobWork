"""A deterministic OpenAI fixture executed INSIDE the mobile test process.

Only inference is simulated. CPython, Agno, SSE decoding, function calling,
threading and the native file bridge are real. No Mac service is contacted.
This file must not be included in a production app bundle.
"""
import json
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        results = [m for m in request["messages"] if m.get("role") == "tool"]
        functions = [t["function"]["name"] for t in request.get("tools", [])]
        tools = []
        content = None
        if "delegate_task_to_member" in functions and not results:
            system = "\n".join(str(m.get("content")) for m in request["messages"] if m.get("role") == "system")
            member_id = re.search(r'<member id="([^"]+)"', system).group(1)
            tools = [{"index": 0, "id": "call_delegate", "type": "function", "function": {
                "name": "delegate_task_to_member", "arguments": json.dumps({"member_id": member_id, "task": "Read agno-mobile-proof.txt with the native read_file tool and return its exact content."})}}]
        elif "write_file" in functions and not results:
            tools = [{"index": 0, "id": "call_write", "type": "function", "function": {
                "name": "write_file", "arguments": json.dumps({"path": "agno-mobile-proof.txt", "content": "AGNO_NATIVE_MOBILE_OK"})}}]
        elif "read_file" in functions and (not results or results[-1].get("name") == "write_file" or '"written"' in str(results[-1].get("content"))):
            tools = [{"index": 0, "id": "call_read", "type": "function", "function": {
                "name": "read_file", "arguments": json.dumps({"path": "agno-mobile-proof.txt"})}}]
        else:
            content = "AGNO_NATIVE_MOBILE_OK" if any("AGNO_NATIVE_MOBILE_OK" in str(m.get("content")) for m in results) else "ERROR: no native read evidence"
        finish = "tool_calls" if tools else "stop"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream" if request.get("stream") else "application/json")
        self.send_header("Connection", "close")
        self.end_headers()
        common = {"id": "chatcmpl-mobile-proof", "model": "mobile-fixture", "created": 1}
        if request.get("stream"):
            delta = {"role": "assistant", **({"tool_calls": tools} if tools else {"content": content})}
            for part in [
                {**common, "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": None}]},
                {**common, "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {}, "finish_reason": finish}]},
            ]:
                self.wfile.write(("data: " + json.dumps(part) + "\n\n").encode())
            self.wfile.write(b"data: [DONE]\n\n")
        else:
            self.wfile.write(json.dumps({**common, "object": "chat.completion", "choices": [{"index": 0, "message": {"role": "assistant", "content": content, **({"tool_calls": tools} if tools else {})}, "finish_reason": finish}]}).encode())


def configuration(team=False):
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True, name="on-device-model-fixture").start()
    config = {
        "op": "run", "sessionId": "native-smoke", "mode": "agent", "model": "mobile-fixture",
        "api_key": "test-only-not-a-real-key", "api_url": f"http://127.0.0.1:{server.server_port}/v1",
        "max_tokens": 256, "max_turns": 5, "subagents_enabled": False,
        "tool_names": ["write_file", "read_file"], "tool_budgets": {"write_file": 1, "read_file": 1},
        "instructions": "Use the native file tools and report only their verified result.",
        "prompt": "Write AGNO_NATIVE_MOBILE_OK to agno-mobile-proof.txt, read it back, then return the content.",
    }
    if team:
        config.update({"sessionId": "native-smoke-team", "mode": "orchestrator", "subagents_enabled": True, "require_verifier": False,
                       "tool_names": ["read_file"], "tool_budgets": {"read_file": 1},
                       "team_definition": {"name": "Mobile Team", "mode": "coordinate", "tool_names": [], "max_iterations": 3,
                                           "members": [{"id": "mobile-worker", "name": "Mobile Worker", "role": "Read the native mobile file", "tool_names": ["read_file"]}]}})
    return server, config


def start():
    import mobile_entry
    server, config = configuration()
    mobile_entry._test_server = server
    mobile_entry.dispatch(json.dumps(config))


def start_team():
    import mobile_entry
    server, config = configuration(team=True)
    mobile_entry._test_team_server = server
    mobile_entry.dispatch(json.dumps(config))
