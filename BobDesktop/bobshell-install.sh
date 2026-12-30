#!/usr/bin/env bash
# Manual first-install bootstrap. Versioned updates and rollback belong to
# Settings > IBM Bob in Bob Work; do not overwrite an existing external CLI.
set -euo pipefail

manager=""
version=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --package-manager|--pm)
            [[ $# -ge 2 ]] || { echo "Missing package manager" >&2; exit 2; }
            manager="$2"; shift 2 ;;
        --version|-v)
            [[ $# -ge 2 ]] || { echo "Missing version" >&2; exit 2; }
            version="$2"; shift 2 ;;
        --help|-h)
            echo "Usage: $0 [--pm npm|pnpm|yarn] [--version X.Y.Z]"
            echo "For updates and rollback, use Bob Work > Settings > IBM Bob."
            exit 0 ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
done
command -v node >/dev/null || { echo "Install Node.js 24 or later first." >&2; exit 1; }
node -e 'if (Number(process.versions.node.split(".")[0]) < 24) process.exit(1)' || {
    echo "Node.js 24 or later is required." >&2; exit 1;
}
if command -v bob >/dev/null; then
    echo "Bob Shell is already installed. Use Bob Work > Settings > IBM Bob to update it while retaining the previous version." >&2
    exit 1
fi
if [[ -z "$manager" ]]; then
    for candidate in npm pnpm yarn; do
        if command -v "$candidate" >/dev/null; then manager="$candidate"; break; fi
    done
fi
case "$manager" in npm|pnpm|yarn) ;; *) echo "Select npm, pnpm or yarn." >&2; exit 2 ;; esac
command -v "$manager" >/dev/null || { echo "$manager is not installed." >&2; exit 1; }
if [[ -z "$version" ]]; then
    version="$(node --input-type=module -e '
        const response = await fetch("https://registry.npmjs.org/@ibm%2fbob/latest", { signal: AbortSignal.timeout(25000) });
        if (!response.ok) throw new Error("Cannot reach the official registry");
        const release = await response.json();
        if (release.name !== "@ibm/bob" || !/^\d+\.\d+\.\d+$/.test(release.version)) throw new Error("Invalid Bob release");
        process.stdout.write(release.version);
    ')"
fi
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Use an exact stable version, for example 2.2.0." >&2; exit 2; }
package="@ibm/bob@$version"
echo "Installing the official $package package. Existing Bob settings and history are kept."
case "$manager" in
    npm) npm install --registry=https://registry.npmjs.org/ --allow-scripts=@officecli/officecli -g --prefix "$HOME/.local" "$package" ;;
    pnpm) pnpm add --registry=https://registry.npmjs.org/ --allow-build=@officecli/officecli -g "$package" ;;
    yarn) YARN_REGISTRY=https://registry.npmjs.org/ yarn global add "$package" ;;
esac
echo "Installed. For future updates with rollback, use Bob Work > Settings > IBM Bob."
