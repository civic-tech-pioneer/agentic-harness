#!/usr/bin/env python3
"""Check an offering mod against the published C-offers-async WIT.

Usage: offers-conformance.py PATH_TO_OFFERING_MOD

The mod must vendor the kernel's offers interface in wit/deps and provide a
buildable logic crate. watane-dev test checks its exported component ABI.
"""

from pathlib import Path
import subprocess
import sys


def interface(wit: str) -> str:
    start = wit.index("interface offers {")
    return wit[start : wit.index("\n}", start) + 2]


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    mod = Path(sys.argv[1]).resolve()
    kernel = Path(__file__).resolve().parents[1]
    expected = interface((kernel / "wit/world.wit").read_text())
    matches = [p for p in (mod / "wit").rglob("*.wit") if "interface offers {" in p.read_text()]
    if not any(interface(p.read_text()) == expected for p in matches):
        print("C-offers-async: vendor the kernel's offers WIT verbatim", file=sys.stderr)
        return 1
    world = (mod / "wit/world.wit").read_text()
    if "export mods:agent/offers@0.2.0;" not in world:
        print("C-offers-async: world must export mods:agent/offers@0.2.0", file=sys.stderr)
        return 1
    return subprocess.call(["watane-dev", "test", "--dir", str(mod)])


if __name__ == "__main__":
    raise SystemExit(main())
