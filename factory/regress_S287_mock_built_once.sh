#!/bin/sh
# regress_S287_mock_built_once (#237, S287 outcome 2): mock-ci builds mock/logic.wasm with
# `watane-dev test` in mock/; the C5 suite it runs next must reuse that build, not run its own
# `cargo build` of mock/logic.
root=$(cd "$(dirname "$0")/.." && pwd)
grep -q 'watane-dev test --json' "$root/.github/workflows/mock-ci.yml" || { echo "mock-ci no longer builds the mock with watane-dev test"; exit 0; }
if grep -n '"mock", "logic"' "$root/console/test/host/c5_s239.mjs" | grep -q '"build"'; then
  echo "mock-ci builds mock/logic twice: watane-dev test, then console/test/host/c5_s239.mjs:" >&2
  grep -n '"mock", "logic"' "$root/console/test/host/c5_s239.mjs" | grep '"build"' >&2
  exit 1
fi
echo "mock/logic is built once in mock-ci"
