#!/bin/sh
# factory/scripts/watch-all.test.sh: self-check for watch-all.sh. A fake gh on PATH serves JSON
# fixtures written below (jq stands in for gh's --jq); each case asserts a wake or no wake.
HERE=$(cd "$(dirname "$0")" && pwd) T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/bin" "$T/fx"; FX=$T/fx; export FX
cat >"$T/bin/gh" <<'EOF'
#!/bin/sh
[ -e "$FX/fail" ] && exit 1
Q=. K=
while [ $# -gt 0 ]; do
  case $1 in
    --jq) Q=$2; shift ;; -R) R=$(echo "$2" | tr / _); shift ;; --json|--state|--limit) shift ;;
    --paginate) ;; *) K="$K $1" ;;
  esac; shift
done
set -- $K
case "$1 $2" in
  "pr list") F=$R.prs ;; "pr view") F=$R.pr$3 ;;
  api\ *) case $2 in */matching-refs/*) F=$(echo "$2" | cut -d/ -f2-3 | tr / _).refs ;;
            */commits/*) F=commit.${2##*/} ;; */commits\?*) F=tpl ;; esac ;;
esac
[ -f "$FX/$F" ] || exit 1
jq -r "$Q" "$FX/$F"
EOF
chmod +x "$T/bin/gh"; PATH=$T/bin:$PATH
FAIL=0 ST=$T/state
run() { OUT=$(sh "$HERE/watch-all.sh" "$ST" 0 o/r 2>&1); RC=$?; }
check() {  # <name> <want rc> <want grep or ->
  if [ "$RC" = "$2" ] && { [ "$3" = - ] || echo "$OUT" | grep -q -- "$3"; }; then echo "ok   $1"
  else echo "FAIL $1 (rc $RC)"; echo "$OUT" | sed 's/^/     /'; FAIL=1; fi
}
pr() {  # <number> <branch> <head> <subject> <comments> <checks json> [<body>]
  C=$(i=0; while [ $i -lt "$5" ]; do printf '%s{"author":{"login":"bob"},"body":"comment %s\\nline2"}' \
    "$([ $i -gt 0 ] && echo ,)" "$i"; i=$((i + 1)); done)
  printf "%s\n" "{\"number\":$1,\"state\":\"OPEN\",\"headRefName\":\"$2\",\"headRefOid\":\"$3\",\"comments\":[$C],
    \"statusCheckRollup\":$6,\"body\":\"${7:-}\",\"commits\":[{\"messageHeadline\":\"$4\",\"messageBody\":\"body of $4\"}]}"
}
prs() { printf "[%s]\n" "$(IFS=,; printf %s "$*")" >"$FX/o_r.prs"; }
view() { pr "$@" >"$FX/o_r.pr$1"; }
refs() { printf '[' >"$FX/o_r.refs"; S=; for x; do printf '%s{"ref":"refs/heads/%s","object":{"sha":"%s"}}' \
  "$S" "${x%%=*}" "${x#*=}" >>"$FX/o_r.refs"; S=,; done; echo ']' >>"$FX/o_r.refs"; }
commit() { printf '{"commit":{"message":"%s\\n\\nbody of %s"}}\n' "$2" "$2" >"$FX/commit.$1"; }
PEND='[{"name":"gate","status":"IN_PROGRESS","conclusion":null},{"name":"lint","status":"COMPLETED","conclusion":"SUCCESS"}]'
HALF='[{"name":"gate","status":"IN_PROGRESS","conclusion":null},{"name":"lint","status":"COMPLETED","conclusion":"FAILURE"},{"context":"ci/x","state":"PENDING"}]'
DONE='[{"name":"gate","status":"COMPLETED","conclusion":"SUCCESS"},{"name":"lint","status":"COMPLETED","conclusion":"SUCCESS"}]'

