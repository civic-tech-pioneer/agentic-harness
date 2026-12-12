#!/bin/sh
# S467: mock-ci's c5_changes must select c5_repeats for a PR that touches kernel/,
# on a runner image without ripgrep (ubuntu-latest has none; PR #299 at 4f8043d logged
# "rg: command not found" and skipped the 19 served repeats).
root=${1:-$(cd "$(dirname "$0")/.." && pwd)}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
python3 -I - "$root/.github/workflows/mock-ci.yml" > "$tmp/select.sh" <<'PY' || exit 2
import sys
lines = open(sys.argv[1]).readlines()
job = next(i for i, line in enumerate(lines) if line == "  c5_changes:\n")
step = next(i for i in range(job + 1, len(lines)) if lines[i] == "        run: |\n")
for line in lines[step + 1:]:
    if not line.startswith("          "):
        break
    print(line[10:], end="")
PY
mkdir "$tmp/bin"
for t in bash cat echo grep sed; do ln -s "$(command -v $t)" "$tmp/bin/$t"; done   # a PATH with no rg
printf '#!/bin/sh\nprintf "%%s\\n" "$C5_TEST_CHANGED"\n' > "$tmp/bin/gh"; chmod +x "$tmp/bin/gh"
for changed in kernel/wasm/src/component.rs provider/logic/src/lib.rs console/src/App.tsx mock/logic/src/lib.rs .github/workflows/mock-ci.yml; do
  : > "$tmp/out"
  C5_TEST_CHANGED="$changed" PATH="$tmp/bin" GITHUB_EVENT_NAME=pull_request GITHUB_REPOSITORY=o/r PR_NUMBER=1 \
    RUNNER_TEMP="$tmp" GITHUB_OUTPUT="$tmp/out" "$tmp/bin/bash" -e "$tmp/select.sh"
  grep -qx 'run=true' "$tmp/out" || { echo "c5_changes selected $(cat "$tmp/out") for $changed without rg" >&2; exit 1; }
done
: > "$tmp/out"
C5_TEST_CHANGED=design/TECHNICAL.md PATH="$tmp/bin" GITHUB_EVENT_NAME=pull_request GITHUB_REPOSITORY=o/r PR_NUMBER=1 \
  RUNNER_TEMP="$tmp" GITHUB_OUTPUT="$tmp/out" "$tmp/bin/bash" -e "$tmp/select.sh"
grep -qx 'run=false' "$tmp/out" || { echo "c5_changes selected $(cat "$tmp/out") for unrelated docs" >&2; exit 1; }
echo "c5_changes selects the repeats for relevant PRs without rg"
