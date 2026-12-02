# Scripted agent sessions

Test-only Watane mod exporting `mods:agent@0.1.0` `sessions`. It is installed in test homes and cloud previews, never published or offered as a participant backend. It has no provider, HTTP, or subscription grants.

The mod's own page installs an answer with `script.install(profile, subject, answer, failed)`. `profile` is the capability role; `subject` is the exact JSON `input` argument to `sessions.start` or `say` (ACP content blocks). `answer` is the exact JSON ACP content block array returned in the agent message. An empty answer array is allowed. `script.clear` removes scripts and sessions. `sessions.profiles` lists the installed roles. A start for an unknown role or subject is refused. Each accepted start or `say` writes the user `message` and a running `turn` before the scripted agent `message` and `idle` `turn`, as the kernel does; input that is not a JSON array is written as one text block. `failed=true` writes `idle {failed}`. Scripts are shared fixture data, while sessions and keys belong to the calling client identity.

To build and run its Watane contract test, use watane-dev v0.1.1 and ensure its vendored crate allowlist is available at `~/.cache/watane-dev/vendor` (or set `WATANE_DEV_VENDOR` to that directory):

```sh
cd mock/logic
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/agent_mock.wasm ../logic.wasm
cd ..
watane-dev test --json
```

A capability test installs this mod in a disposable home, links its
`mods:agent@0.1.0/sessions` import to the mock, opens the mock page to install
its role/subject answers, then runs its ordinary client calls. The production
kernel is installed in a separate home and uses the same client WIT. The
mock's `script` export is fixture control, not a capability client grant.

To script a capability preview, build the mock as above, run
`watane-dev add <path-to-mock>` from the capability mod, and start
`watane-dev serve --json`. In `result.pages`, open the page with slug `agent`.
The page form installs an answer, or a browser test on that page calls
`window.watane.call("script.install", {profile, subject, answer, failed})`.
The `subject` and `answer` arguments are JSON strings as described above.
A capability's `watane-dev test` contract cannot call this other mod's page;
use the served browser for script setup. The extra `script` import suggested
by `watane-dev add` is fixture control and should not be imported by clients.
