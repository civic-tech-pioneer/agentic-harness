#!/bin/sh
# S421 r1 P1.1: the guard rejects and names a vendored copy with different bytes.
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/factory"
cp "$root/factory/check-host-wit.sh" "$tmp/factory/"
for mod in mock kernel/wasm provider provider-checked; do
  mkdir -p "$tmp/$mod/wit/deps/watane-host"
  cp "$root/$mod/wit/deps/watane-host/host.wit" "$tmp/$mod/wit/deps/watane-host/"
done
echo >> "$tmp/provider/wit/deps/watane-host/host.wit"
if out=$(sh "$tmp/factory/check-host-wit.sh" 2>&1); then
  echo "passed with a differing copy: $out" >&2
  exit 1
fi
echo "$out" | grep -q 'provider/wit/deps/watane-host/host.wit differs' || {
  echo "did not name the copy: $out" >&2
  exit 1
}
echo "check-host-wit.sh rejects a differing copy"
