#!/bin/sh
# S287 (#241, #242): each host WIT this project's mods carry must be the bytes the consumers carry,
# or a consumer's `watane-dev add` of the mock fails ("provider dependency differs"), and
# watane-dev rewrites a copy in place (the C5 suite's `add` of provider/ did) and dirties the checkout.
# The reference: watane v0.1.2 and later host/wit/host.wit, the copy attitudes and rating carry on
# main. When watane changes it, copy theirs to every file below byte for byte and update the hash;
# mock-ci compares the mock's copy with their main copies too.
want=9f547106501ed1a6f1c03e8e717b69973a2c0e5c177fe23184e3f20bd1771d63
root=$(cd "$(dirname "$0")/.." && pwd)
bad=0
for mod in mock kernel/wasm provider provider-checked; do
  file=$root/$mod/wit/deps/watane-host/host.wit
  if [ ! -f "$file" ]; then
    echo "$mod/wit/deps/watane-host/host.wit is missing" >&2
    bad=1
    continue
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    got=$(sha256sum "$file" | cut -d' ' -f1)
  else
    got=$(shasum -a 256 "$file" | cut -d' ' -f1)
  fi
  if [ "$got" != "$want" ]; then
    echo "$mod/wit/deps/watane-host/host.wit differs from the consumers' copy: sha256 $got, want $want" >&2
    bad=1
  fi
done
if [ "$bad" != 0 ]; then
  echo "copy wit/deps/watane-host/host.wit from attitudes or rating main over each file named above" >&2
  exit 1
fi
echo "host.wit copies match the consumers' copy"
