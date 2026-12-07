# Scripted agent sessions

Test-only Watane mod exporting `mods:agent@0.1.0` `sessions`. It is installed in test homes and cloud previews, never published or offered as a participant backend. It has no provider, HTTP, or subscription grants.

The mod's own page installs an answer with `script.install(profile, subject, answer, failed)`. `profile` is the capability role; `subject` is the exact `input` argument to `sessions.start` or `say`: ACP content blocks, or any other text, which is written as one text block. `answer` is the exact JSON ACP content block array returned in the agent message. An empty answer array is allowed. `script.clear` removes scripts and sessions. `sessions.profiles` lists the installed roles. A start for an unknown role or subject is refused. Each accepted start or `say` writes the user `message` and a running `turn` before the scripted agent `message` and `idle` `turn`, as the kernel does; input that is not a JSON array is written as one text block. `failed=true` writes `idle {failed}`. Scripts are shared fixture data, while sessions and keys belong to the calling client identity.

To build and run its Watane contract test, use watane-dev built from Watane v0.1.5-rc.1
(commit c480f1188516d0c5f7191084a07885f8f65c5d22). Older binaries, including the
v0.1.5-rc.1 release archive's dev binary, rewrite `wit/deps/watane-host/host.wit` to an older copy. `watane-dev` builds the mock
from vendored crates. A release install finds them beside its binary (`share/watane-dev/vendor`).
A watane-dev built from source, or a release that lacks that folder (watane-dev then reports
"the crate allowlist ... is missing"), needs the vendor folder made once per watane-dev version,
before the first `watane-dev test` or `serve` that builds the mock, from a Watane checkout of that
version:

```sh
sh <watane>/dev/scripts/vendor.sh ~/.cache/watane-dev/vendor
```

Set `WATANE_DEV_VENDOR` to use another folder. Then:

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
The `subject` argument is the exact input text and `answer` a JSON string, as described above.
A capability's `watane-dev test` contract cannot call this other mod's page;
use the served browser for script setup. The extra `script` import suggested
by `watane-dev add` is fixture control and should not be imported by clients.

`wit/deps/watane-host/host.wit` must stay byte for byte the copy the consumers (attitudes, rating)
carry; otherwise their `watane-dev add` of the mock fails with "provider dependency differs".
`factory/check-host-wit.sh` (in the gate) and mock-ci check it. `ui/page.test.mjs` pins the page's
feedback (`node --test mock/ui/page.test.mjs`, in the gate).
