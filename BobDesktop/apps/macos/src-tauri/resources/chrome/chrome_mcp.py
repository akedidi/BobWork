#!/usr/bin/env python3
"""Built-in background web reader and explicit Chrome control MCP for Bob Work.

Ordinary documentation/API research is fetched without opening a visible app.
Chrome tools are reserved for explicit browser-control requests. AppleScript is
executed inside Bob Work (Unix bridge) so Automation TCC attaches to Bob Work.
"""

from __future__ import annotations

import hashlib
import ipaddress
import json
import os
import re
import shutil
import socket
import sqlite3
import subprocess
import sys
import time
import urllib.error
import urllib.request
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urlsplit


def send(request_id, result):
    print(json.dumps({"jsonrpc": "2.0", "id": request_id, "result": result}, ensure_ascii=False), flush=True)


def send_error(request_id, message: str, code: int = -32000):
    print(
        json.dumps(
            {"jsonrpc": "2.0", "id": request_id, "error": {"code": code, "message": message}},
            ensure_ascii=False,
        ),
        flush=True,
    )


TOOLS = [
    {
        "name": "chrome_open_url",
        "description": "Open a URL visibly in Google Chrome. Use only when the user explicitly asks to open or control Chrome; never use for ordinary research or API/documentation retrieval.",
        "inputSchema": {
            "type": "object",
            "properties": {"url": {"type": "string"}},
            "required": ["url"],
        },
    },
    {
        "name": "chrome_read_front_tab",
        "description": "Read the active Chrome tab. Use only when the user explicitly asks about an existing Chrome tab.",
        "inputSchema": {"type": "object", "properties": {}},
    },
    {
        "name": "chrome_list_tabs",
        "title": "Onglets Chrome",
        "description": "List visible Chrome tabs. Use only when the user explicitly asks to inspect or control Chrome.",
        "inputSchema": {"type": "object", "properties": {}},
        "annotations": {"readOnlyHint": True, "destructiveHint": False},
        "_meta": {"ui": {"resourceUri": "ui://bob-work/chrome-tabs.html"}},
    },
    {
        "name": "chrome_activate_tab",
        "description": "Focus Chrome and activate a tab by index (1-based). Use only after an explicit browser-control request.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "window_index": {"type": "integer", "minimum": 1},
                "tab_index": {"type": "integer", "minimum": 1},
            },
            "required": ["window_index", "tab_index"],
        },
    },
    {
        "name": "chrome_navigate",
        "description": "Navigate a visible Chrome tab. Use only when the user explicitly asks to navigate or interact with Chrome.",
        "inputSchema": {
            "type": "object",
            "properties": {"url": {"type": "string"}},
            "required": ["url"],
        },
    },
    {
        "name": "chrome_execute_js",
        "description": "Execute JavaScript in the active Chrome tab. Use only for an explicit Chrome interaction or a page that requires its authenticated/JavaScript state.",
        "inputSchema": {
            "type": "object",
            "properties": {"script": {"type": "string"}},
            "required": ["script"],
        },
    },
    {
        "name": "chrome_capture_page",
        "description": (
            "Capture the active page from the user's existing authenticated Chrome session. "
            "Returns the rendered page text and outline plus local screenshot segments covering "
            "the full scrollable page when Chrome allows JavaScript from Apple Events. Falls back "
            "to Chrome accessibility content and a visible-window screenshot when that optional "
            "Chrome setting is disabled. Use for signed-in pages and JavaScript applications that "
            "web_fetch cannot read."
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "include_screenshots": {
                    "type": "boolean",
                    "description": "Capture local screenshots. Defaults to true.",
                },
                "max_segments": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 20,
                    "description": "Maximum full-page screenshot segments. Defaults to 12.",
                },
            },
        },
    },
    {
        "name": "web_fetch",
        "description": "Fetch an HTTP(S) page, API or documentation in the background and return its content. Does not open Chrome or any visible window. Set use_chrome_session only when the user explicitly asks to read a page from their signed-in Chrome session.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": {"type": "string"},
                "use_chrome_session": {
                    "type": "boolean",
                    "description": "Use matching cookies from the local Chrome profile for this URL. Defaults to false.",
                },
            },
            "required": ["url"],
        },
    },
    {
        "name": "browser_snapshot",
        "description": "Compatibility alias for background web_fetch. Fetches title, headings and text without opening Chrome or another visible window. Can use matching Chrome cookies only when use_chrome_session is explicitly true.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": {"type": "string"},
                "use_chrome_session": {"type": "boolean"},
            },
            "required": ["url"],
        },
    },
]


def require_macos() -> None:
    if sys.platform != "darwin":
        raise RuntimeError("Chrome control MCP requires macOS")


def app_display_name() -> str:
    return os.environ.get("BOB_WORK_APP_NAME", "").strip() or "Bob Work"


def bridge_required_error() -> str:
    app = app_display_name()
    return (
        f"Le pont AppleScript de {app} est indisponible (socket hôte inaccessible). "
        f"Relancez l’app {app} pour recréer le bridge. Si le pont est déjà actif et "
        f"qu’Automatisation manque encore, autorisez **{app} → Google Chrome** "
        "(pas python3, pas osascript) dans Réglages Système → Confidentialité et "
        "sécurité → Automatisation. Bob Work et Bob Work-test sont distincts."
    )


def require_visible_chrome_intent() -> None:
    if os.environ.get("BOB_WORK_ALLOW_VISIBLE_CHROME", "").strip() != "1":
        raise PermissionError(
            "Visible Chrome control was not explicitly requested by the user. "
            "Use web_fetch for background research, documentation and APIs."
        )


def applescript_socket_path() -> str:
    env = os.environ.get("BOB_WORK_APPLESCRIPT_SOCKET", "").strip()
    if env:
        return env
    bundle = os.environ.get("BOB_WORK_BUNDLE_ID", "").strip()
    app = os.environ.get("BOB_WORK_APP_NAME", "").strip().lower()
    name = (
        "applescript-test.sock"
        if bundle.endswith(".test") or "test" in app
        else "applescript.sock"
    )
    return str(Path.home() / ".bob" / "run" / name)


