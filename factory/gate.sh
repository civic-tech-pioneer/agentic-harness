#!/bin/sh
# The project gate (factory/config.toml `gate`): run from the project root, stops at the first failure.
# Runs, in order: when kernel/wasm exists, its build to kernel/wasm/logic.wasm (cargo build --release --target wasm32-wasip2);
# .claude/factory/check-mod.sh (Markdown links; watane-dev when wit/world.wit exists);
# kernel/ `cargo fmt --check`, `cargo test`, then `cargo clippy --all-targets -- -D warnings` when kernel/Cargo.toml exists;
# factory/check-host-wit.sh, the S287 missing-copy and S421 differing-copy regressions, factory/regress_S287_mock_built_once.sh and the mock page test (S287), mock/logic `cargo fmt --check`, `cargo test --lib`, `cargo clippy --all-targets -- -D warnings`,
# component build, and `watane-dev test --json` when available;
# provider/logic `cargo fmt --check`, `cargo test`, `cargo clippy -- -D warnings` when provider/logic/Cargo.toml exists;
# provider-checked/logic the same (fmt, test, clippy) when provider-checked/logic/Cargo.toml exists;
# console/ `npm ci`, `npm test`, then `npm run typecheck` (tsc --noEmit) when console/package.json exists.
# See factory/PLAN.md, slice S3, outcome 5 and the decision "One gate script".
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

echo "gate: A2 release stand-in"
factory/regress_A2_release.sh
echo "gate: C5 selector without ripgrep"
factory/regress_S467_c5_selector_without_rg.sh
echo "gate: S530 role-error contract"
bash factory/regress_S530_role_error_spec.sh
echo "gate: S549 manager note"
bash factory/regress_S549_manager_note.sh

# The prebuilt logic (watane dev 7.1): the kernel's component, built before check-mod.sh needs it.
if [ -f kernel/wasm/Cargo.toml ]; then
  echo "gate: kernel/wasm build (logic.wasm)"
  # CI adds the target only for a root wit/world.wit, so add it here when it is missing.
  if command -v rustup >/dev/null 2>&1 && ! rustup target list --installed | grep -qx wasm32-wasip2; then
    rustup target add wasm32-wasip2
  fi
  (cd kernel && cargo build --release --target wasm32-wasip2 -p agent-mod)
  # The target dir may be moved (CARGO_TARGET_DIR): ask cargo where it is.
  tdir=$(cd kernel && cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
  cp "$tdir/wasm32-wasip2/release/agent_mod.wasm" kernel/wasm/logic.wasm
else
  echo "gate: kernel/wasm build skipped (no kernel/wasm/Cargo.toml)"
fi

echo "gate: check-mod.sh"
.claude/factory/check-mod.sh

if [ -f kernel/Cargo.toml ]; then
  echo "gate: kernel cargo fmt --check"
  (cd kernel && cargo fmt --all --check)
  echo "gate: kernel cargo test"
  (cd kernel && cargo test)
  echo "gate: kernel cargo clippy"
  (cd kernel && cargo clippy --all-targets -- -D warnings)
else
  echo "gate: kernel skipped (no kernel/Cargo.toml)"
fi

if [ -f mock/logic/Cargo.toml ]; then
  echo "gate: Watane v0.2.0 host WIT copies"
  factory/check-host-wit.sh
  factory/regress_S287_host_wit_missing_copy.sh
  factory/regress_S421_host_wit_different_copy.sh
  echo "gate: mock-ci builds the mock once (#237)"
  factory/regress_S287_mock_built_once.sh
  if command -v node >/dev/null 2>&1; then
    echo "gate: mock page feedback"
    node --test mock/ui/page.test.mjs
  else
    echo "gate: mock page feedback skipped (node missing)"
  fi
  echo "gate: mock cargo fmt --check"
  (cd mock/logic && cargo fmt --check)
  echo "gate: mock cargo test"
  (cd mock/logic && cargo test --lib)
  echo "gate: mock cargo clippy"
  (cd mock/logic && cargo clippy --all-targets -- -D warnings)
  echo "gate: mock component build"
  (cd mock/logic && cargo build --release --target wasm32-wasip2)
  mock_target=$(cd mock/logic && cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
  cp "$mock_target/wasm32-wasip2/release/agent_mock.wasm" mock/logic.wasm
  if command -v watane-dev >/dev/null 2>&1; then
    # watane-dev compiles the mock with stable's Preview 3 target, even when
    # the mod's own component above is built with the selected Preview 2 toolchain.
    if command -v rustup >/dev/null 2>&1 && ! rustup target list --installed --toolchain stable | grep -qx wasm32-wasip3; then
      rustup target add wasm32-wasip3 --toolchain stable
    fi
    echo "gate: mock Watane contract"
    (cd mock && watane-dev test --json)
    echo "gate: S638 simultaneous served mock role turns"
    python3 tests/role_mock.py
  else
    echo "gate: mock Watane contract skipped (watane-dev missing)"
  fi
else
  echo "gate: mock skipped (no mock/logic/Cargo.toml)"
fi

if [ -f provider/logic/Cargo.toml ]; then
  echo "gate: provider cargo fmt --check"
  (cd provider/logic && cargo fmt --check)
  echo "gate: provider cargo test"
  (cd provider/logic && cargo test)
  echo "gate: provider cargo clippy"
  (cd provider/logic && cargo clippy -- -D warnings)
else
  echo "gate: provider skipped (no provider/logic/Cargo.toml)"
fi

if [ -f provider-checked/logic/Cargo.toml ]; then
  echo "gate: provider-checked cargo fmt --check"
  (cd provider-checked/logic && cargo fmt --check)
  echo "gate: provider-checked cargo test"
  (cd provider-checked/logic && cargo test)
  echo "gate: provider-checked cargo clippy"
  (cd provider-checked/logic && cargo clippy -- -D warnings)
else
  echo "gate: provider-checked skipped (no provider-checked/logic/Cargo.toml)"
fi

if [ -f console/package.json ]; then
  echo "gate: console npm ci"
  (cd console && npm ci)
  echo "gate: console npm test"
  (cd console && npm test)
  echo "gate: console npm run typecheck"
  (cd console && npm run typecheck)
else
  echo "gate: console skipped (no console/package.json)"
fi
