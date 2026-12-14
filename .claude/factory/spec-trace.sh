#!/bin/sh
# .claude/factory/spec-trace.sh [--since <rev>] [--ledgers <dir>] [--slug <name>] [--issues | --issues-file <f>]
#   [--open] [<project root>]:
# the requirement trace of a project. For each requirement its FUNCTIONAL documents define
# (skills/spec-change/references/links.md, "Ids"), it prints what carries it:
#   built     a tracked file other than Markdown (a test) cites it: as F-ADD-1 or DIST-F-17, or
#             in snake form in a test name (dist_f_17, dist_f_17_dist_f_19), read as DIST-F-17 when
#             DIST is a prefix the FUNCTIONAL documents define
#   planned   a numbered outcome in factory/PLAN.md cites it, a ledger row naming the project, or
#             (--issues) an open issue of the project labelled `requirement` or `upkeep`;
#             --issues-file reads "<n>\t<text>" lines instead
#   claimed   a numbered outcome in factory/DONE.md cites it, but no test does
#   changed   its definition changed since --since and no sketch plans it again
#   untraced  nothing above: no slice built, planned or claimed it
#   later     defined under a Later section
# Ranges in records are read as written there: "F-PAG-1 to 3, 8", "F-SHW-K1 to K3".
# Prints `<state> <id> <file>:<line> [new|changed] [<evidence>]`, then `SPEC-TRACE (...)`; --open
# prints only the untraced, changed and claimed ones. A report, not a gate: it exits 0.
set -u
SINCE=''; LEDGERS=''; SLUG=''; OPEN=0; ISSUES=''
while [ $# -gt 0 ]; do
  case $1 in
    --since) SINCE=${2:?--since needs a revision}; shift 2 ;;
    --ledgers) LEDGERS=${2:?--ledgers needs a folder}; shift 2 ;;
    --slug) SLUG=${2:?--slug needs a name}; shift 2 ;;
    --open) OPEN=1; shift ;;
    --issues) ISSUES=gh; shift ;;
    --issues-file) ISSUES=${2:?--issues-file needs a file}; shift 2 ;;
    -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
    *) break ;;
  esac
done
ROOT=${1:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)}
case $ISSUES in ''|gh) ;; *) ISSUES=$(cd "$(dirname "$ISSUES")" && pwd)/$(basename "$ISSUES") ;; esac
cd "$ROOT" || exit 2
ROOT=$(pwd)
[ -n "$SLUG" ] || SLUG=$(basename "$ROOT")
CONF=factory/config.toml
T=$(mktemp -d "${TMPDIR:-/tmp}/spec-trace.XXXXXX") || exit 2
trap 'rm -rf "$T"' EXIT

