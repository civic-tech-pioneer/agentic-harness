#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/../../../.." && pwd)
case_name=${1:-role_capacity}
if [[ "$case_name" != role_capacity && "$case_name" != role_stop ]]; then
  echo "unknown production case: $case_name" >&2
  exit 2
fi
watane_src=${WATANE_SRC:-$root/../watane}
if [ ! -d "$watane_src" ]; then
  echo "NOT RUN: Watane source checkout missing: $watane_src" >&2
  exit 2
fi
watane=$(cd "$watane_src" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cargo build --manifest-path "$root/kernel/Cargo.toml" --release --target wasm32-wasip2 -p agent-mod
cargo build --manifest-path "$root/provider/logic/Cargo.toml" --release --target wasm32-wasip2
target_dir() {
  cargo metadata --manifest-path "$1" --no-deps --format-version 1 |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])'
}
mkdir -p "$tmp/agent" "$tmp/claude-code" "$tmp/check/src"
cp -R "$root/kernel/wasm/"{mod.toml,deps.json,wit} "$tmp/agent"
cp "$(target_dir "$root/kernel/Cargo.toml")/wasm32-wasip2/release/agent_mod.wasm" "$tmp/agent/logic.wasm"
cp -R "$root/provider/"{mod.toml,wit} "$tmp/claude-code"
cp "$(target_dir "$root/provider/logic/Cargo.toml")/wasm32-wasip2/release/claude_code.wasm" "$tmp/claude-code/logic.wasm"
if [[ "$case_name" == role_stop ]]; then
  mkdir -p "$tmp/never-interrupt/src" "$tmp/claude-code-never"
  cp -R "$root/provider/wit" "$tmp/never-interrupt/wit"
  cp "$root/kernel/wasm/tests/production/never_interrupt.rs" "$tmp/never-interrupt/src/lib.rs"
  cat > "$tmp/never-interrupt/Cargo.toml" <<'TOML'
[package]
name = "never-interrupt"
version = "0.0.0"
edition = "2024"
[lib]
crate-type = ["cdylib"]
[dependencies]
wit-bindgen = { version = "0.63", features = ["async-spawn", "inter-task-wakeup"] }
TOML
  cargo build --manifest-path "$tmp/never-interrupt/Cargo.toml" --release --target wasm32-wasip2
  cp -R "$root/provider/"{mod.toml,wit} "$tmp/claude-code-never"
  cp "$tmp/never-interrupt/target/wasm32-wasip2/release/never_interrupt.wasm" "$tmp/claude-code-never/logic.wasm"
fi
cp "$root/kernel/wasm/tests/production/$case_name.rs" "$tmp/check/src/main.rs"
python3 - "$watane" >"$tmp/check/Cargo.toml" <<'PY'
import json
from pathlib import Path
import sys
watane = Path(sys.argv[1])
print('''[package]
name = "agent-role-capacity-test"
version = "0.0.0"
edition = "2024"

[dependencies]
blake3 = "1"
redb = "4.5"
serde_json = "1"
sha2 = "0.10"
tempfile = "3"
''')
print(f'watane-host = {{ path = {json.dumps(str(watane / "host"))} }}')
PY
cp "$watane/Cargo.lock" "$tmp/check/Cargo.lock"
CARGO_TARGET_DIR="${WATANE_CHECK_TARGET_DIR:-$watane/target}" cargo run --manifest-path "$tmp/check/Cargo.toml" -- \
  "$tmp/agent" "$tmp/claude-code" "$watane/host/tests/fixtures/mods/echo" "$watane/target/debug/fake-claude" "${tmp}/claude-code-never"