def run_osascript(script: str) -> subprocess.CompletedProcess[str]:
    """Run AppleScript inside Bob Work only — never spawn osascript/python3 TCC."""
    socket_path = applescript_socket_path()
    if not socket_path or not Path(socket_path).exists():
        return subprocess.CompletedProcess(
            args=["bob-work-applescript", socket_path or "missing"],
            returncode=1,
            stdout="",
            stderr=bridge_required_error(),
        )
    try:
        return _run_osascript_via_bob_work(socket_path, script)
    except Exception as error:  # noqa: BLE001 — do not fall back to /usr/bin/osascript
        return subprocess.CompletedProcess(
            args=["bob-work-applescript", socket_path],
            returncode=1,
            stdout="",
            stderr=f"{bridge_required_error()} ({error})",
        )


def _run_osascript_via_bob_work(socket_path: str, script: str) -> subprocess.CompletedProcess[str]:
    return _run_bridge_request(socket_path, {"script": script})


def _run_bridge_request(socket_path: str, request: dict) -> subprocess.CompletedProcess[str]:
    import socket as socket_module

    payload = (json.dumps(request, ensure_ascii=False) + "\n").encode("utf-8")
    with socket_module.socket(socket_module.AF_UNIX, socket_module.SOCK_STREAM) as client:
        client.settimeout(30)
        client.connect(socket_path)
        client.sendall(payload)
        chunks: list[bytes] = []
        while True:
            chunk = client.recv(65536)
            if not chunk:
                break
            chunks.append(chunk)
            if b"\n" in chunk:
                break
    raw = b"".join(chunks).decode("utf-8", errors="replace").strip()
    data = json.loads(raw) if raw else {"ok": False, "stdout": "", "stderr": "empty bridge response"}
    ok = bool(data.get("ok"))
    stdout = str(data.get("stdout") or "")
    stderr = str(data.get("stderr") or "")
    return subprocess.CompletedProcess(
        args=["bob-work-applescript", socket_path],
        returncode=0 if ok else 1,
        stdout=stdout,
        stderr=stderr,
    )


def _run_screencapture(output_path: str, region: str | None = None) -> subprocess.CompletedProcess[str]:
    socket_path = applescript_socket_path()
    if not socket_path or not Path(socket_path).exists():
        return subprocess.CompletedProcess(
            args=["bob-work-screencapture", socket_path or "missing"],
            returncode=1,
            stdout="",
            stderr=bridge_required_error(),
        )
    payload: dict = {
        "action": "screencapture",
        "output_path": output_path,
        "text": output_path,
        "operation": "png",
    }
    if region:
        payload["region"] = region
    try:
        return _run_bridge_request(socket_path, payload)
    except Exception as error:  # noqa: BLE001 — do not fall back to python3 screencapture
        return subprocess.CompletedProcess(
            args=["bob-work-screencapture", socket_path],
            returncode=1,
            stdout="",
            stderr=f"{bridge_required_error()} ({error})",
        )


def snapshot_cache_dir() -> Path:
    bundle = os.environ.get("BOB_WORK_BUNDLE_ID", "").strip() or "com.bobwork.desktop"
    return Path.home() / "Library" / "Caches" / bundle / "chrome-snapshots"


def authenticated_page_cache_dir() -> Path:
    bundle = os.environ.get("BOB_WORK_BUNDLE_ID", "").strip() or "com.bobwork.desktop"
    return Path.home() / "Library" / "Caches" / bundle / "chrome-authenticated-pages"


def chrome_profile_cookie_databases() -> list[Path]:
    root = Path.home() / "Library" / "Application Support" / "Google" / "Chrome"
    candidates = [root / "Default" / "Cookies", *root.glob("Profile */Cookies")]
    return sorted(
        (path for path in candidates if path.is_file()),
        key=lambda path: path.stat().st_mtime,
        reverse=True,
    )


def chrome_safe_storage_key() -> bytes:
    require_macos()
    result = subprocess.run(
        ["/usr/bin/security", "find-generic-password", "-w", "-s", "Chrome Safe Storage"],
        capture_output=True,
        check=False,
    )
    if result.returncode != 0 or not result.stdout.strip():
        raise RuntimeError("chrome_safe_storage_key_unavailable")
    return hashlib.pbkdf2_hmac("sha1", result.stdout.strip(), b"saltysalt", 1003, 16)


def decrypt_chrome_cookie(host_key: str, value: str, encrypted_value: bytes, key: bytes) -> str:
    if value:
        return value
    if not encrypted_value.startswith((b"v10", b"v11")):
        return ""
    openssl = "/usr/bin/openssl"
    if not Path(openssl).is_file():
        raise RuntimeError("openssl_unavailable")
    decrypted = subprocess.run(
        [
            openssl,
            "enc",
            "-d",
            "-aes-128-cbc",
            "-K",
            key.hex(),
            "-iv",
            (b" " * 16).hex(),
        ],
        input=encrypted_value[3:],
        capture_output=True,
        check=False,
    )
    if decrypted.returncode != 0:
        return ""
    plaintext = decrypted.stdout
    # Chrome cookie DB schema version 24 prefixes the plaintext with a digest
    # of the cookie domain before encryption.
    digest = hashlib.sha256(host_key.encode("utf-8")).digest()
    if plaintext.startswith(digest):
        plaintext = plaintext[len(digest) :]
    return plaintext.decode("utf-8", errors="replace")


def chrome_cookie_headers(url: str) -> list[dict]:
    """Return matching Cookie headers without exposing cookie values to tool output."""
    parsed = urlsplit(validate_background_url(url))
    hostname = (parsed.hostname or "").lower()
    request_path = parsed.path or "/"
    now_chrome = int((time.time() + 11_644_473_600) * 1_000_000)
    key = chrome_safe_storage_key()
    headers: list[dict] = []
    for database in chrome_profile_cookie_databases():
        matched: list[tuple[int, int, str, str]] = []
        connection = None
        try:
            connection = sqlite3.connect(f"file:{database}?mode=ro", uri=True, timeout=2)
            rows = connection.execute(
                "SELECT host_key,path,name,value,encrypted_value,is_secure,expires_utc,creation_utc "
                "FROM cookies"
            )
            for host_key, cookie_path, name, value, encrypted, secure, expires, created in rows:
                domain = str(host_key).lower().lstrip(".")
                domain_matches = hostname == domain or (
                    str(host_key).startswith(".") and hostname.endswith(f".{domain}")
                )
                if not domain_matches or not request_path.startswith(str(cookie_path or "/")):
                    continue
                if secure and parsed.scheme != "https":
                    continue
                if expires and int(expires) < now_chrome:
                    continue
                plaintext = decrypt_chrome_cookie(
                    str(host_key),
                    str(value or ""),
                    bytes(encrypted or b""),
                    key,
                )
                if plaintext:
                    matched.append((len(str(cookie_path or "/")), int(created or 0), str(name), plaintext))
        except (OSError, sqlite3.Error):
            continue
        finally:
            try:
                if connection is not None:
                    connection.close()
            except sqlite3.Error:
                pass
        if not matched:
            continue
        matched.sort(key=lambda item: (-item[0], item[1]))
        headers.append(
            {
                "profile": database.parent.name,
                "cookie": "; ".join(f"{name}={value}" for _, __, name, value in matched),
                "count": len(matched),
            }
        )
    return headers


