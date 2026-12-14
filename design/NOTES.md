# Notes: records moved out of the contracts

A record (`AGENTS.md`, "Contracts and records"): read it for why, never cite it as a rule. Each part
below was moved whole from a contract when the specs were brought under the spec skills
(`LOG.md`, 2026-12-14); the contract keeps the rule, and this file keeps the story.

## From FUNCTIONAL section 2: the rows accepted for watane's `spec/FUNCTIONAL.md` (N3)

watane's `spec/FUNCTIONAL.md` now holds these rows (`F-AGENT-5` to `F-AGENT-9`, journey J11); this
repository cites them there.

- **F-AGENT-5** With the participant's consent, a mod can run agent sessions on the participant's own Claude or ChatGPT subscription. watane holds no key and runs no service for it. (agent layer)
- **F-AGENT-6** An agent session is private to the client that started it. The client may publish what it chooses.
- **F-AGENT-7** The participant decides, for each client mod, the folders, the plan and the toolsets its agents may use, sees them, and withdraws each one.
- **F-AGENT-8** The participant defines the profiles of agents. A client can only narrow a profile.
- **F-AGENT-9** The participant can pick a provider that checks each agent step with a judge of their choice. A check that cannot be done denies.
- **J11** Run agents from a mod (section 4).

The answers to the proposal's open points (`ARCHITECTURE-PROPOSAL.md` section 15, `N<n>`) came from
the human on 2026-11-20, N11 of FUNCTIONAL too, and N5 on 2026-11-27 ((a): the Claude grant with
shell and web). Each answer is a rule in the section that owns its fact.

## From TECHNICAL 9.9: the stage A probe, removed when stage B linked the unchecked provider

### 9.9 The stage A probe (removed)

Removed in S35, when stage B linked the unchecked provider: the interface
`probe` of 2.3, its code and tests, and the console's probe session. The
rules below are the record of what stage A ran.

Stage A has streams and timers but no provider (17), so no session of 9.3
can run a turn. The probe gives the console a real kernel stream all the same:
a session whose entries the kernel writes itself, one per timer firing. It
is the kernel's part of V8 (16): host timer, kernel, owner stream, page. It
is removed when stage B links a provider (the interface `probe` of 2.3, this
section, and its code).

- `probe.start(key, count, every-ms)` is an owner call like `start` (9.3):
  the owner is `caller.identity()`, `key` a client key (9.1; a repeat with the
  same key answers the same id and changes nothing), and it counts against
  the owner's sessions and the quota as `start` does. `count` is 1 to 1 000
  and `every-ms` 100 to 60 000, else `refused` with one refusal naming the
  field. At the session-timer cap (9.3: 240 kernel-wide, 120 per owner) it is
  refused `busy`, naming the cap, and writes nothing. It makes a session record with `backend` `probe`, `profile` empty,
  `title` `Numbered items`, turn `idle`, no provider stream and no client
  input, and the deadline `{what: "probe", at: now + every-ms}` on the session
  timer (7, 9.3).
- Each firing of the session timer with the `probe` deadline due appends the
  next entry, `message` `{role: "agent", content: [{type: "text", text:
  "Item <n> of <count>"}]}`, with `n` from 1, through the same store-and-push
  path as a provider's finished entry (9.4: one write, then the push to the
  session's live owner stream when there is one, with its index), and sets
  the next deadline at `now + every-ms` until the `count`th entry. The
  record keeps `n` and `count` (`probe {n, count, every-ms}`), so the firing
  reads only the record.
- `attach`, `read`, `list`, `rename`, `delete` and `cancel` act on a probe
  session as on any (`cancel` drops its deadline, so no more items come).
  `say`, `answer`, `interrupt`, `queued`, `unqueue` and `take-back` are
  refused `backend("a probe session takes no input")`.
- A firing during a full owner stream stores the entry and drops the live
  stream `lagging` (9.4), as for a provider's entry; the page reattaches
  after its last index and misses and doubles nothing.

