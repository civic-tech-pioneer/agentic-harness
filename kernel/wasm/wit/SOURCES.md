# Where the vendored WIT comes from

| File | Source | Commit |
|---|---|---|
| `deps/watane-host/host.wit` | watane `host/wit/v0.2.0/host.wit` (`watane_host::HOST_WIT`) | watane `8a8a4c58` (S596) |
| `deps/claude-code/world.wit` | this repository's `provider/wit/world.wit`, as `watane-dev add ../../provider --dir kernel/wasm` copies it | this branch |
| `deps/agent-0-2-0/old.wit` | the 0.2.0 offers and skill-offers collect declarations previously in `world.wit`; they stay as imports for installed offerers | this branch |

`host.wit` is byte-exact: `watane-dev check` rewrites it whenever its bytes differ from the
`HOST_WIT` of the watane-dev that runs (dev TECHNICAL 5.1 step 2), so it carries no comment of its
own and its commit is recorded here. `provider/wit/deps/watane-host/host.wit` is the same file.
When a newer watane-dev rewrites it, update the commit in this table in the same commit.

## C-offers-async

`world.wit` imports `mods:agent/offers@0.2.0` from the old package dependency. An offering mod vendors its
`interface offers` block verbatim, exports it from an async-model world, and
implements `profiles` as an async function returning the refusal-bearing
result. After vendoring the kernel with `watane-dev add`, run
`python3 kernel/wasm/tests/offers-conformance.py PATH_TO_OFFERING_MOD` from
this checkout. The check compares the exact WIT block and runs the offering
mod's `watane-dev test` to check the component ABI.
