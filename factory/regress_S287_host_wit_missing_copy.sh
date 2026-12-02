#!/bin/sh
# regress_S287_host_wit_missing_copy (S287 r1 P1.1): check-host-wit.sh must fail, naming the file,
# when one of the four host.wit copies is missing, not pass with "host.wit copies match".
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/factory"
cp "$root/factory/check-host-wit.sh" "$tmp/factory/"
for mod in mock kernel/wasm provider; do
  mkdir -p "$tmp/$mod/wit/deps/watane-host"
  cp "$root/$mod/wit/deps/watane-host/host.wit" "$tmp/$mod/wit/deps/watane-host/"
done
if out=$(sh "$tmp/factory/check-host-wit.sh" 2>&1); then
  echo "check-host-wit.sh passed with provider-checked's host.wit missing: $out" >&2
  exit 1
fi
echo "$out" | grep -q 'provider-checked/wit/deps/watane-host/host.wit' || { echo "check-host-wit.sh did not name the missing copy: $out" >&2; exit 1; }
echo "check-host-wit.sh fails on a missing copy"