def escape_applescript(value: str) -> str:
    return value.replace("\\", "\\\\").replace('"', '\\"')


def automation_error(result: subprocess.CompletedProcess[str]) -> dict:
    stderr = result.stderr.strip() or "AppleScript failed"
    if "JavaScript" in stderr and "AppleScript" in stderr:
        return {
            "ok": False,
            "browser": "Google Chrome",
            "error": "chrome_javascript_from_applescript_disabled",
            "message": stderr,
            "hint": (
                "Dans Chrome, activez Affichage > Développeur > "
                "Autoriser JavaScript dans les événements AppleScript."
            ),
        }
    lower = stderr.lower()
    # Bridge/socket failures must not be reported as macOS Automation denials.
    if "pont applescript" in lower or "socket" in lower or "bridge" in lower:
        return {
            "ok": False,
            "browser": "Google Chrome",
            "error": "applescript_bridge_unavailable",
            "message": stderr,
        }
    automation_denied = any(
        token in lower
        for token in (
            "not authorized",
            "not allowed to send",
            "(-1743)",
            "errAEEventNotPermitted".lower(),
            "automatisation",
            "automation",
        )
    )
    payload = {
        "ok": False,
        "browser": "Google Chrome",
        "error": stderr,
    }
    if automation_denied:
        payload["automation_required"] = True
    return payload


def chrome_open_url(url: str) -> dict:
    """Open a URL in Chrome via the host AppleScript bridge.

    Do not use Launch Services `open -a`: Seatbelt sandboxed MCP children get
    LS error -54, which previously produced a misleading Automation hint.
    """
    require_macos()
    require_visible_chrome_intent()
    if not url.startswith(("http://", "https://")):
        raise ValueError("url must be http(s)")
    escaped = escape_applescript(url)
    script = f'''
tell application "Google Chrome"
  activate
  open location "{escaped}"
  delay 0.4
  if (count of windows) = 0 then return "NO_WINDOW"
  return title of active tab of front window & "|||" & URL of active tab of front window
end tell
'''
    result = run_osascript(script)
    if result.returncode != 0:
        payload = {
            "opened": False,
            "url": url,
            "browser": "Google Chrome",
            "returncode": result.returncode,
        }
        if result.stderr.strip():
            payload["stderr"] = result.stderr.strip()
        payload.update({k: v for k, v in automation_error(result).items() if k != "ok"})
        return payload
    raw = result.stdout.strip()
    if raw == "NO_WINDOW":
        return {
            "opened": False,
            "url": url,
            "browser": "Google Chrome",
            "error": "no_chrome_window",
            "returncode": 0,
        }
    if "|||" in raw:
        title, opened_url = raw.split("|||", 1)
    else:
        title, opened_url = "", raw or url
    return {
        "opened": True,
        "url": opened_url or url,
        "title": title,
        "browser": "Google Chrome",
        "returncode": 0,
    }


def chrome_read_front_tab() -> dict:
    require_macos()
    require_visible_chrome_intent()
    script = '''
tell application "Google Chrome"
  if (count of windows) = 0 then return "NO_WINDOW"
  set theUrl to URL of active tab of front window
  set theTitle to title of active tab of front window
  return theTitle & "|||" & theUrl
end tell
'''
    result = run_osascript(script)
    if result.returncode != 0:
        return automation_error(result)
    raw = result.stdout.strip()
    if raw == "NO_WINDOW":
        return {"ok": False, "browser": "Google Chrome", "error": "no_chrome_window"}
    if "|||" not in raw:
        return {"ok": False, "browser": "Google Chrome", "error": raw}
    title, url = raw.split("|||", 1)
    payload = {"ok": True, "browser": "Google Chrome", "title": title, "url": url}
    # Prefer the DOM already rendered in the authenticated tab. Signed-in apps
    # such as Skilljar cannot be reconstructed by downloading their URL again.
    authenticated = authenticated_page_outline(title=title, url=url)
    if authenticated.get("ok"):
        payload.update({key: value for key, value in authenticated.items() if key != "ok"})
        return payload

    # When DOM access and Accessibility are unavailable, reuse only the
    # cookies that match the active tab URL. This is how signed-in Skilljar
    # pages remain readable without weakening Chrome's JavaScript setting.
    try:
        outline = fetch_with_chrome_session(url)
        if not outline.get("ok"):
            outline = fetch_background_url(url)
        if outline.get("ok"):
            payload["headings"] = outline.get("headings", [])
            payload["actions"] = outline.get("actions", [])
            payload["text"] = outline.get("text", "")
            payload["contentSource"] = outline.get("contentSource", "public_page_fetch")
            if outline.get("content_path"):
                payload["content_path"] = outline["content_path"]
            payload["authenticatedContentError"] = authenticated.get("error", "unavailable")
    except Exception as error:  # noqa: BLE001 — tab metadata remains useful
        payload["contentError"] = str(error)
    return payload


def chrome_list_tabs() -> dict:
    require_macos()
    require_visible_chrome_intent()
    script = '''
tell application "Google Chrome"
  if (count of windows) = 0 then return "NO_WINDOW"
  set output to ""
  repeat with w from 1 to count of windows
    repeat with t from 1 to count of tabs of window w
      set theTab to tab t of window w
      set output to output & w & ":" & t & "|||" & title of theTab & "|||" & URL of theTab & linefeed
    end repeat
  end repeat
  return output
end tell
'''
    result = run_osascript(script)
    if result.returncode != 0:
        return automation_error(result)
    raw = result.stdout.strip()
    if raw == "NO_WINDOW":
        return {"ok": True, "browser": "Google Chrome", "tabs": []}
    tabs = []
    for line in raw.splitlines():
        if not line.strip():
            continue
        prefix, title, url = line.split("|||", 2)
        window_index, tab_index = prefix.split(":", 1)
        tabs.append(
            {
                "windowIndex": int(window_index),
                "tabIndex": int(tab_index),
                "title": title,
                "url": url,
            }
        )
    return {"ok": True, "browser": "Google Chrome", "tabs": tabs}


