#!/usr/bin/env python3
"""S576 AC7: check profile and skill offerers against the published async WIT.

Usage: offers-conformance.py PATH_TO_OFFERING_MOD

The mod must vendor the kernel's offers interface in wit/deps and provide a
buildable logic crate. watane-dev test checks its exported component ABI.
"""

from pathlib import Path
import subprocess
import sys


def interface(wit: str, name: str = "offers") -> str:
    start = wit.index(f"interface {name} {{")
    return wit[start : wit.index("\n}", start) + 2]


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    mod = Path(sys.argv[1]).resolve()
    kernel = Path(__file__).resolve().parents[1]
    world = (mod / "wit/world.wit").read_text()
    kinds = [name for name in ("offers", "skill-offers") if f"export mods:agent/{name}@0.2.0;" in world]
    if not kinds:
        print("C-offers-async: world must export offers or skill-offers", file=sys.stderr)
        return 1
    kernel_wit = (kernel / "wit/world.wit").read_text()
    for name in kinds:
        expected = interface(kernel_wit,name)
        matches = [p for p in (mod / "wit").rglob("*.wit") if f"interface {name} {{" in p.read_text()]
        if not any(interface(p.read_text(),name) == expected for p in matches):
            print(f"C-offers-async: vendor the kernel's {name} WIT verbatim", file=sys.stderr)
            return 1
    return subprocess.call(["watane-dev", "test", "--dir", str(mod)])


if __name__ == "__main__":
    raise SystemExit(main())
