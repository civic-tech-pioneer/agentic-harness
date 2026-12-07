#!/usr/bin/env bash
# Compatibility wrapper for the installed-app journey. Its stdout is only the agent link.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
"$root/factory/release.sh" "$@" --loopback | awk '$1 == "agent" { print $3 }'