# Baseline: one PR, one branch without PR.
prs "$(pr 1 slice/s1 aaa 'start' 0 "$PEND")"; refs slice/s1=aaa slice/s2=bbb
run; check "baseline records, no wake" 0 "baseline: 2 slices"
run; check "nothing changed: timer" 3 "^timer"
commit aaa2 'wip: more'; prs "$(pr 1 slice/s1 aaa2 'wip: more' 0 "$PEND")"; refs slice/s1=aaa2 slice/s2=bbb
run; check "plain push: no wake" 3 "^timer"
prs "$(pr 1 slice/s1 aaa2 'wip: more' 0 "$HALF")"
run; check "one check of several done: no wake" 3 "^timer"
prs "$(pr 1 slice/s1 aaa2 'wip: more' 0 "$DONE")"; view 1 slice/s1 aaa2 'wip: more' 0 "$DONE"
run; check "checks all done: wake" 0 "slice/s1: checks done"; check "  prints each check" 0 "gate: SUCCESS"
commit aaa3 'DELIVERED: S1'; prs "$(pr 1 slice/s1 aaa3 'DELIVERED: S1' 0 "$PEND")"; view 1 slice/s1 aaa3 'DELIVERED: S1' 0 "$PEND"
run; check "DELIVERED head: wake" 0 "body of DELIVERED"
commit aaa4 'r2: answers to review'; prs "$(pr 1 slice/s1 aaa4 'r2: answers to review' 0 "$PEND")"; view 1 slice/s1 aaa4 'r2: answers to review' 0 "$PEND"
run; check "r2: answers head: wake" 0 "r2: answers"
prs "$(pr 1 slice/s1 aaa4 'r2: answers to review' 2 "$PEND")"; view 1 slice/s1 aaa4 'r2: answers to review' 2 "$PEND"
run; check "new comments: wake" 0 "2 new comment(s)"; check "  prints author" 0 "by bob"
prs "$(pr 1 slice/s1 aaa4 'r2: answers to review' 2 "$PEND" 'Some notes')"
run; check "PR body without marker: no wake" 3 "^timer"
prs "$(pr 1 slice/s1 aaa4 'r2: answers to review' 2 "$PEND" 'DELIVERED S1 by codex')"
view 1 slice/s1 aaa4 'r2: answers to review' 2 "$PEND" 'DELIVERED S1 by codex'
run; check "PR body starts DELIVERED: wake" 0 "slice/s1: PR body: DELIVERED S1"
run; check "  body wakes once" 3 "^timer"
refs slice/s1=aaa4 slice/s2=bbb2; commit bbb2 'notes'
run; check "branch push, plain: no wake" 3 "^timer"
refs slice/s1=aaa4 slice/s2=bbb3; commit bbb3 'BLOCKED: need a ruling'
run; check "branch BLOCKED commit: wake" 0 "slice/s2: head bbb3"
refs slice/s1=aaa4 slice/s2=bbb3 slice/s3=ccc; commit ccc 'start'
prs "$(pr 1 slice/s1 aaa4 'r2: answers to review' 2 "$PEND")" "$(pr 2 slice/s3 ccc 'start' 0 '[]')"
run; check "new PR: wake" 0 "slice/s3: PR 2 opened"
touch "$FX/fail"; run; check "gh error once: no wake" 3 "^timer"
OUT=$(WATCH_ALL_SLEEP=0 sh "$HERE/watch-all.sh" "$ST" 5 o/r 2>&1); RC=$?
check "gh error three passes in a row: exit 4" 4 "^gh error: 3 passes in a row failed"; rm "$FX/fail"
OUT=$(sh "$HERE/watch-all.sh" "$ST" 0 rating 2>&1); RC=$?
check "bare repo name: exit 2" 2 "'rating' is not owner/repo"
prs "$(pr 2 slice/s3 ccc 'start' 0 '[]')"; refs slice/s2=bbb3 slice/s3=ccc
echo '{"state":"MERGED"}' >"$FX/o_r.pr1"
run; check "PR merged: wake" 0 "slice/s1: PR 1 MERGED"
refs slice/s3=ccc
run; check "branch gone: wake" 0 "slice/s2: branch gone"
run; check "quiet again" 3 "^timer"
export WATCH_TEMPLATE=o/t:factory
echo '[{"sha":"1111111122"}]' >"$FX/tpl"
run; check "template first seen: no wake" 3 "^timer"
echo '[{"sha":"3333333344"}]' >"$FX/tpl"
run; check "template changed: wake" 0 "factory template changed: run watane-mods factory/bin/sync-all.sh"
run; check "  template wakes once" 3 "^timer"
rm "$FX/tpl"; run; check "template gh error: no wake" 3 "^timer"
[ $FAIL = 0 ] && echo "all passed"; exit $FAIL
