"""Protocol tests against the real bundled stdio process; never controls Chrome."""
import json
from pathlib import Path
import subprocess
import sys
import unittest


class McpAppsTests(unittest.TestCase):
    def request(self, method, params):
        messages = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {"extensions": {"io.modelcontextprotocol/ui": {"mimeTypes": ["text/html;profile=mcp-app"]}}}, "clientInfo": {"name": "test", "version": "1"}}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": method, "params": params},
        ]
        result = subprocess.run([sys.executable, str(Path(__file__).with_name("chrome_mcp.py"))], input="".join(json.dumps(message) + "\n" for message in messages), text=True, capture_output=True, timeout=10, check=True)
        return [json.loads(line) for line in result.stdout.splitlines()]

    def test_metadata_and_resource(self):
        responses = self.request("tools/list", {})
        self.assertIn("resources", responses[0]["result"]["capabilities"])
        tool = next(tool for tool in responses[-1]["result"]["tools"] if tool["name"] == "chrome_list_tabs")
        uri = tool["_meta"]["ui"]["resourceUri"]
        self.assertTrue(tool["annotations"]["readOnlyHint"])
        resource = self.request("resources/read", {"uri": uri})[-1]["result"]["contents"][0]
        self.assertEqual(resource["mimeType"], "text/html;profile=mcp-app")
        self.assertIn("ui/initialize", resource["text"])
        self.assertIn("ui/notifications/tool-result", resource["text"])
        self.assertEqual(resource["_meta"]["ui"]["csp"], {})

    def test_unknown_resource_is_rejected(self):
        self.assertEqual(self.request("resources/read", {"uri": "file:///etc/passwd"})[-1]["error"]["code"], -32002)

    def test_resource_is_listed(self):
        self.assertEqual(self.request("resources/list", {})[-1]["result"]["resources"][0]["uri"], "ui://bob-work/chrome-tabs.html")


if __name__ == "__main__":
    unittest.main()