def chrome_activate_tab(window_index: int, tab_index: int) -> dict:
    require_macos()
    require_visible_chrome_intent()
    if window_index < 1 or tab_index < 1:
        raise ValueError("window_index and tab_index must be >= 1")
    script = f'''
tell application "Google Chrome"
  if (count of windows) < {window_index} then return "NO_WINDOW"
  set targetWindow to window {window_index}
  if (count of tabs of targetWindow) < {tab_index} then return "NO_TAB"
  set active tab index of targetWindow to {tab_index}
  set index of targetWindow to 1
  activate
  return "OK"
end tell
'''
    result = run_osascript(script)
    if result.returncode != 0:
        return automation_error(result)
    raw = result.stdout.strip()
    if raw == "NO_WINDOW":
        return {"ok": False, "browser": "Google Chrome", "error": "no_chrome_window"}
    if raw == "NO_TAB":
        return {"ok": False, "browser": "Google Chrome", "error": "no_chrome_tab"}
    return {
        "ok": True,
        "browser": "Google Chrome",
        "windowIndex": window_index,
        "tabIndex": tab_index,
    }


def chrome_navigate(url: str) -> dict:
    require_macos()
    require_visible_chrome_intent()
    if not url.startswith(("http://", "https://")):
        raise ValueError("url must be http(s)")
    escaped = escape_applescript(url)
    script = f'''
tell application "Google Chrome"
  if (count of windows) = 0 then return "NO_WINDOW"
  set URL of active tab of front window to "{escaped}"
  return URL of active tab of front window
end tell
'''
    result = run_osascript(script)
    if result.returncode != 0:
        return automation_error(result)
    raw = result.stdout.strip()
    if raw == "NO_WINDOW":
        return {"ok": False, "browser": "Google Chrome", "error": "no_chrome_window"}
    return {"ok": True, "browser": "Google Chrome", "url": raw}


def chrome_execute_js(script: str) -> dict:
    require_macos()
    require_visible_chrome_intent()
    if not script.strip():
        raise ValueError("script is required")
    escaped = escape_applescript(script)
    applescript = f'''
tell application "Google Chrome"
  if (count of windows) = 0 then return "NO_WINDOW"
  set jsResult to execute active tab of front window javascript "{escaped}"
  if jsResult is missing value then return ""
  return jsResult as text
end tell
'''
    result = run_osascript(applescript)
    if result.returncode != 0:
        return automation_error(result)
    raw = result.stdout.strip()
    if raw == "NO_WINDOW":
        return {"ok": False, "browser": "Google Chrome", "error": "no_chrome_window"}
    return {"ok": True, "browser": "Google Chrome", "result": raw}


PAGE_OUTLINE_JS = (
    "(function(){"
    "function c(s,n){s=String(s||'').replace(/\\s+/g,' ').trim();return s.length>n?s.slice(0,n)+'\\u2026':s}"
    "function u(list,value,limit){value=c(value,240);if(value&&list.indexOf(value)<0&&list.length<limit)list.push(value)}"
    "var headings=[],actions=[],parts=[],frames=0;"
    "function read(root){if(!root)return;"
    "try{var body=root.body||root;var text=(body&&body.innerText)||'';if(text)parts.push(text);"
    "[].slice.call(root.querySelectorAll('h1,h2,h3,h4,h5,h6,[role=heading]'),0,80).forEach(function(el){u(headings,el.innerText||el.textContent,60)});"
    "[].slice.call(root.querySelectorAll('button,[role=button],input[type=submit],input[type=button],a[href]'),0,160).forEach(function(el){u(actions,el.innerText||el.value||el.getAttribute('aria-label')||el.title,100)});"
    "[].slice.call(root.querySelectorAll('*'),0,4000).forEach(function(el){if(el.shadowRoot)read(el.shadowRoot)});"
    "[].slice.call(root.querySelectorAll('iframe,frame'),0,20).forEach(function(frame){try{if(frame.contentDocument){frames++;read(frame.contentDocument)}}catch(e){}});"
    "}catch(e){}}"
    "read(document);var text=c(parts.join('\\n'),50000);"
    "var de=document.documentElement||{},b=document.body||{};"
    "return JSON.stringify({title:document.title||'',url:location.href||'',headings:headings,actions:actions,text:text,"
    "textTruncated:parts.join('\\n').replace(/\\s+/g,' ').trim().length>50000,framesRead:frames,"
    "viewport:{width:window.innerWidth||0,height:window.innerHeight||0,outerWidth:window.outerWidth||0,outerHeight:window.outerHeight||0},"
    "document:{width:Math.max(de.scrollWidth||0,b.scrollWidth||0),height:Math.max(de.scrollHeight||0,b.scrollHeight||0)},"
    "scroll:{x:window.scrollX||0,y:window.scrollY||0}})})()"
)


def page_outline() -> dict:
    executed = chrome_execute_js(PAGE_OUTLINE_JS)
    if not executed.get("ok"):
        return {"ok": False, "error": executed.get("error")}
    raw = str(executed.get("result") or "").strip()
    if not raw:
        return {"ok": False, "error": "empty_outline"}
    try:
        parsed = json.loads(raw)
    except json.JSONDecodeError:
        return {"ok": False, "error": "invalid_outline", "raw": raw[:400]}
    if not isinstance(parsed, dict):
        return {"ok": False, "error": "invalid_outline"}
    parsed["ok"] = True
    parsed["contentSource"] = "authenticated_chrome_dom"
    return parsed


