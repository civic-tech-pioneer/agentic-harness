#!/bin/sh
# S421: the Watane that installed-agent CI builds must embed the host WIT our four copies carry,
# or its `watane-dev add --release` of claude-code fails "provider dependency differs" (PR #276 run).
root=${1:-$(cd "$(dirname "$0")/.." && pwd)}
host_want=$(sed -n 's/^host_want=//p' "$root/factory/check-host-wit.sh")
accounts_want=$(sed -n 's/^accounts_want=//p' "$root/factory/check-host-wit.sh")
ref=$(sed -n 's/^ *ref: *\([0-9a-f]\{40\}\).*/\1/p' "$root/.github/workflows/installed-agent.yml" | head -1)
[ -n "$host_want" ] && [ -n "$accounts_want" ] && [ -n "$ref" ] || { echo "cannot read WIT hashes or ref" >&2; exit 2; }
download=$(mktemp)
trap 'rm -f "$download"' EXIT
for name in host accounts; do
  case $name in
    host) want=$host_want ;;
    accounts) want=$accounts_want ;;
  esac
  if ! curl -fsSL "https://raw.githubusercontent.com/civic-tech-pioneer/watane/$ref/host/wit/v0.2.0/$name.wit" -o "$download"; then
    echo "fetch failed: Watane $ref $name.wit" >&2
    exit 1
  fi
  got=$(sha256sum "$download" | cut -d' ' -f1)
  if [ "$got" != "$want" ]; then
    echo "installed-agent.yml builds Watane $ref, whose $name.wit is sha256 $got; our copies are $want" >&2
    exit 1
  fi
done
echo "installed-agent's Watane carries our host WIT copies"
