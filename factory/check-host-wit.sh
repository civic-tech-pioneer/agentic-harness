#!/bin/sh
# S287 (#241, #242): each host WIT this project's mods carry must be the bytes the consumers carry,
# or a consumer's `watane-dev add` of the mock fails ("provider dependency differs"), and
# watane-dev rewrites a copy in place (the C5 suite's `add` of provider/ did) and dirties the checkout.
# The reference is attitudes main (sha256 79095112), copied byte for byte to
# all four mods. Rating main currently carries the preceding copy (129b2273);
# mock-ci checks that explicit transition state until rating updates.
want=79095112f9a9b10c7b904d10935dac654146fd66e71f893be0e852aae8346108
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
  echo "copy wit/deps/watane-host/host.wit from attitudes main over each file named above" >&2
  exit 1
fi
echo "host.wit copies match the consumers' copy"