def chrome_accessibility_outline(max_elements: int = 1400, max_text_chars: int = 50_000) -> dict:
    """Read the active page through Chrome's macOS accessibility tree.

    This keeps authenticated pages readable when Chrome's optional
    "JavaScript from Apple Events" setting is off. It intentionally targets
    AXWebArea descendants so tab titles, bookmarks and toolbar controls do not
    pollute the page text.
    """
    limit = max(1, min(int(max_elements), 2000))
    script = f'''
tell application "System Events"
  tell process "Google Chrome"
    if (count of windows) = 0 then return "NO_WINDOW"
    set allItems to entire contents of front window
    set pageArea to missing value
    repeat with el in allItems
      try
        if (role of el as text) is "AXWebArea" then
          set pageArea to el
          exit repeat
        end if
      end try
    end repeat
    if pageArea is missing value then return "NO_WEB_AREA"
    set pageItems to entire contents of pageArea
    set outputLines to {{}}
    set collected to 0
    repeat with el in pageItems
      if collected >= {limit} then exit repeat
      set roleName to ""
      set labelName to ""
      try
        set roleName to role of el as text
      end try
      if roleName is "AXStaticText" or roleName is "AXHeading" or roleName is "AXButton" or roleName is "AXLink" or roleName is "AXCheckBox" or roleName is "AXRadioButton" or roleName is "AXTextField" then
        try
          set labelName to name of el as text
        end try
        if labelName is "" or labelName is "missing value" then
          try
            set labelName to value of el as text
          end try
        end if
        if labelName is "" or labelName is "missing value" then
          try
            set labelName to description of el as text
          end try
        end if
        if labelName is not "" and labelName is not "missing value" then
          set labelName to my replaceText(labelName, return, " ")
          set labelName to my replaceText(labelName, linefeed, " ")
          set labelName to my replaceText(labelName, tab, " ")
          set end of outputLines to roleName & tab & labelName
          set collected to collected + 1
        end if
      end if
    end repeat
    set AppleScript's text item delimiters to linefeed
    set outputText to outputLines as text
    set AppleScript's text item delimiters to ""
    return outputText
  end tell
end tell

on replaceText(sourceText, oldText, newText)
  set AppleScript's text item delimiters to oldText
  set textParts to text items of sourceText
  set AppleScript's text item delimiters to newText
  set resultText to textParts as text
  set AppleScript's text item delimiters to ""
  return resultText
end replaceText
'''
    result = run_osascript(script)
    if result.returncode != 0:
        error = automation_error(result)
        return {"ok": False, "error": error.get("error", result.stderr.strip())}
    raw = result.stdout.strip()
    if raw in {"NO_WINDOW", "NO_WEB_AREA", ""}:
        return {"ok": False, "error": raw.lower() or "empty_accessibility_outline"}

    headings: list[str] = []
    actions: list[str] = []
    text_parts: list[str] = []
    seen_text: set[str] = set()
    action_roles = {"AXButton", "AXLink", "AXCheckBox", "AXRadioButton", "AXTextField"}
    for line in raw.splitlines():
        role, separator, label = line.partition("\t")
        if not separator:
            label = role
            role = ""
        label = re.sub(r"\s+", " ", label).strip()
        if not label:
            continue
        if role == "AXHeading" and label not in headings and len(headings) < 60:
            headings.append(label[:240])
        if role in action_roles and label not in actions and len(actions) < 100:
            actions.append(label[:240])
        if label not in seen_text:
            seen_text.add(label)
            text_parts.append(label)

    full_text = "\n".join(text_parts)
    return {
        "ok": True,
        "headings": headings,
        "actions": actions,
        "text": full_text[:max_text_chars],
        "textTruncated": len(full_text) > max_text_chars or len(raw.splitlines()) >= limit,
        "contentSource": "authenticated_chrome_accessibility",
    }


def authenticated_page_outline(title: str = "", url: str = "") -> dict:
    dom = page_outline()
    if dom.get("ok"):
        return dom
    accessibility = chrome_accessibility_outline()
    if accessibility.get("ok"):
        accessibility.setdefault("title", title)
        accessibility.setdefault("url", url)
        accessibility["javascriptAvailable"] = False
        return accessibility
    return {
        "ok": False,
        "error": accessibility.get("error") or dom.get("error") or "authenticated_content_unavailable",
        "javascriptError": dom.get("error"),
    }


def chrome_front_window_bounds():
    """Return Chrome's front-window bounds without requiring Accessibility access."""
    script = '''
tell application "Google Chrome"
  if it is not running then return "NO_CHROME"
  if (count of windows) = 0 then return "NO_WINDOW"
  activate
  delay 0.2
  set windowBounds to bounds of front window
  return (item 1 of windowBounds as text) & "|||" & (item 2 of windowBounds as text) & "|||" & (item 3 of windowBounds as text) & "|||" & (item 4 of windowBounds as text)
end tell
'''
    result = run_osascript(script)
    if result.returncode != 0:
        return None
    try:
        left, top, right, bottom = (int(value.strip()) for value in result.stdout.strip().split("|||"))
        width = right - left
        height = bottom - top
        if width < 100 or height < 100:
            return None
        return left, top, width, height
    except (TypeError, ValueError):
        return None


def cleanup_old_snapshots(directory: Path, max_age_seconds: float = 2 * 24 * 60 * 60) -> None:
    cutoff = time.time() - max_age_seconds
    for candidate in directory.glob("chrome-*"):
        try:
            if candidate.is_file() and candidate.stat().st_mtime < cutoff:
                candidate.unlink()
        except OSError:
            continue


def capture_chrome_region(bounds, suffix: str = "") -> dict:
    """Capture a Chrome region locally; never send pixels to an external service."""
    directory = snapshot_cache_dir()
    directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    cleanup_old_snapshots(directory)
    token = f"{int(time.time() * 1000)}-{os.getpid()}{suffix}"
    png_path = directory / f"chrome-{token}.png"
    jpg_path = directory / f"chrome-{token}.jpg"
    left, top, width, height = bounds
    result = _run_screencapture(str(png_path), region=f"{left},{top},{width},{height}")
    if result.returncode != 0 or not png_path.is_file() or png_path.stat().st_size == 0:
        try:
            png_path.unlink()
        except OSError:
            pass
        return {
            "ok": False,
            "error": result.stderr.strip() or "screen_recording_permission_required",
            "hint": (
                f"Autorisez {app_display_name()} dans Réglages Système → Confidentialité et sécurité → "
                "Enregistrement de l’écran. Bob Work et Bob Work-test sont distincts."
            ),
        }

    # Keep persisted task events small: a 1100 px JPEG is ample for the card.
    sips = shutil.which("sips") or "/usr/bin/sips"
    if Path(sips).exists():
        converted = subprocess.run(
            [sips, "-Z", "1100", "-s", "format", "jpeg", "-s", "formatOptions", "68", str(png_path), "--out", str(jpg_path)],
            capture_output=True,
            text=True,
            check=False,
        )
        if converted.returncode == 0 and jpg_path.is_file() and jpg_path.stat().st_size > 0:
            try:
                png_path.unlink()
            except OSError:
                pass
            return {"ok": True, "path": str(jpg_path)}
    return {"ok": True, "path": str(png_path)}


