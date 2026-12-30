#!/usr/bin/env python3
"""Call the desktop's session-scoped watcher API; never prints credentials."""
import json
import http.client
import os
import socket
import sys
import urllib.error
import urllib.request


def main():
    url = os.environ.get("BOB_WORK_WATCHERS_URL", "")
    token = os.environ.get("BOB_WORK_WATCHERS_TOKEN", "")
    socket_path = os.environ.get("BOB_WORK_WATCHERS_SOCKET", "")
    if not token or (not socket_path and (not url.startswith("http://127.0.0.1:") or not url.endswith("/watchers"))):
        raise ValueError("Watcher service is not connected to this Bob Work session.")
    body = sys.stdin.buffer.read(65537)
    if len(body) > 65536:
        raise ValueError("Watcher request exceeds 64 KiB.")
    request = json.loads(body)
    if not isinstance(request, dict):
        raise ValueError("Expected one JSON request object on stdin.")
    if socket_path:
        if not os.path.isabs(socket_path):
            raise ValueError("Invalid watcher service socket.")
        class LocalConnection(http.client.HTTPConnection):
            def connect(self):
                self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                self.sock.settimeout(self.timeout)
                self.sock.connect(socket_path)
        connection = LocalConnection("localhost", timeout=15)
        try:
            connection.request("POST", "/watchers", body=json.dumps(request).encode(), headers={
                "Authorization": "Bearer " + token, "Content-Type": "application/json"
            })
            with connection.getresponse() as response:
                result = json.load(response)
                if response.status != 200:
                    raise ValueError(result.get("error", "Watcher request failed"))
        finally:
            connection.close()
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return
    req = urllib.request.Request(url, data=json.dumps(request).encode(), headers={
        "Authorization": "Bearer " + token, "Content-Type": "application/json"
    }, method="POST")
    # Do not forward bearer credentials to redirects or an HTTP proxy.
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *args, **kwargs):
            return None
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    try:
        with opener.open(req, timeout=15) as response:
            result = json.load(response)
    except urllib.error.HTTPError as error:
        try:
            detail = json.load(error).get("error", "Watcher request failed")
        except (ValueError, AttributeError):
            detail = "Watcher request failed (HTTP %s)" % error.code
        raise ValueError(detail) from None
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, urllib.error.URLError) as error:
        print(json.dumps({"error": str(error)}, ensure_ascii=False), file=sys.stderr)
        sys.exit(1)