## From TECHNICAL 16: the migration note on the 0.1 cases

The numbered 0.1 host-stream and callback cases below are migration records,
not an instruction to reintroduce those imports or exports. Their product
outcomes (ordering, privacy, restart and consent) are tested through the
S424 cases and the new 0.2.0 pipes.

## From TECHNICAL 16: the probes table as it stood, with who ran each and when

**Probes named here.** These V ids are probe ids, not watane's `V<n>` goals
of `spec/VISION.md`.

| Id | What it checks | Run by | Result recorded in |
|---|---|---|---|
| V6 | the cost of one item through watane's call path: with no write, and with one state write (one full fsync) | done (`proto/stream-cost-bench`) | `ARCHITECTURE-PROPOSAL.md` section 18; it is why 9.4 writes once per finished entry, never per delta |
| V7 | latency of one judge check (`pre-tool-check`) on a real judge account | done, the deputy on the Mac, 2026-11-25, on Jev (TypeSafe System One): p50 173 ms, p95 267 ms, max 846 ms per call, a new TLS connection each, 2 questions | `ARCHITECTURE-PROPOSAL.md` section 18 |
| V8 | the stage A prototype through three layers (host stream, a mod consumer, a page consumer): order, delay and the cost of one fsync per commit (7, N4) | stage A | "V8 record", at the end of this section (numbers; whether to change 7 is the human's) |
| V26 | whether a subagent prompt that starts with `/` runs a skill (14) | S1, held | `ARCHITECTURE-PROPOSAL.md` section 18 |
| V27 | whether the shell grant's sandbox blocks loopback (14) | S1, breached | `ARCHITECTURE-PROPOSAL.md` section 18 |

## From TECHNICAL 16: V8 record and Budget record

**V8 record.** Empty until stage A fills it: the numbers of V8 (order and
delay through the three layers, the cost of one fsync per commit), the date
and the machine. Whether to change 7 is the human's.

**Budget record.** Empty until a stage's load test (kind "Load") runs: for
each stage A–F, the p95 numbers of the budget table in 17, the date and the
machine. A stage is done only within its budgets.

- **Stage B.** The current Stage B/C source-spacing check allows three
  times the nominal gap: 60 ms for deltas and 600 ms for entries, including
  both window edges (`load_check.mjs`). The S36 two-times figures below are
  historical measurements.
- **Stage B** (S36, 2026-11-23, remeasured in S36 r1, r2 and r6; r6: `Linux 6.18.44-fc-v819 x86_64`, 4 cpus, a cloud
  VM with a real fsync, load average 3.5 to 5.1 from the run itself; watane `slice/s100` at ef94a58).
  `npm run test:load` in `console/` (`console/test/host/load_b.mjs`): 8 sessions on dev's fake
  `claude` in `watane-dev serve`, 4 for `page`, each shown in its own Chromium page, and 4 for the
  test mod `local/loadclient` (its `access/` seeded into the stopped preview, a test-only reach),
  all started together, each on the fake's `load` at 50 deltas and 5 entries of 4 096 bytes a
  second for 8 s, then Stop. Latency counts only once all 8 fakes loaded together, with no idle
  stretch, all through a common window of at least 6 s ending at the first Stop (8.0 s in each pass), as a
  maximum spacing (r6 F6.3, the deputy's rules): for each fake and kind, no gap between consecutive
  stamps, nor from the window's start to the first or from the last to its end, exceeds twice the nominal
  spacing in that original r6 record, 40 ms for deltas and 400 ms for entries; and only for the items written in it (S36 r2 F2.3: a run with
  one idle client fails; S36 r3 F3.5: sources that load in turn, not together, fail; S36 r4 F4.3: bursts at the
  edges of 2 s bins around an idle 2 s fail; S36 r6 F6.3: the real run's jitter, gaps of 28.5 ms and 205 ms,
  passes, and a gap over 40 ms or 400 ms fails, at the edges too in that record; r5's 25 ms rule failed every real run by
  up to 3.5 ms of timer jitter). The passes below were measured under the r6 check. Each page session is paired with its fake by identity (the fake's
  first input, `load <k>`, which a test-only wrapper that stamps each stdout write records), and
  every line its fake wrote before Stop reached its page exactly once (about 1 750 per run, none
  missing, none twice, none from another session). Item delay, the fake's stdout write to the
  item's arrival at the Chromium page's `watane.on` handler, p95 over the page's 4 sessions:
  15.6, 26.7, 11.5 ms in three passes in a row over 1 754 to 1 759 items (max 106 to 243 ms; budget 100). The
  page's Stop button to exactly `idle {interrupted}` in that page, p95: 15.7, 26.3, 15.3 ms
  (budget 1 000). State bytes read and written per finished entry (kernel crate,
  `cargo test -- --ignored s36_load`, the mean over 30 entries of 4 KiB after 10 deltas each):
  74 613 at 10 entries, 81 257 at 10 000 (ratio 1.09; budget 2 MiB, within 10%), after the fix
  that a text delta reads no record (case 56, P09). The writer busy share is the host's, measured
  by watane S100 at this load (20%, host 15, "Stage B host record"; budget 50%). Transcripts of
  10 000 entries were not run on the host: the per-entry state bytes, the one figure that could
  grow with them, are the crate's. The first record timed raw Node socket arrivals and
  paired sessions with fakes by their delays; S36 r1 (F1.8) replaced it with these browser
  measurements; S36 r2 added the common-window rate check and remeasured; S36 r3 made it hold in every 2 s
  subwindow and remeasured (watane `slice/s100` at fdb3d9a); S36 r4 made the windows slide
  (`console/test/host/load_check.mjs`, a pure function with its test); S36 r5 made it a maximum spacing of 25 ms and
  250 ms, which the real run failed by timer jitter alone (review r6: worst 28.5 ms); S36 r6 set it at twice the nominal
  spacing and remeasured (the figures above). A host that exits as a zombie no one reaps (a container's init) counts as
  stopped (`/proc/<pid>/stat`).
- **Stage F** (2026-11-26; `Linux 6.18.44-fc-v880`; 4 cpus; a cloud VM). State bytes
  only, on the fake host: `cargo test s134_stage_f_state_bytes_per_step -- --ignored --nocapture`
  in `kernel/` (`kernel/tests/it/s134_budget.rs`). The fixture of 17: 2 owners, 1 root each, 2
  simultaneous `task` children per root, each child one step with 2 open tool jobs, the root
  compacting every tenth step; the mean over 128 steps of each root after 10 and after 1 000 steps
  of history (a window that spans whole 64 KiB chunk cycles, as D's 128 steps do; over 32 steps
  the 1 000-step figure read 42% over the 10-step one by chunk phase alone). Bytes read and written:
  per root step (its dispatch call) 145 206 at 10 and 158 240 at 1 000 (+9.0%); per child step
  (its two jobs and its answer, which resolves the root's call) 160 577 and 176 107 (+9.7%); the
  whole cycle (root step and both children) 466 362 and 510 454 (+9.5%); budget 4 MiB per step,
  within 10%. The thin margin is the chunk phase of a finite window. p95 per step (S134 r1,
  same run shape, 2026-11-26): root 232 992 at 10 and 247 311 at 1 000, child 266 047 and
  276 991, each within 4 MiB; the means of that rerun were within 0.4% of those above; the 10% history tolerance holds for
  the p95 series too (+6.2% root; +4.1% child). A Stop of each root with two
  live children (`interrupt`: all four children and both roots `interrupted`, the roots' lists
  empty) costs 300 261 bytes for the two roots at 10 and 485 525 at 1 000. Page-level budgets
  (item delay, Stop through the last child at the page, writer busy share): not measured (needs
  watane-dev), a known limit (the deputy's ruling on S134 r1 F1.9); no stage F page runner exists
  yet.

- **Stage F skill lookup** (S148 r1, 2026-11-27, Linux 6.18.57 x86-64,
  AMD EPYC 9V74, five visible CPUs with a four-CPU quota, fake host).
  Each root pins a 1,000 KiB reference body with a short description.
  The root delegates without loading the reference. Each child calls its
  smaller `skill` beside two tool jobs.
  `cargo test s148_stage_f_skill_state_bytes_per_step -- --ignored --nocapture`
  in `kernel/` measures the means at 10 and 1,000 history steps. Root 148,058
  and 161,071 bytes, child 169,651 and 185,134 bytes, and whole cycle 487,362
  and 531,340 bytes. The p95 values were 235,316 and 249,625 bytes per root
  step, and 274,851 and 285,769 bytes per child step. Both series stayed
  within the 4 MiB and 10% budgets. Page-level Stage F budgets have the same
  limit as the S134 measurement.

- **Stage F near-limit child admission** (S148 r2, 2026-11-27,
  Linux 6.18.57 x86-64, AMD EPYC 9V74, five visible CPUs with a four-CPU
  quota, fake host). On a fresh root, dispatching one `task` to a delegate
  with an ASCII `SKILL.md` at the 1 MiB skill limit (file name plus body)
  read 1,056,376 bytes and wrote 1,053,759 bytes, or 2,110,135 bytes per
  admitted child for that step.
  `cargo test s148_delegate_skill_admission_state_bytes_at_limit -- --nocapture`
  in `kernel/` records this cost. Each admission reads the delegate
  profile and writes the child's own snapshot. Multiple near-limit
  admissions in one root step can exceed 4 MiB. The deputy accepted this
  admission cost as a known limit. The skill lookup series above measures
  admissions whose child snapshots are small.

- **Stage D** (S128 r1, 2026-11-25, Linux 6.18.57 x86-64, 5 visible CPUs
  with a 4-CPU quota, load average 4.20/2.81/2.24, Watane `548b4e1b` with the
  test-only pacing and commit trace patch in `console/test/host/stage-d-tools/`).
  The Stage D runner checks Claude output gaps against 60 ms. Its
  `npm run test:load:d:cut` (`--controlled-cut` in `stage_d.mjs`) proves the
  trace classifies a controlled cut; it does not establish that the original
  S131 F1.8 miss was a cut. In S159 the 48.1 ms gap was in the wrapper after
  the fake wrote; the fake took 40.5 ms against its 40 ms target. The Stage
  D instrumented load was not run in S152 because the pinned preview
  binaries were missing. The click-to-Stop measurement starts at the
  earliest click among concurrent sessions, leaving a few milliseconds
  before later clicks unchecked; it also excludes input
  queueing behind a busy render, so it is not the whole click as felt.
  `npm run test:load:d` ran eight Claude sessions at the Stage B rate and
  eight OpenAI sessions at one four-tool step per second for a common
  7.06 s. The scripted server alternated owners on a 125 ms grid. Four
  sessions of each backend were attached in separate Chromium pages.
  Item delay from source write to `watane.on` was **56.9 ms p95** across
  1,697 items (Claude 57.1 ms, OpenAI 54.4 ms). The page's Stop button to
  `idle {interrupted}` took **82.6 ms p95**. Actual host and mod commits,
  including fsync, occupied **43.6%** of the common window. The kernel
  state I/O check measured **647,004 bytes** per four-job step at 10 steps
  and **628,788 bytes** at 1,000 steps, within 10% and below 4 MiB.

- **Stage D on v0.1.1**: the instrumented load held one step per
  second for 8/8 OpenAI sessions. Item delay was 38.3 ms p95, Stop was
  65.0 ms p95, writer busy share was 41.6%, with zero workload faults.

## From TECHNICAL 17: the build plan's opening

Each stage is one or more vertical slices; each works before the next
starts. The backend part of a slice is done first and carries the slice's
weight. The console part shows that backend in the console, so the human can
watch it work. A console part never waits on a backend part of a later
stage: it shows only what is built.

## From TECHNICAL 17: the stage table, stage F's slices, its two milestones and the installed-release journey

| Stage | Backend | Console shows | Repository | Done when |
|---|---|---|---|---|
| A | H1 streams, H5 durable requests, H7 timers; the V8 three-layer prototype (16, "Probes named here") | the page skeleton (18.4 layout, theme) attached to a kernel stream, numbered items arriving: a probe session (9.9) in the transcript, live and after a reload | watane: host, pkg (H1, H5, H7); this repository: the kernel stream and the probe (9.9), the WASM wrapper and `wit/world.wit` (1), the console on the real kernel in `watane-dev serve` (18.2) | cases 20, 21 pass (case 7's kernel part needs a provider stream: stage B, and `cargo test` until then); cases 36 and 51 for the host part (3); case 58 (host part); the budgets of stage A; V8 measured and recorded in 16, "V8 record" |
| B | H2 with the unchecked provider and a kernel that runs Claude sessions (9.3, 9.4, 9.8, the queue and session allows); dev's fake `claude` | a session on the fake: transcript, status line, asks, queue, Stop, reload and reattach | watane: host H2 and `host-info.generation` (2.1, G1), dev's fake `claude`, pkg; this repository (one boundary list, its `factory/config.toml` `boundaries` pointing at 14, which names `provider/`): the unchecked provider in `provider/` (R-B1), kernel, console | J11 on the fake without its consent steps (a stage B launch uses a scratch workspace of 4.6, which asks none; the plan line, the folder consent and its withdrawal are stage C) and AGT-J6 (Claude part); cases 5, 6, 7, 8–18, 27–30, and 31 for the turn states stage B has (not `checking`, not `consent`); new cases 34, 35, 36 (kernel part), 41, 45, 49, 51 (kernel part), 52, 53, 55, 56, 57 (idle and ask parts), 58 (the kernel's reattach part), 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 71, 72, 73, 74; the budgets of stage B |
| C | H6 consents and the app's words; the `claude` binary setting; the plan line | the same on the real `claude`; the `consent` activity; new session with reach | watane: host H6, app; this repository: the console's consent activity and plan line | J11 on the real `claude`, with the consent, plan line and withdrawal; AGT-J4; case 31 for `consent`; the budgets of stage C |
| D | H3 and accounts; the OpenAI loop (9.5); dev's scripted Responses server | backend choice with refusals; paused until a time; the context meter | watane: host H3, app accounts, dev's Responses server; this repository: the OpenAI loop, the console | AGT-J2, AGT-J6; cases 1–4, 19 (`openai`), 22; new cases 39, 40, 48, 54, 57 (retry and usage-limit parts), 70; the budgets of stage D |
| E | The checked provider (needs a judge account, V7: 16, "Probes named here") | checking, verdicts, the breaker | watane: the host's account kind `judge`, the app's judge page, dev's judge fake (16); this repository (one boundary list, 14): the checked provider in `provider-checked/` (R-B1), the `checking` activity | AGT-J3; cases 19 (`judge`), 25, 32, 33; case 31 for `checking`; new cases 36 (provider), 51 (provider part), 37, 38, 42–44, 46, 47, 50; the budgets of stage E |
| F | OpenAI delegation and `skill` (9.7, 11); turn limits and Claude usage (9.7); factory profiles (9.10) | children in the transcript; stopped at a limit; the profile manager (18.1) | this repository: kernel, console, manager; watane: `agent-access` and `caller.connection` (15; built in watane S172); N5 decided (a), the human, 2026-11-27: the factory's implementer uses the Claude grant with shell and web, which needs the prerequisites below for its real start | AGT-J5, AGT-J7 (on the fakes); cases 23, 24, 52 (`task` part), 78–86; the budgets of stage F |

**Stage F's factory profiles, in slices** (S151; each one slice; the
consent boundary of 14, so each gets the adversary):

| Slice | Builds | Where | Waits on | Done when |
|---|---|---|---|---|
| F-P1 | 9.10 in the kernel: `manage`, its owner and lease checks, `clients`, the pinned `access/` format (every test that seeds `access/` moves to it) and `access-fields/`, `profile-digest` and "Revoking" by digest, the questions (`manage`, `allow`, `store`, `remove`) and their answers on a fake `agent-access`, their restart cleanup, `withdraw` and its timer, the profile index, offers collect, `adopt` and stale, the reach text | this repository: `kernel/` | none (the host request and `caller.connection` faked in the kernel crate) | cases 78–84 |
| F-P2 | `agent-access`, `caller.connection` and the three kinds of `Confirm::consent`, the app's words and the lease's "End", dev's fake answers | watane: host, app, dev, pkg (15) | the accepted S151-H contract of 15; watane implementation | case 85 |
| F-P3 | the profile manager view (18.1), the wrapper's `manage` export and the access stream's routing, AGT-J7 on `watane-dev serve` with the fake `claude` | this repository: `kernel/wasm/`, `manager/`, `ui/`, `console/` (the link) | F-P1, F-P2 | case 86; AGT-J7 on the fakes |

Two milestones, kept apart:
- **AGT-J7 on the fakes** is F-P3's: a stand-in client and the fake
  `claude` show the profiles, questions, staleness and withdrawal on
  `watane-dev serve`. It proves the consent path, not the factory's start
  (`npm run test:host:f`; its offered profiles use file tools only, since the
  preview's provider holds `claude-code` alone). On the host a mod that
  answers the kernel's `offers` collect cannot also call the kernel (watane
  W34: a collect link is a cycle edge; `call cycle: agent -> factory ->
  agent`), so the stand-in's offers come from a second mod it calls.
- **The real start of watane's JF1-2** (its factory TECHNICAL 6) needs, on
  top of F-P1 to F-P3 merged and the participant's answers: the factory as
  the one client identity holding two entries (its implementer and reviewer
  roles, chosen by profile name; watane factory TECHNICAL 2, 5); for the
  implementer as N5 (a) chose it, a shell-capable provider path to
  `claude-code-shell.start` and the `claude-code-shell` grant on that
  provider mod (4.2, watane factory TECHNICAL 5 row "N5, implementer
  shell"): built by S221 on watane S220's shell start (the unchecked
  provider routes a launch with a shell tool there, 10; the kernel refuses
  what the host would, 11; `npm run test:host:shell` runs it on a preview),
  live once watane releases S220; the human decided V27 on 2026-11-30 (the
  allowlist is the participant's: its names may reach loopback, LAN and
  link-local addresses, 14 "Not protected", 16); for the reviewer, the
  tool-free OpenAI profile and the participant's ChatGPT plan (stage D).
  None of these is a stage F slice; each is a wait of JF1-2 (watane
  factory TECHNICAL 6, row JF1-2).

S39 exercises stage C's scratch path with the installed releases (section 1).
In a fresh app home, one install consent covers the agent and its provider.
The installed console starts a scratch conversation, shows streamed replies
and tool asks, stops a running turn, and restores the transcript after the app
restarts. Automated checks use dev's fake Claude Code. The real login check
uses the participant's own Claude Code binary and account.

## From TECHNICAL 17: P07 and P08

The should-dos P07 and P08 (`research_notes/performance-review-2026-11-20.md`)
are now rules: the active history (9.5) and the 64 KiB chunk (9.1). The bytes
budgets of stages D and B measure them (cases 54 and 55).
