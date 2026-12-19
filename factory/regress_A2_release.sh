#!/usr/bin/env bash
# A2-AC1, A2-AC2, A2-AC3: exercise the release command with stand-in tools.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
case_dir=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/a2-regress.XXXXXXXX")" && pwd -P)
trap 'rm -rf "$case_dir"' EXIT
mkdir -p "$case_dir/repo/factory" "$case_dir/repo/provider" "$case_dir/repo/kernel/wasm" "$case_dir/repo/console/scripts" "$case_dir/bin" "$case_dir/home/dist/site"
cp "$root/factory/release.sh" "$case_dir/repo/factory/"
for path in provider/mod.toml provider/wit provider/tests kernel/wasm/mod.toml kernel/wasm/wit kernel/wasm/tests; do
  cp -R "$root/$path" "$case_dir/repo/$path"
done
printf '// noop\n' > "$case_dir/repo/console/scripts/hash.mjs"
export TEST_CASE_DIR="$case_dir" TEST_TARGET="$case_dir/target"
export PATH="$case_dir/bin:$PATH"
export TEST_LOG="$case_dir/log"
key=$(printf 'a%.0s' {1..52})
public="watane:$key@https://raw.githubusercontent.com/tester/watane-channel/main/"
pages_site=https://civic-tech-pioneer.github.io/watane-apps/
pages="watane:$key@$pages_site"
loop="watane:$key@http://127.0.0.1:12345/"
cat > "$case_dir/bin/cargo" <<'SH'
#!/usr/bin/env bash
set -eu
if [[ $1 == metadata ]]; then printf '{"target_directory":"%s"}\n' "$TEST_TARGET"; exit; fi
printf 'cargo %s identity=%s\n' "$*" "${AGENT_KERNEL_IDENTITY:-}" >> "$TEST_LOG"
if [[ $1 == build ]]; then
  mkdir -p "$TEST_TARGET/wasm32-wasip2/release"
  : > "$TEST_TARGET/wasm32-wasip2/release/agent_mod.wasm"
  : > "$TEST_TARGET/wasm32-wasip2/release/claude_code.wasm"
