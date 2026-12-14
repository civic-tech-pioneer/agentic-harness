#!/usr/bin/env bash
T=${1:-design/TECHNICAL.md}; fail=0
para=$(awk '/^The kernel creates a session, commits its first input/,/^$/' "$T" | tr '\n' ' ')
if grep -q "Each case carries a stable code" <<<"$para" && tr "\n" " " < "$T" | grep -q "without a leading code"; then
  echo "FAIL: 2.3 says each role-error case carries a stable code; 12 says some carry none"; fail=1; fi
if ! grep -Eq "\`unavailable\`[^;]*(session cap|stored-session cap|session-limit)" <<<"$para"; then
  echo "FAIL: 2.3's role-turn prose for \`unavailable\` does not name the owner's session cap"; fail=1; fi
exit $fail
