#!/bin/sh
# factory/scripts/watch-all.sh <state file> [<max seconds>] [<owner/repo> ...]: the deputy's one watcher
# for every slice (every open PR from a slice/* branch, every slice/* branch without a PR) in the repos
# (default civic-tech-pioneer/watane and civic-tech-pioneer/agentic-harness). Every 120 s it compares
# them with <state file> and exits 0 on a wake: a PR opened, closed or merged; a new PR comment; a head
# commit whose subject starts with DELIVERED or BLOCKED or holds `rN: answers`, or a PR body that comes
# to start with DELIVERED or BLOCKED (where a Codex team reports); a PR's checks going from
# some pending to all done; a slice branch gone; the factory template changing (then run
# factory/bin/sync-all.sh; WATCH_TEMPLATE lists the repo:path pairs). Any other push, or one check of several finishing,
# only updates the state. Output: one line per waking slice, then the details (comments, commit
# messages, checks). An empty or missing state file is a baseline: it records everything, prints
# `baseline: <n> slices` and goes on watching, or exits 0 at once when <max seconds> is 0. With <max
# seconds> it exits 3 after that long without a wake and prints `timer` (0: one pass). A gh error is
# retried next loop; three passes in a row that fail exit 4 with gh's error, so a watcher that can
# see nothing never looks quiet (2026-12-02: bare repo names hid finished slices for an hour). A repo
# without its owner exits 2 at once. Call it again with the same state file after each wake.
STATE=$1 MAX=${2:--1}; [ $# -ge 2 ] && shift 2 || shift
[ $# -gt 0 ] || set -- civic-tech-pioneer/watane civic-tech-pioneer/agentic-harness
for R; do case $R in */?*) ;; *) echo "watch-all.sh: '$R' is not owner/repo" >&2; exit 2 ;; esac; done
T0=$(date +%s) DIR=$(mktemp -d); trap 'rm -rf "$DIR"' EXIT
touch "$STATE"; [ -s "$STATE" ] || BASE=1
WAKE='^(DELIVERED|BLOCKED)|r[0-9]+: answers'
CI='(.statusCheckRollup // []) as $c | if ($c|length) == 0 then "none" elif any($c[];
  (.status // "COMPLETED") != "COMPLETED" or .state == "PENDING" or .state == "EXPECTED")
  then "pending" else "done" end'

# One pass: writes $DIR/cur, lines `repo branch pr|- head comments ci body`; fails on any gh error.
# body is 1 when the PR body starts with DELIVERED or BLOCKED, else 0.
scan() {
  : >"$DIR/cur"
  for R; do
    gh pr list -R "$R" --state open --limit 300 \
      --json headRefName,number,state,headRefOid,comments,statusCheckRollup,body \
      --jq ".[] | select(.headRefName | startswith(\"slice/\")) | \"$R \(.headRefName) \(.number) \
\(.headRefOid) \(.comments | length) \($CI) \
\(if ((.body // \"\") | test(\"^(DELIVERED|BLOCKED)\")) then 1 else 0 end)\"" \
      >"$DIR/prs" || return 1
    gh api --paginate "repos/$R/git/matching-refs/heads/slice/" \
      --jq '.[] | "\(.ref | ltrimstr("refs/heads/")) \(.object.sha)"' >"$DIR/refs" || return 1
    cat "$DIR/prs" >>"$DIR/cur"
    while read -r B H; do
      awk -v b="$B" '$2 == b { f = 1 } END { exit !f }' "$DIR/prs" && continue
      echo "$R $B - $H 0 none 0" >>"$DIR/cur"
    done <"$DIR/refs"
  done
}
old() { awk -v r="$1" -v b="$2" '$1 == r && $2 == b { print; exit }' "$STATE"; }
wake() { echo "$R $B: $1" >>"$DIR/lines"; }
compare() {
  : >"$DIR/lines"; : >"$DIR/details"
  while read -r L; do
    set -- $L; R=$1 B=$2 N=$3 H=$4 C=$5 S=$6 D=${7:-0}
    P=$(old "$R" "$B"); set -- $P; PN=${3:-} PH=${4:-} PC=${5:-0} PS=${6:-} PD=${7:-0}
    if [ "$N" != - ] && [ "$PN" != "$N" ]; then
      [ -n "$PN" ] && [ "$PN" != - ] && closed "$PN"
      wake "PR $N opened"; continue
    fi
    [ "$N" = - ] && [ -n "$PN" ] && [ "$PN" != - ] && closed "$PN"
    if [ "$H" != "$PH" ]; then
      MSG=$(gh api "repos/$R/commits/$H" --jq .commit.message 2>/dev/null) || return 1  # retry next loop
      if printf '%s\n' "$MSG" | head -1 | grep -Eq "$WAKE"; then
        wake "head $(echo "$H" | cut -c1-8): $(printf '%s\n' "$MSG" | head -1)"
        printf '== %s %s: commit %s\n%s\n' "$R" "$B" "$H" "$MSG" >>"$DIR/details"
      fi
    fi
    if [ "$N" != - ] && [ "$C" -gt "$PC" ] 2>/dev/null; then
      wake "$((C - PC)) new comment(s)"
      { echo "== $R $B: new comments on PR $N"; gh pr view "$N" -R "$R" --json comments --jq \
        ".comments[$PC:][] | \"-- by \(.author.login):\n\(.body | split(\"\n\")[:40] | join(\"\n\"))\""; } >>"$DIR/details"
    fi
    if [ "$N" != - ] && [ "$D" = 1 ] && [ "$PD" != 1 ]; then
      wake "PR body: $(gh pr view "$N" -R "$R" --json body --jq '.body | split("\n")[0]' 2>/dev/null)"
      { echo "== $R $B: body of PR $N"; gh pr view "$N" -R "$R" --json body --jq \
        '.body | split("\n")[:40] | join("\n")'; } >>"$DIR/details"
    fi
    if [ "$PS" = pending ] && [ "$S" = "done" ]; then
      wake "checks done"
      { echo "== $R $B: checks on PR $N"; gh pr view "$N" -R "$R" --json statusCheckRollup --jq \
        '.statusCheckRollup[] | "\(.name // .context): \(.conclusion // .state)"'; } >>"$DIR/details"
    fi
  done <"$DIR/cur"
  # Slices in the state that are gone now: their PR closed or merged, or their branch was deleted.
  while read -r R B PN _; do
    awk -v r="$R" -v b="$B" '$1 == r && $2 == b { f = 1 } END { exit !f }' "$DIR/cur" && continue
    if [ "$PN" != - ]; then closed "$PN"; else wake "branch gone"; fi
  done <"$STATE"
}
closed() {
  ST=$(gh pr view "$1" -R "$R" --json state --jq .state 2>/dev/null) || ST=CLOSED
  wake "PR $1 $ST"
}
# The factory template: the last commit on each path sync.sh copies from. A change wakes once, with
# the command that carries it into every project; a gh error leaves it for the next loop.
TEMPLATE=${WATCH_TEMPLATE:-civic-tech-pioneer/watane-mods:factory mboogerd/claude-plugin:scripts
  mboogerd/claude-plugin:skills/foreman mboogerd/claude-plugin:skills/spec-adopt
  mboogerd/claude-plugin:skills/spec-change mboogerd/claude-plugin:skills/spec-check}
template() {
  NEW=
  for x in $TEMPLATE; do
    S=$(gh api "repos/${x%%:*}/commits?path=${x#*:}&per_page=1" --jq '.[0].sha[0:8]') || return 0
    NEW="$NEW$S "
  done
  OLD=$(cat "$STATE.template" 2>/dev/null) || OLD=; echo "$NEW" >"$STATE.template"
  [ -n "$OLD" ] && [ "$OLD" != "$NEW" ] &&
    echo "factory template changed: run watane-mods factory/bin/sync-all.sh" >>"$DIR/lines"
  return 0
}

FAILS=0
failed() {  # a pass that failed: after three in a row, stop and show why
  FAILS=$((FAILS + 1)); [ "$FAILS" -lt 3 ] && return 0
  echo "gh error: $FAILS passes in a row failed; last error:"; tail -5 "$DIR/err"; exit 4
}
while :; do
  if scan "$@" 2>"$DIR/err"; then
    if [ -n "${BASE:-}" ]; then
      : >"$DIR/lines"; template 2>/dev/null
      cp "$DIR/cur" "$STATE"; BASE= FAILS=0
      echo "baseline: $(wc -l <"$STATE" | tr -d ' ') slices"; [ "$MAX" = 0 ] && exit 0
    else
      if compare 2>"$DIR/err"; then
        FAILS=0; template 2>/dev/null
        cp "$DIR/cur" "$STATE"; [ -s "$DIR/lines" ] && { cat "$DIR/lines" "$DIR/details"; exit 0; }
      else failed
      fi
    fi
  else failed
  fi
  [ "$MAX" -ge 0 ] && [ $(( $(date +%s) - T0 )) -ge "$MAX" ] && { echo timer; exit 3; }
  sleep "${WATCH_ALL_SLEEP:-120}"
done
