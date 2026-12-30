#!/usr/bin/env python3
"""Hash every local input that can change the macOS release bundle."""

from __future__ import annotations

import hashlib
import os
import subprocess
import sys
from pathlib import Path


EXCLUDED_DIRS = {
    ".build",
    ".git",
    "__pycache__",
    "coverage",
    "dist",
    "node_modules",
    "target",
}

BUILD_ENV_NAMES = {
    "MACOSX_DEPLOYMENT_TARGET",
    "NODE_ENV",
    "RUSTFLAGS",
}
BUILD_ENV_PREFIXES = ("CARGO_PROFILE_RELEASE_", "TAURI_", "VITE_")
TOOL_COMMANDS = (("node", "--version"), ("pnpm", "--version"), ("rustc", "-vV"), ("cargo", "-V"))


def iter_files(root: Path):
    for directory, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(name for name in dirnames if name not in EXCLUDED_DIRS)
        base = Path(directory)
        for filename in sorted(filenames):
            path = base / filename
            if path.is_file() and not path.is_symlink():
                yield path


def main() -> int:
    app_dir = Path(sys.argv[1]).resolve()
    workspace_dir = app_dir.parents[1]
    candidates = [app_dir, workspace_dir / "packages"]
    for name in (".nvmrc", "package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"):
        path = workspace_dir / name
        if path.is_file():
            candidates.append(path)

    files = []
    for candidate in candidates:
        files.extend(iter_files(candidate) if candidate.is_dir() else [candidate])
    files = sorted(set(files), key=lambda path: path.as_posix())

    digest = hashlib.sha256()
    for command in TOOL_COMMANDS:
        output = subprocess.check_output(command, text=True).strip()
        digest.update(f"tool:{command[0]}\0{output}\0".encode())
    for name, value in sorted(os.environ.items()):
        if name in BUILD_ENV_NAMES or name.startswith(BUILD_ENV_PREFIXES):
            digest.update(f"env:{name}\0{value}\0".encode())
    for path in files:
        relative = path.relative_to(workspace_dir)
        content = path.read_bytes()
        digest.update(relative.as_posix().encode())
        digest.update(b"\0")
        digest.update(len(content).to_bytes(8, "little"))
        digest.update(content)
    print(digest.hexdigest())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
