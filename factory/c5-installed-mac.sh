#!/usr/bin/env bash
# A2 outcome 3, nightly and best effort (human, 2026-12-07): C5's conformance run against the
# kernel and claude-code releases installed from a signed loopback channel in a fresh Watane app.
# It runs `npm run test:installed` in console/ with INSTALLED_C5=1: the release command publishes
# both mods with a test identity on a 127.0.0.1 channel, a fresh app installs them, and the C5
# client, installed in that app, runs the shared assertions with fake Claude answering.
# The console answered-ask journey is explicit-only until watane#626 supplies owner presence.
# No network beyond loopback, no real provider. Exit 0 on pass, non-zero on fail (2: not run);
# the last line printed is the one-line result.
#
# Needs, prepared once while online:
#   WATANE_BIN_DIR  a Watane build directory (v0.1.5-rc.5 or later) holding watane-app built with
#                   feature `driver`, watane-dev and fake-claude
#   console/node_modules (`npm ci --prefix console`), Rust with the wasm32-wasip2 target and the
#   crates of kernel/, provider/ and console/test/host/c5client fetched, and watane-dev's crate
#   allowlist (Watane's `dev/scripts/vendor.sh ~/.cache/watane-dev/vendor`, or WATANE_DEV_VENDOR).
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
name=c5-installed-mac
result() { echo "$name: $1"; exit "$2"; }

[[ $(uname -s) == Darwin ]] || echo "$name: warning: meant for macOS, running on $(uname -s)" >&2
[[ -n ${WATANE_BIN_DIR:-} ]] || result "NOT RUN (set WATANE_BIN_DIR)" 2
for tool in "$WATANE_BIN_DIR/watane-app" "$WATANE_BIN_DIR/watane-dev" "$WATANE_BIN_DIR/fake-claude"; do
  [[ -x $tool ]] || result "NOT RUN ($tool missing)" 2
done
command -v node >/dev/null && command -v npm >/dev/null && command -v cargo >/dev/null \
  || result "NOT RUN (node, npm or cargo missing)" 2
[[ -d $root/console/node_modules ]] || result "NOT RUN (run npm ci --prefix console once)" 2

log=$(mktemp "${TMPDIR:-/tmp}/$name.XXXXXXXX")
# Offline: cargo and npm use what is already fetched; provider keys are not passed on.
env -u ANTHROPIC_API_KEY -u OPENAI_API_KEY \
  CARGO_NET_OFFLINE=true npm_config_offline=true INSTALLED_C5=1 \
  PATH="$WATANE_BIN_DIR:$PATH" \
  npm --prefix "$root/console" run test:installed 2>&1 | tee "$log"
status=${PIPESTATUS[0]}

if [[ $status == 0 ]] && grep -q '^PASS A2-AC5 ' "$log"; then
  rm -f "$log"
  result "PASS (C5 on the installed kernel and claude-code releases)" 0
fi
[[ $status == 0 ]] && status=1
label=FAIL
[[ $status == 2 ]] && label="NOT RUN"
why=$(grep -E '^(NOT RUN|Error|AssertionError)|timed out' "$log" | tail -1)
result "$label (exit $status): ${why:-see $log}; log $log" "$status"
