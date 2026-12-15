#!/usr/bin/env bash
set -euo pipefail
root=${1:-$(cd "$(dirname "$0")/.." && pwd)}
grep -q 'S546 R1.2' "$root/design/console/TECHNICAL.md" || { echo "S546 R1.2 missing from TECHNICAL 18" >&2; exit 1; }
awk '/^## 17\./{s=1} /^## 19\./{s=0} s && /S546 R1.2/{f=1} END{exit f}' "$root/design/TECHNICAL.md" || { echo "S546 R1.2 sits in TECHNICAL 17" >&2; exit 1; }
