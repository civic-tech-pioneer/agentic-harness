#!/bin/sh
# S421: the Watane that installed-agent CI builds must embed the host WIT our four copies carry,
# or its `watane-dev add --release` of claude-code fails "provider dependency differs" (PR #276 run).
root=${1:-$(cd "$(dirname "$0")/.." && pwd)}
want=$(sed -n 's/^want=//p' "$root/factory/check-host-wit.sh")
ref=$(sed -n 's/^ *ref: *\([0-9a-f]\{40\}\).*/\1/p' "$root/.github/workflows/installed-agent.yml" | head -1)
[ -n "$want" ] && [ -n "$ref" ] || { echo "cannot read want or ref" >&2; exit 2; }
got=$(curl -fsSL "https://raw.githubusercontent.com/civic-tech-pioneer/watane/$ref/host/wit/host.wit" | sha256sum | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
  echo "installed-agent.yml builds Watane $ref, whose host.wit is sha256 $got; our copies are $want" >&2
  exit 1
fi
echo "installed-agent's Watane carries our host WIT"
