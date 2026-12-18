# Partial requirement pins

These tests check part of an AGT-F requirement; the unchecked part remains open.
Currently, `.claude/factory/spec-trace.sh` does not count their AGT-F test citations
as `built`: its evidence search reads only the test lines that contain `F-`
followed immediately by an uppercase letter, and `AGT-F-` is followed by a digit.
An AGT-F citation on a line that also names such an id (as AGT-F-32 does beside
F-AGENT-9) is counted. For example, it reports AGT-F-22 as `claimed` from `factory/DONE.md`; an
`F-<UPPERCASE>` id added beside that citation would make it report `built`. A trace status does not establish
that the whole requirement is tested; use the checked and unchecked parts below.

| Requirement | Checked here | Unchecked here |
|---|---|---|
| F-AGENT-5 | `console/test/host/stage_c.mjs` checks a Claude launch waits for workspace consent; `kernel/tests/it/openai_loop.rs` checks plan consent refusal. | Watane's host and app own the subscription, credential and plan consent storage. |
| F-AGENT-7 | `console/test/host/stage_c.mjs` checks the origin client's folder question, listing and withdrawal. | Watane's app owns the participant's view and withdrawal of plan and toolset consents. |
| F-AGENT-9 | `provider-checked/logic/src/tests.rs` checks judge failure denial; `console/test/host/stage_e.mjs` checks a participant-selected checked provider on a scripted host. | Watane’s app and host own judge account consent and credential binding. |
| AGT-F-32 | `provider-checked/logic/src/tests.rs` checks that the judge sees nothing before initialization; `console/test/host/stage_c.mjs` checks a Claude launch waits for workspace consent. | The Watane app and host still need a joined checked-provider launch with workspace consent. |
| AGT-F-26 | `kernel/tests/it/openai_tools.rs` names AGT-F-26 on approved toolset listing, refusal before a call, and separate effect keys and outputs. `console/test/host/stage_d.mjs` names three served checks: two distinct approved tool results, refusal for an unapproved second origin, and a later approved session consuming the reserved tool reply. Its test client uses asynchronous sessions and host imports. All three checks passed with Watane rc.6 (`9463e838`) development binaries. In a Watane checkout at that rev, run `cargo build -p watane-dev -p watane-host --bins`; then from this repo's `console/` run `PATH=/path/to/watane/target/debug:$PATH npm run test:host:d`. | Watane owns origin-scoped consent and each tool mod call's budget. Two observed tool outputs do not prove separate host budgets; that still needs a direct host observation. The `--load` branch keeps the former fixture and remains unlinked under 0.2.0. |
| AGT-F-36 | `kernel/tests/it/s36_firing.rs` names the kernel deadline stop; `kernel/tests/it/openai_loop.rs` names the OpenAI turn-deadline assertion; `kernel/tests/it/s134_limits.rs` names the model-step, failed-tool and token caps, missing usage failure, Claude's native cap mapping, and Claude per-turn token totals beside their assertions, including a two-turn idle-before-result check. The same file tests the one tool-free summary step. `kernel/wasm/tests/production/role_stop.rs` names the served Stop assertion. `console/test/host/backend_s424.mjs` names the served OpenAI summary and step-cap stop. | The served Stop probe cannot yet distinguish its interrupt from the drive fallback. The kernel tests do not establish that a real Claude binary reports every usage shape. |
| AGT-F-60 | `kernel/wasm/tests/production/role_stop.rs` probes that an interrupt on the held session stays pending for 300 ms after Stop returns; installed-agent CI runs the served fixture. | The served probe cannot tell Stop's interrupt from the drive fallback. A separate flag for an interrupt started while the drive still held the reader would distinguish them. |
| #291 P2.5 (S512-5 AC3) | Checked-provider terminal priority is tested in `provider-checked/logic/src/tests.rs`. | The unchecked provider `events` unknown-session and gone call sites in `provider/logic/src/lib.rs` have no test; swapping the two literal codes still passes its unit suite. Those call sites need a host-fake stream test (also #291 P1.16). |
| AGT-J4 (Stage C protected folder) | `console/test/host/stage_c.mjs` checks a `~/.ssh` folder fails `bad-launch` before any app question. | The kernel allocates the session before the host rejects that folder; its failed record remains charged until the participant deletes it. |
| AGT-F-22 | `console/test/host/shell_s221.mjs` asserts the host launch's tools, sandbox flag, network domains, and web allows. | Workspace confinement of programs and web use. |

AGT-F-17, AGT-F-18, AGT-F-20, AGT-F-21, AGT-F-23, AGT-F-30,
AGT-F-35, and AGT-F-53 have no behavior in this repository to pin;
Watane's host or app holds those behaviors.

Stage D on Watane rc.6 (`9463e838`) exits 1 overall: 9 checks pass and 2 fail
(context meter and live usage-resume chunk). Those failures are separate from
AGT-F-26's three passing checks and need their own Stage D repair before the
whole served fixture is green.
The recorded rc.6 source build used a temporary Cargo vendor tree. To reproduce
that build when Cargo cannot resolve its dependencies directly, run `cargo vendor`
in the Watane checkout and point Cargo's crates.io source replacement at that
temporary tree for `cargo build -p watane-dev -p watane-host --bins`; remove the
source replacement after the build. The fixture also needs `fake-claude`, `openssl`,
and the `wasm32-wasip2` Rust target (AGENTS.md Stage D row).