def capture_chrome_window() -> dict:
    """Capture the visible Chrome window locally."""
    bounds = chrome_front_window_bounds()
    if not bounds:
        return {"ok": False, "error": "chrome_window_bounds_unavailable"}
    return capture_chrome_region(bounds)


def _viewport_bounds(window_bounds, outline: dict):
    viewport = outline.get("viewport") if isinstance(outline.get("viewport"), dict) else {}
    inner_width = int(viewport.get("width") or 0)
    inner_height = int(viewport.get("height") or 0)
    outer_width = int(viewport.get("outerWidth") or 0)
    outer_height = int(viewport.get("outerHeight") or 0)
    left, top, window_width, window_height = window_bounds
    if min(inner_width, inner_height, outer_width, outer_height) <= 0:
        return None
    # AppleScript window bounds and browser JS dimensions are both expressed
    # in logical screen points. Chrome's horizontal frame is symmetric; its
    # title bar and toolbar sit above the page viewport.
    x_inset = max(0, round((window_width - inner_width) / 2))
    y_inset = max(0, window_height - inner_height)
    width = min(inner_width, window_width - x_inset)
    height = min(inner_height, window_height - y_inset)
    if width < 100 or height < 100:
        return None
    return left + x_inset, top + y_inset, width, height


def capture_full_page_segments(outline: dict, max_segments: int = 12) -> dict:
    """Capture a full document by scrolling the authenticated Chrome tab."""
    window_bounds = chrome_front_window_bounds()
    if not window_bounds:
        return {"ok": False, "error": "chrome_window_bounds_unavailable"}
    viewport_bounds = _viewport_bounds(window_bounds, outline)
    document = outline.get("document") if isinstance(outline.get("document"), dict) else {}
    viewport = outline.get("viewport") if isinstance(outline.get("viewport"), dict) else {}
    scroll = outline.get("scroll") if isinstance(outline.get("scroll"), dict) else {}
    page_height = int(document.get("height") or 0)
    viewport_height = int(viewport.get("height") or 0)
    original_x = int(scroll.get("x") or 0)
    original_y = int(scroll.get("y") or 0)
    if not viewport_bounds or page_height <= 0 or viewport_height <= 0:
        visible = capture_chrome_window()
        if visible.get("ok"):
            return {
                "ok": True,
                "paths": [visible["path"]],
                "fullPage": False,
                "captureScope": "visible_chrome_window",
            }
        return visible

    max_scroll = max(0, page_height - viewport_height)
    positions = list(range(0, max_scroll + 1, viewport_height))
    if not positions or positions[-1] != max_scroll:
        positions.append(max_scroll)
    segment_limit = max(1, min(int(max_segments or 12), 20))
    truncated = len(positions) > segment_limit
    positions = positions[:segment_limit]
    paths: list[str] = []
    errors: list[str] = []
    try:
        for index, position in enumerate(positions):
            moved = chrome_execute_js(
                f"window.scrollTo({original_x},{position});JSON.stringify({{x:window.scrollX||0,y:window.scrollY||0}})"
            )
            if not moved.get("ok"):
                errors.append(str(moved.get("error") or "scroll_failed"))
                break
            time.sleep(0.18)
            captured = capture_chrome_region(viewport_bounds, suffix=f"-{index + 1}")
            if not captured.get("ok"):
                errors.append(str(captured.get("error") or "capture_failed"))
                break
            paths.append(str(captured["path"]))
    finally:
        chrome_execute_js(f"window.scrollTo({original_x},{original_y});''")

    if not paths:
        return {"ok": False, "error": errors[0] if errors else "full_page_capture_failed"}
    return {
        "ok": True,
        "paths": paths,
        "positions": positions[: len(paths)],
        "fullPage": not truncated and len(paths) == len(positions),
        "truncated": truncated,
        "captureScope": "full_page_segments",
        **({"warnings": errors} if errors else {}),
    }


def chrome_capture_page(include_screenshots: bool = True, max_segments: int = 12) -> dict:
    require_macos()
    require_visible_chrome_intent()
    tab = chrome_read_front_tab()
    if not tab.get("ok"):
        return tab

    payload = dict(tab)
    if not include_screenshots:
        payload["captureScope"] = "content_only"
        return payload

    if payload.get("contentSource") == "authenticated_chrome_dom":
        captured = capture_full_page_segments(payload, max_segments=max_segments)
    else:
        captured = capture_chrome_window()
        if captured.get("ok"):
            captured = {
                "ok": True,
                "paths": [captured["path"]],
                "fullPage": False,
                "captureScope": "visible_chrome_window",
            }
    if captured.get("ok"):
        paths = [str(path) for path in captured.get("paths", []) if path]
        payload["screenshot_paths"] = paths
        payload["screenshotCount"] = len(paths)
        if paths:
            payload["screenshot_path"] = paths[0]
        payload["fullPageScreenshot"] = bool(captured.get("fullPage"))
        payload["captureScope"] = captured.get("captureScope")
        payload["screenshotTruncated"] = bool(captured.get("truncated"))
        if captured.get("warnings"):
            payload["captureWarnings"] = captured["warnings"]
    else:
        payload["screenshotError"] = captured.get("error", "capture_failed")
        if captured.get("hint"):
            payload["screenshotHint"] = captured["hint"]
    return payload


_SANDBOX_PRIVATE_NET_MSG = (
    "Cette action est bloquée par les limitations de la sandbox Bob Work : "
    "pas d’accès au réseau local, aux adresses privées ni aux métadonnées cloud."
)


def _is_blocked_private_host(hostname: str) -> bool:
    host = hostname.lower().rstrip(".")
    if host == "localhost" or host.endswith(".local"):
        return True
    if host in {"metadata.google.internal", "metadata.google"}:
        return True
    try:
        ip = ipaddress.ip_address(host)
    except ValueError:
        return False
    return (
        ip.is_private
        or ip.is_loopback
        or ip.is_link_local
        or ip.is_reserved
        or ip.is_multicast
        or not ip.is_global
    )


