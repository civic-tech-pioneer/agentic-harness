#!/bin/sh
# The canonical bytes are Watane v0.1.5-rc.10 host/wit/v0.2.0/{host,accounts}.wit.
# Every mod carries both files: watane-dev compares the whole dependency directory.
host_want=79091504db55eb8ce94f75574c812ff33e581d94c5b3bf44e5d2c37ba0ae527a
accounts_want=d2da13dd171dffe4ce0145f47f1f7b6f74aa460010e6023cdac94d88d0ca5303
root=$(cd "$(dirname "$0")/.." && pwd)
bad=0
check_copy() {
  mod=$1
  name=$2
  want=$3
  file=$root/$mod/wit/deps/watane-host/$name
  if [ ! -f "$file" ]; then
    echo "$mod/wit/deps/watane-host/$name is missing" >&2
    bad=1
    return
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    got=$(sha256sum "$file" | cut -d' ' -f1)
  else
    got=$(shasum -a 256 "$file" | cut -d' ' -f1)
  fi
  if [ "$got" != "$want" ]; then
    echo "$mod/wit/deps/watane-host/$name differs from Watane rc.10: sha256 $got, want $want" >&2
    bad=1
  fi
}
for mod in mock kernel/wasm provider provider-checked; do
  check_copy "$mod" host.wit "$host_want"
  check_copy "$mod" accounts.wit "$accounts_want"
done
if [ "$bad" != 0 ]; then
  echo "copy the named WIT files from Watane rc.10 host/wit/v0.2.0" >&2
  exit 1
fi
echo "host.wit and accounts.wit copies match Watane rc.10"
