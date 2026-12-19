#!/bin/sh
# The canonical bytes are Watane S596 (8a8a4c58) host/wit/v0.2.0/{host,accounts}.wit.
# Every mod carries both files: watane-dev compares the whole dependency directory.
host_want=515b90ada14ab3aecec9bf88ae4333f72afa19875abb5b4cb0e10fc2bf674f48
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
    echo "$mod/wit/deps/watane-host/$name differs from Watane S596: sha256 $got, want $want" >&2
    bad=1
  fi
}
for mod in mock kernel/wasm provider provider-checked; do
  check_copy "$mod" host.wit "$host_want"
  check_copy "$mod" accounts.wit "$accounts_want"
done
if [ "$bad" != 0 ]; then
  echo "copy the named WIT files from Watane S596 host/wit/v0.2.0" >&2
  exit 1
fi
echo "host.wit and accounts.wit copies match Watane S596"