def validate_background_url(url: str) -> str:
    parsed = urlsplit(url.strip())
    if parsed.scheme not in {"http", "https"} or not parsed.hostname:
        raise ValueError("url must be a public http(s) URL")
    hostname = parsed.hostname.lower().rstrip(".")
    if _is_blocked_private_host(hostname):
        raise ValueError(_SANDBOX_PRIVATE_NET_MSG)
    try:
        addresses = socket.getaddrinfo(hostname, parsed.port or (443 if parsed.scheme == "https" else 80))
    except socket.gaierror as error:
        raise ValueError(f"hostname resolution failed: {error}") from error
    for address in addresses:
        ip = ipaddress.ip_address(address[4][0].split("%", 1)[0])
        if (
            ip.is_private
            or ip.is_loopback
            or ip.is_link_local
            or ip.is_reserved
            or ip.is_multicast
            or not ip.is_global
        ):
            raise ValueError(_SANDBOX_PRIVATE_NET_MSG)
    return parsed.geturl()


class SafeBackgroundRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, fp, code, message, headers, new_url):
        return super().redirect_request(
            request,
            fp,
            code,
            message,
            headers,
            validate_background_url(new_url),
        )


class SameHostAuthenticatedRedirectHandler(SafeBackgroundRedirectHandler):
    def __init__(self, hostname: str):
        super().__init__()
        self.hostname = hostname.lower()

    def redirect_request(self, request, fp, code, message, headers, new_url):
        validated = validate_background_url(new_url)
        redirected_host = (urlsplit(validated).hostname or "").lower()
        if redirected_host != self.hostname:
            raise urllib.error.HTTPError(
                validated,
                403,
                "Authenticated Chrome cookies cannot follow a cross-host redirect",
                headers,
                fp,
            )
        return super().redirect_request(request, fp, code, message, headers, validated)


class BackgroundPageParser(HTMLParser):
    SKIPPED = {"script", "style", "noscript", "svg", "template"}
    BLOCKS = {"p", "div", "section", "article", "main", "header", "footer", "li", "br", "tr"}

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.skip_depth = 0
        self.title_depth = 0
        self.heading_tag = ""
        self.action_tag = ""
        self.title_parts: list[str] = []
        self.heading_parts: list[str] = []
        self.action_parts: list[str] = []
        self.headings: list[str] = []
        self.actions: list[str] = []
        self.text_parts: list[str] = []

    @staticmethod
    def compact(value: str, limit: int = 160) -> str:
        return re.sub(r"\s+", " ", value).strip()[:limit]

    def handle_starttag(self, tag: str, attrs):
        tag = tag.lower()
        if tag in self.SKIPPED:
            self.skip_depth += 1
            return
        if self.skip_depth:
            return
        if tag == "title":
            self.title_depth += 1
        elif tag in {"h1", "h2", "h3"} and not self.heading_tag:
            self.heading_tag = tag
            self.heading_parts = []
        elif tag in {"a", "button"} and not self.action_tag:
            self.action_tag = tag
            self.action_parts = []
        if tag in self.BLOCKS:
            self.text_parts.append("\n")

    def handle_endtag(self, tag: str):
        tag = tag.lower()
        if self.skip_depth:
            if tag in self.SKIPPED:
                self.skip_depth -= 1
            return
        if tag == "title" and self.title_depth:
            self.title_depth -= 1
        if tag == self.heading_tag:
            heading = self.compact(" ".join(self.heading_parts), 100)
            if heading and heading not in self.headings and len(self.headings) < 12:
                self.headings.append(heading)
            self.heading_tag = ""
            self.heading_parts = []
        if tag == self.action_tag:
            action = self.compact(" ".join(self.action_parts), 80)
            if action and action not in self.actions and len(self.actions) < 12:
                self.actions.append(action)
            self.action_tag = ""
            self.action_parts = []
        if tag in self.BLOCKS:
            self.text_parts.append("\n")

    def handle_data(self, data: str):
        if self.skip_depth:
            return
        value = self.compact(data, 500)
        if not value:
            return
        self.text_parts.append(value)
        if self.title_depth:
            self.title_parts.append(value)
        if self.heading_tag:
            self.heading_parts.append(value)
        if self.action_tag:
            self.action_parts.append(value)

    def snapshot(self, max_text_chars: int = 12_000, preserve_blocks: bool = False) -> dict:
        if preserve_blocks:
            lines = []
            for line in " ".join(self.text_parts).splitlines():
                compacted = self.compact(line, max_text_chars)
                if compacted and (not lines or compacted != lines[-1]):
                    lines.append(compacted)
            text = "\n".join(lines)[:max_text_chars]
        else:
            text = self.compact(" ".join(self.text_parts), max_text_chars)
        return {
            "title": self.compact(" ".join(self.title_parts), 180),
            "headings": self.headings,
            "actions": self.actions,
            "text": text,
        }