# conf <table> <key>: the items of a one-line array in config.toml, one per line ("" = top level).
conf() {
  [ -f "$CONF" ] || return 0
  awk -v t="$1" -v k="$2" '
    /^[[:space:]]*\[/ { cur = $0; gsub(/[][[:space:]]/, "", cur); next }
    cur == t && $0 ~ "^[[:space:]]*" k "[[:space:]]*=" {
      s = $0; sub(/^[^=]*=[[:space:]]*/, "", s); sub(/\][^]]*$/, "", s); gsub(/[][",]/, " ", s)
      n = split(s, a, " "); for (i = 1; i <= n; i++) print a[i]; exit }' "$CONF"
}

# The FUNCTIONAL documents: the second spec level, and each subsystem's.
LEVELS=$(conf spec levels); SUBS=$(conf spec subsystems); CAPS=$(conf spec capabilities)
if [ -z "$LEVELS" ]; then
  # Not adopted (spec-lint.sh does the same): the older top-level `spec`, else the default, and
  # the subsystems guessed from the folders that hold a VISION.md beside a FUNCTIONAL.md.
  LEVELS=$(conf "" spec)
  [ -n "$LEVELS" ] || LEVELS="spec/VISION.md spec/FUNCTIONAL.md spec/TECHNICAL.md"
  TOP=$(dirname "$(echo "$LEVELS" | head -1)")
  SUBS=$(for d in */; do d=${d%/}
    [ "$d" != "$TOP" ] && [ -f "$d/VISION.md" ] && [ -f "$d/FUNCTIONAL.md" ] && echo "$d"
  done)
  # and the capabilities: folders in the project's, a subsystem's or a capability's folder with a
  # FUNCTIONAL.md and a TECHNICAL.md (references/capabilities.md).
  guess() { for u in "$@"; do for d in "$u"/*/; do d=${d%/}
    [ -f "$d/FUNCTIONAL.md" ] && [ -f "$d/TECHNICAL.md" ] && printf '%s ' "$d"
  done; done; }
  CAPS=$(guess $TOP $SUBS); MORE=$CAPS
  while [ -n "$MORE" ]; do MORE=$(guess $MORE); CAPS="$CAPS$MORE"; done
fi
: > "$T/fdocs"
F=$(echo "$LEVELS" | sed -n 2p); [ -n "$F" ] && [ -f "$F" ] && echo "$F" >> "$T/fdocs"
for s in $SUBS $CAPS; do [ -f "$s/FUNCTIONAL.md" ] && echo "$s/FUNCTIONAL.md" >> "$T/fdocs"; done
[ -s "$T/fdocs" ] || { echo "spec-trace: no FUNCTIONAL document found in $ROOT"; exit 0; }

# The evidence, as "<kind>\t<where>\t<text>" lines: kind T (test), P (plan), D (done record).
: > "$T/ev"
# Snake-form ids (dist_f_17) count when their prefix is one a FUNCTIONAL document defines
# (DIST-F-<n>): each is added to the line in its spec form.
PFX=$(grep -ohE '[A-Z][A-Z0-9]*-F-[0-9]+' $(cat "$T/fdocs") | sed 's/-F-.*//' | sort -u | tr '\n' ' ')
git grep -n -I -E 'F-[A-Z]|-F-[0-9]|_f_[0-9]' -- . ':(exclude)*.md' 2>/dev/null |
  awk -v PFX="$PFX" '
    BEGIN { n = split(PFX, a, " "); for (i = 1; i <= n; i++) K[a[i]] = 1 }
    { p = index($0, ":"); q = index(substr($0, p + 1), ":"); t = substr($0, p + q + 1)
      s = t; x = ""
      while (match(s, /[a-z][a-z0-9]*_f_[0-9]+/)) {
        m = substr(s, RSTART, RLENGTH); b = RSTART > 1 ? substr(s, RSTART - 1, 1) : ""
        s = substr(s, RSTART + RLENGTH); c = substr(s, 1, 1)
        if (b ~ /[A-Za-z0-9]/ || c ~ /[A-Za-z0-9]/) continue
        k = index(m, "_f_"); u = toupper(substr(m, 1, k - 1))
        if (u in K) x = x " " u "-F-" substr(m, k + 3)
      }
      print "T\t" substr($0, 1, p + q - 1) "\t" t x }' >> "$T/ev"
for kd in P:factory/PLAN.md D:factory/DONE.md; do
  k=${kd%%:*}; f=${kd#*:}
  [ -f "$f" ] && awk -v k="$k" -v f="$f" '/^[[:space:]]*[0-9]+\.[[:space:]]/ { print k "\t" f ":" NR "\t" $0 }' "$f" >> "$T/ev"
done
if [ -n "$LEDGERS" ] && [ -d "$LEDGERS" ]; then
  for f in "$LEDGERS"/*.md; do
    [ -f "$f" ] || continue
    awk -v f="$f" -v slug="$SLUG" '
      /^[[:space:]]*\|/ { n = split($0, c, "|"); for (i = 2; i < n; i++) { x = c[i]; gsub(/^[[:space:]`]+|[[:space:]`]+$/, "", x)
        if (x == slug) { print "P\t" f ":" NR "\t" $0; next } } }' "$f" >> "$T/ev"
  done
fi
if [ "$ISSUES" = gh ]; then
  for l in requirement upkeep; do
    gh issue list --state open --label "$l" --limit 1000 --json number,title,body \
      --jq '.[] | "\(.number)\t\(.title) \(.body | gsub("[\r\n\t]"; " "))"' >> "$T/issues" ||
      echo "spec-trace: gh issue list failed; open issues are not read" >&2
  done
elif [ -n "$ISSUES" ]; then cp "$ISSUES" "$T/issues"; fi
[ -f "$T/issues" ] && awk -F '\t' '{ print "P\t#" $1 "\t" substr($0, length($1) + 2) }' "$T/issues" >> "$T/ev"

# Definitions changed since SINCE: "+" lines of the diff that define an id ("-" lines say it existed).
: > "$T/diff"
[ -n "$SINCE" ] && git diff -U0 "$SINCE" -- $(cat "$T/fdocs") > "$T/diff" 2>/dev/null

awk -v FDOCS="$T/fdocs" -v EV="$T/ev" -v DIFF="$T/diff" -v OPEN="$OPEN" '
function esc(s) { gsub(/[][\\.^$*+?(){}|]/, "\\\\&", s); return s }
# ids(s): the ids in s, ranges and lists expanded, into ID[1..n].
function ids(s,   n, id, stem, let, num, r, m, e, el, en, i) {
  n = 0
  while (match(s, IDRE)) {
    id = substr(s, RSTART, RLENGTH); r = substr(s, RSTART + RLENGTH)
    b = RSTART > 1 ? substr(s, RSTART - 1, 1) : ""
    s = r
    if (b ~ /[A-Za-z0-9_]/) continue
    ID[++n] = id
    match(id, /[A-Z]*[0-9]+$/); stem = substr(id, 1, RSTART - 1); e = substr(id, RSTART)
    match(e, /[0-9]+$/); let = substr(e, 1, RSTART - 1); num = substr(e, RSTART) + 0
    # "to K3", "to F-SHW-K3", "through 8": a range from num to the end number.
    if (match(r, "^[[:space:]]*(to|through|–|\\.\\.)[[:space:]]*(" esc(stem) ")?[A-Z]*[0-9]+")) {
      m = substr(r, 1, RLENGTH); r = substr(r, RLENGTH + 1)
      match(m, /[A-Z]*[0-9]+$/); e = substr(m, RSTART); match(e, /[0-9]+$/); el = substr(e, 1, RSTART - 1); en = substr(e, RSTART) + 0
      if (el == let && en > num && en - num < 100) for (i = num + 1; i <= en; i++) ID[++n] = stem let i
      s = r
    }
    # ", 2", ", and 5", " and 8": more numbers of the same area, when a list goes on after them.
    while (match(r, "^(,[[:space:]]*(and[[:space:]]+)?|[[:space:]]+(and|or)[[:space:]]+)" let "[0-9]+")) {
      m = substr(r, 1, RLENGTH); nx = substr(r, RLENGTH + 1)
      if (nx != "" && nx !~ /^([,);.:]|[[:space:]]+(and|or|to)[[:space:]]|[[:space:]]*$)/) break
      match(m, /[0-9]+$/); ID[++n] = stem let substr(m, RSTART); r = nx; s = r
    }
  }
  return n
}
BEGIN {
  IDRE = "([a-z0-9_-]+:)?F-[A-Z][A-Z0-9]*-[A-Z]*[0-9]+|[A-Z][A-Z0-9]*-F-[0-9]+"
  nd = 0
  while ((getline path < FDOCS) > 0) {
    ln = 0; fence = 0; later = 0
    while ((getline raw < path) > 0) {
      ln++
      if (raw ~ /^[[:space:]]*(```|~~~)/) { fence = !fence; continue }
      if (fence) continue
      if (raw ~ /^#+[[:space:]]/) {
        h = tolower(raw); match(h, /^#+/); lev = RLENGTH; sub(/^#+[[:space:]]+/, "", h); sub(/^[0-9.]+[[:space:]]*/, "", h)
        if (h !~ /^f-|^[a-z0-9_-]+:f-/) { if (h ~ /^later/) later = lev; else if (later && lev <= later) later = 0 }
      }
      y = raw; sub(/^[[:space:]]*([-*+][[:space:]]+|[0-9]+\.[[:space:]]+|#+[[:space:]]+)?/, "", y)
      if (substr(y, 1, 2) == "**") y = substr(y, 3); else if (raw !~ /^#+[[:space:]]/) continue
      if (match(y, "^(" IDRE ")") && substr(y, RLENGTH + 1, 1) !~ /[A-Za-z0-9_]/) {
        id = substr(y, 1, RLENGTH)
        if (id in DEF) continue
        ORDER[++nd] = id; DEF[id] = path ":" ln; LATER[id] = later ? 1 : 0
      }
    }
    close(path)
  }
  while ((getline g < EV) > 0) {
    split(g, x, "\t"); k = x[1]; w = x[2]; t = substr(g, length(k) + length(w) + 3)
    n = ids(t)
    for (i = 1; i <= n; i++) { id = ID[i]; if (!(id in DEF)) continue
      if (!((k, id) in HAS)) { HAS[k, id] = w } }
  }
  while ((getline g < DIFF) > 0) {
    if (g !~ /^[-+]/ || g ~ /^(\+\+\+|---) /) continue
    sign = substr(g, 1, 1); y = substr(g, 2); sub(/^[[:space:]]*([-*+][[:space:]]+|[0-9]+\.[[:space:]]+|#+[[:space:]]+)?/, "", y)
    if (substr(y, 1, 2) == "**") y = substr(y, 3); else if (substr(g, 2) !~ /^#+[[:space:]]/) continue
    if (!match(y, "^(" IDRE ")")) continue
    id = substr(y, 1, RLENGTH)
    if (sign == "+") ADDED[id] = 1; else REMOVED[id] = 1
  }
  split("built planned claimed changed untraced later", SN, " ")
  for (j = 1; j <= nd; j++) {
    id = ORDER[j]; flag = ""
    if (id in ADDED) flag = (id in REMOVED) ? "changed" : "new"
    if (LATER[id]) st = "later"
    else if (flag == "changed" && !(("P", id) in HAS)) st = "changed"
    else if (("T", id) in HAS) st = "built"
    else if (("P", id) in HAS) st = "planned"
    else if (("D", id) in HAS) st = "claimed"
    else st = "untraced"
    CNT[st]++
    ev = (st == "built") ? HAS["T", id] : (st == "planned") ? HAS["P", id] : (("D", id) in HAS) ? HAS["D", id] : ""
    if (OPEN && st !~ /^(untraced|changed|claimed)$/) continue
    print st " " id " " DEF[id] (flag ? " " flag : "") (ev ? " " ev : "")
  }
  s = ""; for (i = 1; i <= 6; i++) s = s (s ? ", " : "") SN[i] " " (CNT[SN[i]] + 0)
  print "SPEC-TRACE (" nd " requirements: " s ")"
}' < /dev/null
