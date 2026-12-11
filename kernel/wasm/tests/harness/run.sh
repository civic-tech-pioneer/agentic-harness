#!/usr/bin/env bash
# The Harness exposes client calls and subscriptions. Add an adapter to the disposable
# component so the contract steps can invoke the production host-only timer callback.
# WATANE_SRC locates the Watane source checkout for the Harness request assertions.
set -euo pipefail
kernel=$(cd "$(dirname "$0")/../../.." && pwd)
watane_src=${WATANE_SRC:-$kernel/../../watane}
if [ ! -d "$watane_src" ]; then
  echo "NOT RUN: Watane source checkout missing: $watane_src" >&2
  exit 2
fi
watane=$(cd "$watane_src" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/kernel/wasm" "$tmp/agent/tests"
cp -R "$kernel/"{Cargo.toml,Cargo.lock,src} "$tmp/kernel"
cp -R "$kernel/wasm/"{Cargo.toml,mod.toml,deps.json,src,wit} "$tmp/kernel/wasm"
cp "$kernel/wasm/tests/harness/timer_probe.rs" "$tmp/kernel/wasm/src"
cat >>"$tmp/kernel/wasm/src/component.rs" <<'RUST'
include!("timer_probe.rs");
RUST
python3 - "$tmp/kernel/wasm/wit/world.wit" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
world = path.read_text()
path.write_text(world.replace("world agent {", """interface timer-probe {
  session-firing-keeps-pause: async func() -> bool;
  seed-drain-owed: async func();
  drain-owed: async func() -> bool;
}

world agent {
  export timer-probe;""", 1))

PY
CARGO_TARGET_DIR="${WATANE_PROBE_TARGET_DIR:-$tmp/target}" cargo build --manifest-path "$tmp/kernel/Cargo.toml" --release --target wasm32-wasip2 -p agent-mod
cp -R "$tmp/kernel/wasm/"{mod.toml,deps.json,wit} "$tmp/agent"
cp "${WATANE_PROBE_TARGET_DIR:-$tmp/target}/wasm32-wasip2/release/agent_mod.wasm" "$tmp/agent/logic.wasm"
cat >"$tmp/agent/tests/default.json" <<'JSON'
{"steps":[{"call":"timer-probe.session-firing-keeps-pause","returns":false}]}
JSON
# The owner-origin branch is exercised by native s180 timer tests. Watane 0.2
# contract fakes do not override a host-owned `timers.firing-origin` import.
WATANE_HOME="$tmp/home" WATANE_DEV_CACHE="$tmp/cache" watane-dev test --json --dir "$tmp/agent"

# The JSON runner checks return values. Use the same Harness API to assert
# transaction guarded owed-work drain on real methods. Watane 0.2 stages
# async timers in the task frame, so Harness Outcome.requests does not expose
# those timer requests; native s180 and the production host fixture cover origin.
mkdir -p "$tmp/check/src"
cp "$kernel/wasm/tests/harness/client_guard.rs" "$tmp/check/src/main.rs"
python3 - "$watane" >"$tmp/check/Cargo.toml" <<'PYTHON'
import json
import sys
from pathlib import Path

print("""[package]
name = "agent-client-guard-test"
version = "0.0.0"
edition = "2024"

[dependencies]
serde_json = "1"
""")
print(f"watane-host = {{ path = {json.dumps(str(Path(sys.argv[1]) / 'host'))} }}")
PYTHON
cp "$watane/Cargo.lock" "$tmp/check/Cargo.lock"
CARGO_TARGET_DIR="${WATANE_CHECK_TARGET_DIR:-$watane/target}" cargo run --manifest-path "$tmp/check/Cargo.toml" -- "$tmp/agent"
