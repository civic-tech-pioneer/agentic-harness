#!/bin/sh
# S287 (#241, #242): the mock's host WIT must be the bytes its consumers carry, or
# `watane-dev add` of the mock fails ("provider dependency differs") or rewrites theirs.
# The reference: watane v0.1.2 and later host/wit/host.wit, the copy attitudes and rating carry
# on main. When watane changes it, copy theirs here byte for byte and update the hash below;
# mock-ci compares with their main copies too.
want=9f547106501ed1a6f1c03e8e717b69973a2c0e5c177fe23184e3f20bd1771d63
file=$(dirname "$0")/wit/deps/watane-host/host.wit
if command -v sha256sum >/dev/null 2>&1; then
  got=$(sha256sum "$file" | cut -d' ' -f1)
else
  got=$(shasum -a 256 "$file" | cut -d' ' -f1)
fi
if [ "$got" != "$want" ]; then
  echo "mock host.wit differs from the consumers' copy: sha256 $got, want $want" >&2
  echo "copy wit/deps/watane-host/host.wit from attitudes or rating main into $file" >&2
  exit 1
fi
echo "mock host.wit matches the consumers' copy"
