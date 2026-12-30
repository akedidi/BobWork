"""Isolated transport tests; no desktop database or real session credentials."""
import json
import os
from pathlib import Path
import subprocess
import sys
import socketserver
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

HELPER = Path(__file__).parents[1] / "resources/skills/watchers/scripts/watchers.py"


class WatchersHelperTest(unittest.TestCase):
    def invoke(self, payload, url="", token="", socket_path=""):
        environment = {**os.environ, "BOB_WORK_WATCHERS_URL": url, "BOB_WORK_WATCHERS_TOKEN": token, "BOB_WORK_WATCHERS_SOCKET": socket_path}
        return subprocess.run([sys.executable, str(HELPER)], input=json.dumps(payload),
                              text=True, capture_output=True, env=environment, timeout=10)

    def test_missing_session_fails_without_disclosing_token(self):
        result = self.invoke({"action": "list"}, token="test-private-token")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not connected", result.stderr)
        self.assertNotIn("test-private-token", result.stdout + result.stderr)

    def test_rejects_remote_and_non_object_requests(self):
        for payload, url in [({}, "http://example.com/watchers"), ([], "http://127.0.0.1:12345/watchers")]:
            self.assertNotEqual(self.invoke(payload, url, "test-token").returncode, 0)

    def serve(self, redirect=False):
        received = []

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                received.append((self.path, self.headers.get("Authorization"), body))
                self.send_response(302 if redirect else 200)
                self.send_header("Content-Type", "application/json")
                if redirect:
                    self.send_header("Location", "/redirect-target")
                self.end_headers()
                self.wfile.write(b'{"watchers":[]}')

            def log_message(self, *_):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return f"http://127.0.0.1:{server.server_port}/watchers", received

    def test_forwards_json_to_session_service_and_prints_only_result(self):
        url, received = self.serve()
        payload = {"action": "create", "input": {"name": "test", "prompt": "WATCHER_OK"}}
        result = self.invoke(payload, url, "test-private-token")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(received, [("/watchers", "Bearer test-private-token", payload)])
        self.assertEqual(json.loads(result.stdout), {"watchers": []})
        self.assertNotIn("test-private-token", result.stdout + result.stderr)

    def test_redirect_is_not_followed(self):
        url, received = self.serve(redirect=True)
        result = self.invoke({"action": "list"}, url, "test-private-token")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(len(received), 1)
        self.assertNotIn("test-private-token", result.stdout + result.stderr)

    @unittest.skipUnless(hasattr(socketserver, "UnixStreamServer"), "Unix sockets required")
    def test_unix_socket_works_without_localhost_network_access(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as directory:
            socket_path = str(Path(directory) / "service.sock")
            class Handler(BaseHTTPRequestHandler):
                def do_POST(self):
                    self.assertion = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.end_headers()
                    self.wfile.write(json.dumps({"received": self.assertion}).encode())
                def log_message(self, *_):
                    pass
            server = socketserver.UnixStreamServer(socket_path, Handler)
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                result = self.invoke({"action": "list"}, token="test-token", socket_path=socket_path)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(json.loads(result.stdout), {"received": {"action": "list"}})
            finally:
                server.shutdown()
                server.server_close()


if __name__ == "__main__":
    unittest.main()
