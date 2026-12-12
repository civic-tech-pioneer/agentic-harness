#!/bin/sh
# .claude/factory/cloud-setup.sh: SessionStart hook (.claude/settings.json). Readies an Anthropic cloud
# container for a mod's gate: the Wasm targets (wasm32-wasip2, and wasm32-wasip3 on stable, which
# watane 0.2.0 mods build for; an old stable is updated when it lacks the target, and a failure only
# warns: watane-mods#47) and watane-dev and watane (`watane-dev doctor` looks for it) at the version
# the project's CI pins (.github/workflows/factory-ci.yml, WATANE_VERSION and WATANE_SHA256), so a
# cloud session tests what CI tests (watane-mods#27). It takes watane's Linux archive, which holds both,
# when its digest matches, else builds that tag from source (cloud sessions may be refused the release
# download). Does nothing on the Mac, or in a project with no mod code yet.
[ "${CLAUDE_CODE_REMOTE:-}" = true ] || exit 0
cd "${CLAUDE_PROJECT_DIR:-.}" || exit 0
[ -f wit/world.wit ] || exit 0
rustup target add wasm32-wasip2 >/dev/null 2>&1
if ! rustup target add wasm32-wasip3 --toolchain stable >/dev/null 2>&1; then
  { rustup update stable && rustup target add wasm32-wasip3 --toolchain stable; } >/dev/null 2>&1 ||
    echo "cloud-setup: could not ready wasm32-wasip3 on stable; mods for watane 0.2.0 will not build" >&2
fi
CI=.github/workflows/factory-ci.yml
V=$(sed -n 's/^ *WATANE_VERSION: *\([0-9A-Za-z.-]*\).*/\1/p' "$CI" 2>/dev/null | head -1)
D=$(sed -n 's/^ *WATANE_SHA256: *\([0-9a-f]*\).*/\1/p' "$CI" 2>/dev/null | head -1)
[ -n "$V" ] || exit 0
watane-dev --version 2>/dev/null | grep -q " $V\$" && command -v watane >/dev/null && exit 0
a=watane-$V-x86_64-unknown-linux-gnu W=$HOME/.local/watane BIN=$HOME/.cargo/bin
mkdir -p "$W" "$BIN" && (cd "$W" &&
  curl -fsSL --retry 2 -O "https://github.com/civic-tech-pioneer/watane/releases/download/v$V/$a.tar.gz" &&
  echo "$D  $a.tar.gz" | sha256sum --check - >/dev/null 2>&1 && tar xzf "$a.tar.gz") &&
  ln -sf "$W/$a/bin/"* "$BIN/" && exit 0
cargo install -q --locked --force --git https://github.com/civic-tech-pioneer/watane --tag "v$V" watane-dev watane >/dev/null 2>&1
exit 0