def fetch_background_url(
    url: str,
    *,
    extra_headers: dict | None = None,
    fetch_mode: str = "background",
    max_bytes: int = 2_000_000,
    max_text_chars: int = 12_000,
    save_html: bool = False,
) -> dict:
    requested_url = validate_background_url(url)
    request_headers = {
        "User-Agent": "BobWork/0.1 (background research; contact: local-user)",
        "Accept": "text/html,application/json,text/plain,application/xml;q=0.9,*/*;q=0.5",
    }
    request_headers.update(extra_headers or {})
    request = urllib.request.Request(
        requested_url,
        headers=request_headers,
    )
    hostname = (urlsplit(requested_url).hostname or "").lower()
    redirect_handler = (
        SameHostAuthenticatedRedirectHandler(hostname)
        if fetch_mode == "authenticated_chrome_session"
        else SafeBackgroundRedirectHandler()
    )
    opener = urllib.request.build_opener(redirect_handler)
    try:
        with opener.open(request, timeout=18) as response:
            final_url = validate_background_url(response.geturl())
            content_type = response.headers.get_content_type().lower()
            charset = response.headers.get_content_charset() or "utf-8"
            body = response.read(max_bytes + 1)
            truncated = len(body) > max_bytes
            body = body[:max_bytes]
            status = getattr(response, "status", 200)
    except urllib.error.HTTPError as error:
        return {
            "ok": False,
            "requested_url": requested_url,
            "url": error.geturl() or requested_url,
            "status": error.code,
            "error": f"HTTP {error.code}: {error.reason}",
            "fetch_mode": fetch_mode,
            "opened": False,
        }
    except urllib.error.URLError as error:
        return {
            "ok": False,
            "requested_url": requested_url,
            "url": requested_url,
            "error": str(error.reason),
            "fetch_mode": fetch_mode,
            "opened": False,
        }

    decoded = body.decode(charset, errors="replace")
    title = urlsplit(final_url).hostname or final_url
    headings: list[str] = []
    actions: list[str] = []
    if content_type == "text/html" or decoded.lstrip().lower().startswith(("<!doctype html", "<html")):
        parser = BackgroundPageParser()
        parser.feed(decoded)
        outline = parser.snapshot(
            max_text_chars=max_text_chars,
            preserve_blocks=fetch_mode == "authenticated_chrome_session",
        )
        title = outline["title"] or title
        headings = outline["headings"]
        actions = outline["actions"]
        text = outline["text"]
    elif content_type == "application/json" or decoded.lstrip().startswith(("{", "[")):
        try:
            text = json.dumps(json.loads(decoded), ensure_ascii=False, indent=2)[:max_text_chars]
        except json.JSONDecodeError:
            text = decoded[:max_text_chars]
    else:
        text = re.sub(r"\s+", " ", decoded).strip()[:max_text_chars]

    content_path = ""
    if save_html and content_type == "text/html":
        directory = authenticated_page_cache_dir()
        directory.mkdir(parents=True, exist_ok=True, mode=0o700)
        cleanup_old_snapshots(directory)
        digest = hashlib.sha256(final_url.encode("utf-8")).hexdigest()[:20]
        destination = directory / f"chrome-auth-{digest}.html"
        destination.write_bytes(body)
        destination.chmod(0o600)
        content_path = str(destination)

    return {
        "ok": True,
        "requested_url": requested_url,
        "url": final_url,
        "title": title,
        "headings": headings,
        "actions": actions,
        "text": text,
        "status": status,
        "content_type": content_type,
        "truncated": truncated,
        "fetch_mode": fetch_mode,
        "opened": False,
        "snapshot": True,
        **({"content_path": content_path} if content_path else {}),
    }


def fetch_with_chrome_session(url: str) -> dict:
    try:
        candidates = chrome_cookie_headers(url)
    except Exception as error:  # noqa: BLE001 — return a safe diagnostic, never cookie material
        return {
            "ok": False,
            "url": url,
            "error": str(error),
            "fetch_mode": "authenticated_chrome_session",
            "opened": False,
        }
    if not candidates:
        return {
            "ok": False,
            "url": url,
            "error": "no_matching_chrome_cookies",
            "fetch_mode": "authenticated_chrome_session",
            "opened": False,
        }
    last_result: dict = {}
    for candidate in candidates:
        result = fetch_background_url(
            url,
            extra_headers={
                "Cookie": candidate["cookie"],
                "User-Agent": (
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
                    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140 Safari/537.36"
                ),
            },
            fetch_mode="authenticated_chrome_session",
            max_bytes=8_000_000,
            max_text_chars=200_000,
            save_html=True,
        )
        result["chromeProfile"] = candidate["profile"]
        result["chromeCookieCount"] = candidate["count"]
        if result.get("ok"):
            result["contentSource"] = "authenticated_chrome_cookies"
            return result
        last_result = result
    return last_result


def browser_snapshot(arguments: dict) -> dict:
    """Fetch in the background, optionally with explicit Chrome-session reuse."""
    url = str(arguments.get("url") or "")
    if bool(arguments.get("use_chrome_session", False)):
        return fetch_with_chrome_session(url)
    return fetch_background_url(url)


def handle_call(name: str, arguments: dict) -> dict:
    if name == "chrome_open_url":
        payload = chrome_open_url(str(arguments.get("url", "")))
    elif name == "chrome_read_front_tab":
        payload = chrome_read_front_tab()
    elif name == "chrome_list_tabs":
        payload = chrome_list_tabs()
    elif name == "chrome_activate_tab":
        payload = chrome_activate_tab(
            int(arguments.get("window_index", 0)),
            int(arguments.get("tab_index", 0)),
        )
    elif name == "chrome_navigate":
        payload = chrome_navigate(str(arguments.get("url", "")))
    elif name == "chrome_execute_js":
        payload = chrome_execute_js(str(arguments.get("script", "")))
    elif name == "chrome_capture_page":
        payload = chrome_capture_page(
            include_screenshots=bool(arguments.get("include_screenshots", True)),
            max_segments=int(arguments.get("max_segments", 12)),
        )
    elif name in {"web_fetch", "browser_snapshot"}:
        payload = browser_snapshot(arguments)
    else:
        raise KeyError(name)
    return {
        "content": [{"type": "text", "text": json.dumps(payload, ensure_ascii=False)}],
        "structuredContent": payload,
        "isError": False,
    }


for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    request = json.loads(line)
    request_id = request.get("id")
    method = request.get("method")
    params = request.get("params") or {}

    if method == "initialize":
        send(
            request_id,
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}, "resources": {}},
                "serverInfo": {"name": "bob-work-chrome-control", "version": "1.6.0"},
            },
        )
    elif method == "tools/list":
        send(request_id, {"tools": TOOLS})
    elif method == "resources/list":
        send(request_id, {"resources": [{"uri": "ui://bob-work/chrome-tabs.html", "name": "Onglets Chrome", "mimeType": "text/html;profile=mcp-app"}]})
    elif method == "resources/read":
        if params.get("uri") != "ui://bob-work/chrome-tabs.html":
            send_error(request_id, "Unknown UI resource", -32002)
        else:
            try:
                html = Path(__file__).with_name("chrome-tabs.html").read_text(encoding="utf-8")
                send(request_id, {"contents": [{"uri": params["uri"], "mimeType": "text/html;profile=mcp-app", "text": html, "_meta": {"ui": {"csp": {}, "prefersBorder": True}}}]})
            except OSError:
                send_error(request_id, "Chrome MCP App resource is missing; restart Bob Work")
    elif method == "tools/call":
        tool_name = params.get("name")
        arguments = params.get("arguments") or {}
        try:
            send(request_id, handle_call(tool_name, arguments))
        except Exception as error:  # noqa: BLE001
            send_error(request_id, str(error))
    elif method == "notifications/initialized":
        continue
    elif request_id is not None:
        send_error(request_id, f"Unsupported method: {method}", -32601)