fi
SH
cat > "$case_dir/bin/npm" <<'SH'
#!/usr/bin/env bash
set -eu
if [[ $1 == exec ]]; then
  while [[ $# -gt 0 && $1 != --outDir ]]; do shift; done
  mkdir -p "$2"
  : > "$2/index.html"
fi
SH
cat > "$case_dir/bin/gh" <<'SH'
#!/usr/bin/env bash
set -eu
printf 'gh %s\n' "$*" >> "$TEST_LOG"
if [[ $1 == api ]]; then echo tester; fi
SH
cat > "$case_dir/bin/git" <<'SH'
#!/usr/bin/env bash
set -eu
if [[ -n ${GIT_DIR:-} || -n ${GIT_WORK_TREE:-} || -n ${GIT_INDEX_FILE:-} || -n ${GIT_COMMON_DIR:-} ]]; then
  echo "inherited Git environment reached site git" >&2
  exit 99
fi
printf 'git %s\n' "$*" >> "$TEST_LOG"
if [[ $* == *'rev-parse --show-toplevel'* ]]; then echo "${TEST_TOPLEVEL:-$TEST_CASE_DIR/home/dist/site}"; exit; fi
if [[ $* == *'remote get-url origin'* ]]; then echo "${TEST_ORIGIN:-https://github.com/${TEST_REPO:-tester/watane-channel}.git}"; exit; fi
if [[ $* == *'push -q'* && ${FAIL_PUSH:-} == yes ]]; then exit 1; fi
if [[ $* == *'ls-remote'* || $* == *'diff --cached --quiet'* ]]; then exit 1; fi
if [[ $* == *'init -q -b main'* ]]; then
  mkdir -p "$TEST_CASE_DIR/home/dist/site/.git"
fi
SH
cat > "$case_dir/bin/watane-dev" <<'SH'
#!/usr/bin/env bash
set -eu
command=$1; shift
printf 'dev %s %s\n' "$command" "$*" >> "$TEST_LOG"
slug=agent; dir=; release=
while [[ $# -gt 0 ]]; do
  case $1 in
    --dir) dir=$2; shift 2;;
    --release) release=$2; shift 2;;
    *) shift;;
  esac
done
[[ $dir != */claude-code ]] || slug=claude-code
if [[ $command == add ]]; then
  version=$(sed -n 's/^package mods:claude-code@\([0-9][0-9.]*\);/\1/p' "$TEST_CASE_DIR/repo/provider/wit/world.wit")
  sed -i.bak -E "s/package mods:claude-code@[0-9.]+;/package mods:claude-code@$version;/" "$dir/wit/deps/claude-code/world.wit"
  exit
fi
if [[ $command == check ]]; then
  import=$(sed -n 's/.*mods:claude-code\/sessions@\([0-9][0-9.]*\).*/\1/p' "$dir/wit/world.wit")
  dep=$(sed -n 's/^package mods:claude-code@\([0-9][0-9.]*\);/\1/p' "$dir/wit/deps/claude-code/world.wit")
  [[ $import == "$dep" ]]
  exit
fi
if [[ $command == publish && $slug == agent ]]; then
  [[ -f $dir/ui/manager/index.html ]] || { echo 'missing manager page in signed release' >&2; exit 1; }
fi
version=$(sed -n "s/^package mods:$slug@\\([0-9][0-9.]*\\);/\\1/p" "$dir/wit/world.wit")
channel=${TEST_CHANNEL:?}
link="$channel#$slug"
release="$TEST_KEY/$slug@$version"
if [[ -f $TEST_CASE_DIR/$slug-$version ]]; then
  # watane-dev's real reply (dev/src/api.rs ac2_publish_version_race, cli.rs): no result.
  printf '{"schema":1,"command":"publish","ok":false,"dir":"%s","result":null,"errors":[{"code":"publish.version_exists","message":"release %s already exists at seq 7","file":"wit/world.wit","line":null,"column":null,"fix":"This version is already published. To publish changes, raise the version in wit/world.wit, then run: watane-dev cmd --json"}],"warnings":[],"next":null}\n' "$dir" "$release"
  exit 1
fi
if [[ $slug == agent && ${FAIL_AGENT_ONCE:-} == yes && ! -f $TEST_CASE_DIR/agent-failed ]]; then
  : > "$TEST_CASE_DIR/agent-failed"
  echo '{"errors":[{"code":"refused"}]}'
  exit 1
fi
: > "$TEST_CASE_DIR/$slug-$version"
if [[ ${WRONG_LINK:-} == yes ]]; then link="${channel%/}x/#$slug"; fi
printf '{"result":{"release":"%s","link":"%s","site":"%s/home/dist/site"},"errors":[]}\n' "$release" "$link" "$TEST_CASE_DIR"
SH
chmod +x "$case_dir/bin/"*
export TEST_KEY="$key" TEST_CHANNEL="$loop"
: > "$TEST_LOG"
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$loop" --loopback > "$case_dir/out"
test "$(wc -l < "$case_dir/out")" -eq 2
if grep -q -- '--push' "$TEST_LOG"; then exit 1; fi
grep -q "identity=$key/agent" "$TEST_LOG"
# An interrupted agent publish resumes from the provider release.
rm -f "$case_dir"/agent-0.2.0
export FAIL_AGENT_ONCE=yes
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$loop" --loopback > "$case_dir/out"; then exit 1; fi
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$loop" --loopback > "$case_dir/out"
test "$(wc -l < "$case_dir/out")" -eq 2
grep -Fqx "claude-code $key/claude-code@0.2.0 $loop#claude-code" "$case_dir/out"
grep -Fqx "agent $key/agent@0.2.0 $loop#agent" "$case_dir/out"
test -f "$case_dir/agent-0.2.0"
unset FAIL_AGENT_ONCE
# A later release needs the package, import, and vendored provider version aligned.
sed -i 's/package mods:claude-code@0.2.0;/package mods:claude-code@0.2.1;/' "$case_dir/repo/provider/wit/world.wit" "$case_dir/repo/kernel/wasm/wit/deps/claude-code/world.wit"
sed -i 's/package mods:agent@0.2.0;/package mods:agent@0.2.1;/; s/mods:claude-code\/sessions@0.2.0/mods:claude-code\/sessions@0.2.1/' "$case_dir/repo/kernel/wasm/wit/world.wit"
# Bumping the mod releases must leave the pinned host ABI at 0.2.0.
grep -q 'import watane:host/state@0.2.0' "$case_dir/repo/kernel/wasm/wit/world.wit"
if grep -q 'watane:host/.*@0.2.1' "$case_dir/repo/kernel/wasm/wit/world.wit"; then exit 1; fi
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$loop" --loopback > "$case_dir/out"
grep -q 'agent .*@0.2.1 ' "$case_dir/out"
# A missing import update is refused before signing the new provider.
sed -i 's/sessions@0.2.1/sessions@0.2.0/' "$case_dir/repo/kernel/wasm/wit/world.wit"
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$loop" --loopback > "$case_dir/out" 2>/dev/null; then exit 1; fi
if grep -q 'dev publish' "$TEST_LOG"; then exit 1; fi
sed -i 's/sessions@0.2.0/sessions@0.2.1/' "$case_dir/repo/kernel/wasm/wit/world.wit"
# Public mode signs first, checks the own link, then pushes the site.
export TEST_CHANNEL="$public"
: > "$TEST_LOG"
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$public" > "$case_dir/out"
grep -Fqx "claude-code $key/claude-code@0.2.1 $public#claude-code" "$case_dir/out"
grep -Fqx "agent $key/agent@0.2.1 $public#agent" "$case_dir/out"
grep -q 'git .*push -q origin HEAD:main' "$TEST_LOG"
if grep -q -- '--push' "$TEST_LOG"; then exit 1; fi
node -e 'const s=require("fs").readFileSync(process.argv[1],"utf8"); const p=s.indexOf("dev publish"); const a=s.indexOf("dev add"); const q=s.lastIndexOf("dev publish"); const g=s.indexOf("git "); if (!(p>=0 && a>p && q>a && g>p)) process.exit(1)' "$TEST_LOG"
# A failed push is recoverable by rerunning the same signed release.
rm -f "$case_dir"/claude-code-0.2.1
export FAIL_PUSH=yes
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$public" > "$case_dir/out" 2>/dev/null; then exit 1; fi
unset FAIL_PUSH
: > "$TEST_LOG"
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$public" > "$case_dir/out"
test "$(wc -l < "$case_dir/out")" -eq 2
grep -Fqx "agent $key/agent@0.2.1 $public#agent" "$case_dir/out"
grep -q 'git .*push -q origin HEAD:main' "$TEST_LOG"
# A wrong link never pushes.
rm -f "$case_dir"/claude-code-0.2.1
export WRONG_LINK=yes
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$public" > "$case_dir/out"; then exit 1; fi
if grep -q 'git .*push' "$TEST_LOG"; then exit 1; fi
unset WRONG_LINK
# ac1: a named repository and Pages site publish to the named destination.
export TEST_CHANNEL="$pages" TEST_REPO=civic-tech-pioneer/watane-apps
rm -rf "$case_dir/home/dist/site/.git"
rm -f "$case_dir"/claude-code-0.2.1 "$case_dir"/agent-0.2.1
: > "$TEST_LOG"
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out"
grep -Fqx "claude-code $key/claude-code@0.2.1 $pages#claude-code" "$case_dir/out"
grep -Fqx "agent $key/agent@0.2.1 $pages#agent" "$case_dir/out"
test -f "$case_dir/agent-0.2.1"
grep -q 'gh repo view civic-tech-pioneer/watane-apps' "$TEST_LOG"
grep -q 'remote add origin https://github.com/civic-tech-pioneer/watane-apps.git' "$TEST_LOG"
grep -q 'git .*push -q origin HEAD:main' "$TEST_LOG"
# An existing site checkout aimed at another repository fails before signing.
export TEST_ORIGIN=https://github.com/other/site.git
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
grep -Fq 're-point origin or remove dist/site/.git' "$case_dir/err"
if grep -q 'dev publish' "$TEST_LOG"; then exit 1; fi
unset TEST_ORIGIN
# A site checkout represented by a .git file is still checked.
rm -rf "$case_dir/home/dist/site/.git"
: > "$case_dir/home/dist/site/.git"
export TEST_ORIGIN=https://github.com/other/site.git
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
grep -Fq 're-point origin or remove dist/site/.git' "$case_dir/err"
if grep -q 'dev publish' "$TEST_LOG"; then exit 1; fi
if grep -q 'git .*init -q -b main' "$TEST_LOG"; then exit 1; fi
unset TEST_ORIGIN
: > "$TEST_LOG"
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out"
if grep -q 'git .*init -q -b main' "$TEST_LOG"; then exit 1; fi
export TEST_TOPLEVEL="$case_dir/home/another-worktree"
: > "$TEST_LOG"
rc=0
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err" || rc=$?
test "$rc" -eq 2
grep -Fq 'remove dist/site/.git' "$case_dir/err"
grep -Fq 'does not match site checkout' "$case_dir/err"
if grep -q 'dev publish\|git .*push' "$TEST_LOG"; then exit 1; fi
unset TEST_TOPLEVEL
# A publisher home reached through a symlink: Git reports the physical work tree.
ln -s "$case_dir/home" "$case_dir/home-link"
: > "$TEST_LOG"
"$case_dir/repo/factory/release.sh" "$case_dir/home-link" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out"
grep -q 'git .*push -q origin HEAD:main' "$TEST_LOG"
rm "$case_dir/home-link"
rm -f "$case_dir/home/dist/site/.git"
# A fresh site with a misplaced work tree signs locally, but never creates or pushes the repository.
export TEST_TOPLEVEL="$case_dir/home/another-worktree"
: > "$TEST_LOG"
rc=0
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err" || rc=$?
test "$rc" -eq 2
grep -Fq 'remove dist/site/.git' "$case_dir/err"
grep -q 'dev publish' "$TEST_LOG"
if grep -q 'git .*push\|gh repo create' "$TEST_LOG"; then exit 1; fi
unset TEST_TOPLEVEL
rm -rf "$case_dir/home/dist/site/.git"
# Git environment from the publisher shell cannot redirect site commands.
: > "$TEST_LOG"
GIT_DIR="$case_dir/foreign-git" GIT_WORK_TREE="$case_dir/foreign-tree" GIT_INDEX_FILE="$case_dir/foreign-index" GIT_COMMON_DIR="$case_dir/foreign-common" \
  "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out"
grep -q 'git .*push -q origin HEAD:main' "$TEST_LOG"
# A symlinked site or dist is refused before signing or initializing its target.
rm -rf "$case_dir/home/dist/site"
mkdir -p "$case_dir/outside-site"
ln -s "$case_dir/outside-site" "$case_dir/home/dist/site"
: > "$TEST_LOG"
rc=0
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err" || rc=$?
test "$rc" -eq 2
grep -Fq 'dist/site symlink' "$case_dir/err"
if grep -q 'dev publish\|git .*init' "$TEST_LOG"; then exit 1; fi
rm "$case_dir/home/dist/site"
rm -rf "$case_dir/home/dist"
mkdir -p "$case_dir/outside-dist/site"
ln -s "$case_dir/outside-dist" "$case_dir/home/dist"
: > "$TEST_LOG"
rc=0
"$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err" || rc=$?
test "$rc" -eq 2
grep -Fq 'dist symlink' "$case_dir/err"
if grep -q 'dev publish\|git .*init' "$TEST_LOG"; then exit 1; fi
rm "$case_dir/home/dist"
mkdir -p "$case_dir/home/dist/site"
# ac2: a mismatch is named and refused before any signing or build.
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site https://other.example/ > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
grep -Fq "$pages_site" "$case_dir/err"
grep -Fq 'https://other.example/' "$case_dir/err"
if grep -Fq -- '--repo <owner/name> --site' "$case_dir/err"; then exit 1; fi
test ! -s "$TEST_LOG"
# Bad arguments fail before a build or signature.
for args in '--repo' '--site' '--repo one/repo --repo two/repo' '--site https://example.test/ --site https://other.test/'; do
  : > "$TEST_LOG"
  # The fixture contains no shell metacharacters; word splitting supplies the option words.
  read -ra words <<< "$args"
  if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" "${words[@]}" > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
  grep -Fq 'Usage:' "$case_dir/err"
  test ! -s "$TEST_LOG"
done
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --loopback --repo "$TEST_REPO" --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
grep -Fq 'Loopback takes neither --repo nor --site' "$case_dir/err"
test ! -s "$TEST_LOG"
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site https://example.test/no-slash > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
grep -Fq 'expected https://<host>[/path]/' "$case_dir/err"
test ! -s "$TEST_LOG"
for invalid_site in http://example.test/ https://a@b/; do
  : > "$TEST_LOG"
  if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo "$TEST_REPO" --site "$invalid_site" > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
  grep -Fq 'expected https://<host>[/path]/' "$case_dir/err"
  test ! -s "$TEST_LOG"
done
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" --repo --site "$pages_site" > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
grep -Fq 'Usage:' "$case_dir/err"
test ! -s "$TEST_LOG"
unset TEST_REPO
# The raw default site mismatch explains how to select the channel's site.
: > "$TEST_LOG"
if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$pages" > "$case_dir/out" 2> "$case_dir/err"; then exit 1; fi
grep -Fq -- "--repo <owner/name> --site $pages_site" "$case_dir/err"
if grep -q 'dev publish' "$TEST_LOG"; then exit 1; fi
for args in 'bad' "watane:$key@http://example.test/"; do
  : > "$TEST_LOG"
  if "$case_dir/repo/factory/release.sh" "$case_dir/home" "$args" > "$case_dir/out" 2>/dev/null; then exit 1; fi
  test ! -s "$TEST_LOG"
done
printf 'PASS A2 release stand-in\n'
