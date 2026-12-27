# agentic-harness: where things are, for agents

The agent layer of watane: a kernel mod that runs Claude Code and ChatGPT
sessions for other mods, its providers, and the console, the kernel's own
page. Its small host part lands in watane (`../../watane`), never here.

## Find the right document

| You need | Read |
|---|---|
| Why, priorities, non-goals | `design/VISION.md` |
| What it does, journeys | `design/FUNCTIONAL.md` |
| How: interfaces, state, rules, tests, stages and budgets | `design/TECHNICAL.md` |
| The console (the kernel's page): its charter, requirements and rules | `design/console/VISION.md`, `FUNCTIONAL.md`, `TECHNICAL.md` |
| What the console looks like | the canvas row "Revision 2" of [watane agent frontend](https://claude.ai/artifact/8jz2aHuaPo2REtKQyMt89e), with `design/console/TECHNICAL.md` (section 18) |
| What is built, what is next | `factory/PLAN.md`; one task's brief: `factory/tasks/<id>.md` |
| Which requirement pins are partial | `factory/PARTIAL-PINS.md` |
| How the build process works | `.claude/factory/README.md` |
| watane's own rules (host, pkg, app, dev) | `spec/` and `<sub>/TECHNICAL.md` in the watane checkout |

## How to treat them

- **The chain decides.** `design/VISION.md`, then `design/FUNCTIONAL.md`,
  then `design/TECHNICAL.md`, then code. When two disagree, fix the lower one
  at once, and fix each file that cites it. The open points are the items
  the PLAN lists under "Waiting on the human"; they are the human's, and a
  slice that depends on one waits for the answer. The answered ones (N1–N11,
  R1; N5 on 2026-11-27: (a)) are rules in the specs.
- **Backend first.** `design/TECHNICAL.md` (and 3.1–3.10 of
  `design/FUNCTIONAL.md`) is the backend; `design/console/` is the console. When a choice or the time left pits it
  against the console, the backend wins. The console uses only the kernel
  interface every client has. If it needs more, add that to the backend
  sections first.
- **The console's scope is the canvas target**, not more. Anything past it is
  `FUNCTIONAL.md` section 5.
- **Contracts and records.** The three `design/` specs and this file are
  contracts. These are records: read them for why, never cite them as the
  rule, and do not rewrite their history:
  - `design/ARCHITECTURE-PROPOSAL.md` and `design/REVIEW-*.md`;
  - `design/COMPARISON-*.md`;
  - `design/FRONTEND.md` and `design/FRONTEND-2.md`;
  - `research_notes/` and `proto/`.
- **Ask the human** only to go against `VISION.md`, to weaken a security
  check (`TECHNICAL.md` section 14), or to settle an open point.

## Tests

Each behaviour is proven at the lowest level that shows it
(`.claude/factory/README.md`, test pyramid).

| Level | Command |
|---|---|
| Gate (links, mod contract, kernel, console) | `factory/gate.sh` (runs `.claude/factory/check-mod.sh`, then each part below that exists; the console part ends with `npm run typecheck`) |
| Kernel crate | `cargo test` in `kernel/` (a workspace: the crate and `kernel/wasm`, the mod's wrapper, whose host-independent mappings it tests natively) |
| Kernel component | `cargo build --release --target wasm32-wasip2 -p agent-mod` in `kernel/`, copied to `kernel/wasm/logic.wasm` (prebuilt logic, watane dev 7.1; git-ignored); the gate does both. `watane-dev test --json` in `kernel/wasm/` needs `ui/` copied there and a watane-dev that links host 19 (not before watane S96) |
| Timer origin on Watane (slow) | `kernel/wasm/tests/harness/run.sh` tests Harness default and override on a disposable build of the kernel. `kernel/wasm/tests/production/run.sh` tests the real scheduler with scripted Responses. Both need Watane S136 or later. Both scripts need a Watane source checkout at `../../watane` relative to `kernel/` or at `WATANE_SRC`. Installed-agent CI runs both scripts on Watane v0.2.0-rc.2. Both client builds write to `$watane/target` in that checkout unless `CARGO_TARGET_DIR` is set. Set `WATANE_SRC` to override the checkout for the production scheduler check too. |
| Scripted sessions mock | `cargo test --lib`, `cargo clippy --all-targets -- -D warnings`, and `cargo build --release --target wasm32-wasip2` in `mock/logic/`; copy the component to `mock/logic.wasm`, then `watane-dev test --json` there (in the gate when installed, and always in `mock-ci`). The mod is test-only and exports the same `sessions` WIT as the kernel. |
| Simultaneous served mock roles | `python3 tests/role_mock.py` from the project root (in the gate, after the mock component build); `python3 tests/role_mock.py 20` repeats the same held-pair check twenty times. Needs a matching Watane host and `watane-dev`. Each round leaves two stored sessions, so the script accepts at most 31 rounds. |
| Checked provider | `cargo test` in `provider-checked/logic/` (in the gate): the judged sequence of TECHNICAL 10 on a fake host, the scripted judge played as raw System One bodies; no test reaches a real judge |
| Console views | `npm test` in `console/` (in the gate) |
| Console page (slow) | `npm run test:slow` in `console/`: Chromium layout and open-at-the-end checks; run before a console slice delivers |
| Stage A on watane's real host | `npm run test:host` in `console/`: needs `watane-dev` and `watane` of watane rev c2a7d4d or later on `PATH` (S101: a machine with no IPv6 loopback is served on 127.0.0.1 alone); exit 2 means not run; by hand, not in the gate. Its ask-expiry check waits out the host's 10-minute ask deadline (about 14 minutes in all) |
| Installed release journey (slow) | `npm run test:installed` in `console/` with `WATANE_BIN_DIR` set to the Watane build directory containing `watane-app` (feature `driver`), `watane-dev`, and `fake-claude` (S39). Needs a desktop session or Xvfb. Exit 2 means not run (`WATANE_BIN_DIR` unset, or a binary missing from it). CI runs install and settings; `npm run test:installed:owner` explicitly runs the answered-ask journey after watane#626 supplies verified owner presence. |
| Console journey on served host (slow) | `npm run test:host:console` in `console/` with Watane v0.2.0-rc.2 `watane-dev`, `watane`, `fake-claude`, Cargo with `wasm32-wasip2`, and Chromium. The owner-present answered-ask journey runs in installed-agent CI. |
| Stage B budgets (slow) | `npm run test:load` in `console/`: 8 fake sessions for 2 owners on `watane-dev serve`, item delay and Stop measured at the page (TECHNICAL 16 "Budget record"); needs `watane-dev`, `fake-claude`, `cargo` and `python3`; exit 2 means not run; by hand, on a quiet machine. The state bytes per entry: `cargo test -- --ignored s36_load` in `kernel/` |
| Stage C on a participant home (slow) | `npm run test:host:c` in `console/`: S38's outcomes 1 to 4 on a home whose app is a fake `Confirm` (`console/test/host/home`, `stage-c-home`, linked against `watane-host` of `WATANE_SRC`, else the watane checkout whose `target/` holds `watane-dev`), and outcomes 2 and 4 on `watane-dev serve`; needs `watane-dev` and `fake-claude` of watane S103 or later, `cargo`, `python3` and Chromium; exit 2 means not run; by hand, not in the gate |
| Stage C budgets (slow) | `npm run test:load:c` in `console/`: the stage B load on that home, each of the 8 sessions started in a folder new to it, so each launch asks and the fake app grants its consent; Stop's budget 2 s (TECHNICAL 17 row C, the kernel and host part on the fake); the writer's busy share only when `WATANE_SRC` has `console/test/host/home/commit-clock.patch` applied (else it prints "not measured"); same needs as `test:load` plus `WATANE_SRC`; exit 2 means not run; by hand, on a quiet machine |
| Stage D on a scripted preview (slow) | `npm run test:host:d` in `console/` with `watane-dev`, `watane` and `scripted-responses` built from Watane rc.6 (`9463e838`), plus `fake-claude`, `openssl`, Cargo with `wasm32-wasip2`, and Chromium. The test requires `serve --script` before it starts a session. On that development host the three AGT-F-26 checks pass; the full Stage D run has two other failures (context meter and live usage-resume chunk), recorded in [PARTIAL-PINS.md](factory/PARTIAL-PINS.md). Exit 2 means a prerequisite is missing. A host that rejects `serve --script` gives exit 1. |
| Stage D mixed load (slow) | `npm run test:load:d` in `console/` with the stage D preview tools, `fake-claude` and Python 3. Measures page latency, Stop, cadence and writer busy share for eight sessions of each backend across two owners. Use the instrumented Watane preview tools described in [the Stage D fixture guide](console/test/host/stage-d-tools/README.md); on stock, uninstrumented Watane it exits 1 ("missing telemetry"). Exit 2 means not run (a prerequisite the line names). By hand, on a quiet machine, not in the gate. |
| Stage D state I/O (slow) | `cargo test s128_stage_d_state_bytes_per_step -- --ignored --nocapture` in `kernel/`. Measures four-job Responses steps with the fake host at 10 and 1,000 steps. |
| Stage E on a scripted preview (slow) | `npm run test:host:e` in `console/` with `watane-dev`, `watane`, `scripted-responses` and `fake-claude` from Watane `5d3b22d9`, Cargo with `wasm32-wasip2`, and Chromium. Runs the checked provider with the scripted judge. Exit 2 means a prerequisite is missing. Run by hand outside the gate. |
| Stage F on a preview (slow) | `npm run test:host:f` in `console/` with `watane-dev`, `watane` and `fake-claude` from Watane v0.2.0-rc.2, Cargo with both `wasm32-wasip2` and `wasm32-wasip3` targets (the latter may require a newer toolchain), and Chromium: AGT-J7 on `watane-dev serve` with dev's fake profile answers, the manager page in Chromium and the 0.2.0 stand-in client `console/test/host/factoryclient` (profile and skill offers in `factoryoffers`, a skill-only offerer in `skilloffers`, and a failing mod in `badoffers`). Its S576 skill case uses the rc.2 `skill-store` and `skill-remove` fake app answers. Installed-agent CI runs it. Exit 2 means a prerequisite is missing, including either target; exit 1 means a test failure. |
| A2 outcome 3: C5 on the installed releases (nightly, best effort) | `factory/c5-installed-mac.sh` on a Mac with `WATANE_BIN_DIR` set to a Watane build directory (v0.2.0-rc.2 or later) holding `watane-app` (feature `driver`), `watane-dev` and `fake-claude`: runs `npm run test:installed` with `INSTALLED_C5=1`, so after the loopback release and the fresh install the C5 client, installed in the app, runs C5's assertions with fake Claude. Loopback only, no real provider; prepare `console/node_modules`, the crates and watane-dev's allowlist once while online. Exit 0 on pass, non-zero on fail (2: not run); its last line is the result. The deputy schedules it nightly on the human's Mac; a failure is reported, not blocking. S425 owns the installed console checks. |
| C5 shared sessions on served host (slow) | `npm run test:host:c5` in `console/` with Watane v0.2.0-rc.2 source-built `watane-dev`, `watane`, `fake-claude`, Cargo with `wasm32-wasip2` and `wasm32-wasip3`, and Chromium: the same tool-less fixture client awaits `role-turn` and reads a direct attach pipe against the real kernel and scripted mock. The mock leg has no provider or subscription. CI runs it in `mock-ci.yml` on macOS and `installed-agent.yml` on Linux. Exit 2 means prerequisites are missing locally. |
| Role capacity and Stop on Watane (slow) | `bash kernel/wasm/tests/production/run_role_capacity.sh role_capacity` and `bash kernel/wasm/tests/production/run_role_capacity.sh role_stop`: build disposable kernel and provider mods against Watane rc.2, then prove a full provider slot returns `unavailable` and Stop ends a sleeping fake Claude process. The `installed-agent` CI job runs both. |
| Scripted backend turns on served host (slow) | `npm run test:host:backend` in `console/` with v0.2.0-rc.2 source-built `watane-dev`, `watane`, `fake-claude`, `scripted-responses`, Cargo with `wasm32-wasip2`, and Chromium: the fixture client awaits an OpenAI turn through a usage pause, stops a pending turn, and verifies a one-step model cap and summary. CI runs it in `installed-agent.yml`; its S576 skill case also needs rc.2 `skill-store` answers. It uses only fixture account credentials. Exit 2 means prerequisites are missing locally. |
| Shell profile on a preview (slow) | `npm run test:host:shell` in `console/` with `watane-dev`, `watane` and `fake-claude` of Watane `4b9a31ca` (S220 merged: `claude-code-shell.start`) or later, Cargo with `wasm32-wasip2`, and Chromium: S221's outcomes on `watane-dev serve` with dev's fake profile answers: a shell profile the host would refuse is refused before any question; a host-refused start shows its cause; a shell session starts through the shell grant (the fake's `--settings=` holds the sandbox and one `WebFetch(domain:)` allow per domain) and its `Bash` turn streams. Exit 2 means a prerequisite is missing. By hand, outside the gate. |
| Probes of the real programs | `proto/claude-probes/probes.py`, `proto/agent-spike/chatgpt-probes.py` (by hand, after a `claude` update) |

## Do not touch

- `.claude/skills/foreman`, `.claude/agents/`, `.claude/factory/`,
  `.github/workflows/factory-ci.yml`: the factory's copy, written by
  `watane-mods/factory/bin/sync.sh`.
- `ui/` by hand: the console build writes it from `console/`.

When the first slice adds the mod code, `watane-dev` writes its own guide to
a mod folder. Merge that guide into a section of this file; never let it
replace this file.
