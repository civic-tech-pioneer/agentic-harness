# Plan

Kept by the product owner (`/po`). The factory's process: `.claude/factory/README.md`.

## Order of work

The vision (`design/VISION.md`) has no numbered steps; the order is `design/TECHNICAL.md`
section 17. Since S2 the three design files are the contract; N5 stays open until stage F.

| Stage | Builds | Where | State |
|---|---|---|---|
| 0 | Design slice: drafts become the contract (S2); open probes of proposal section 18 (S1) | this repo | done (see factory/DONE.md) |
| A | H1 streams, H5 durable requests, H7 timers; V8 prototype | watane host | done (see factory/DONE.md) |
| B | H2 + unchecked provider + kernel Claude sessions; dev's fake `claude` | watane host, dev; kernel; provider | done (see factory/DONE.md) |
| C | H6 consents, app words, `claude` binary setting, plan line | watane app, pkg | done (see factory/DONE.md) |
| D | H3 accounts, OpenAI loop (kernel 9.5), scripted Responses server | watane host, dev; kernel | done (see factory/DONE.md) |
| E | Checked provider (needs a judge account, V7) | `provider-checked/` (R-B1); watane half done (S122) | done (see factory/DONE.md) |
| F | Delegation and counters (kernel 9.7), factory profiles | kernel | done (see factory/DONE.md) |
| shell | the `claude-code-shell` grant and shell profiles (4.2) | watane host (S220), provider, kernel | done (see factory/DONE.md) |

**Cross-project dependency.** Stages A to D put code in watane (`../../watane`: host, dev, pkg,
app), which runs its own older factory and is not on this generic one. Each such stage becomes
one watane slice (provider, first) plus one slice here or in a provider repo (consumer). The
interface between them is `design/TECHNICAL.md` section 2.1 (`watane:host@0.1.0` additions) and
the watane contract rows of section 15. None of them is this product owner's to hand out until
watane is on the generic factory, or the human hands stage A to watane's own product owner. Stage
A's backend is pure watane; its console part (TECHNICAL 17) is this repository's.

## In flight

### S638: the agent mock keeps both of two role turns that end together (#228)
Upkeep, outside the cap: ranking's `main` is red on it (civic-tech-pioneer/ranking#176, four of ten runs) and every slice there meets it. Sketched 2026-12-27 by Deputy Scissors. Builder Codex, reviewer Claude. The adversary does not run: a test fixture, no boundary.
Outcomes:
1. Two held role turns released at the same moment both answer their caller, on the served mock; the same for a turn that ends while a script is installed, held or released. A turn is recorded once, and a replay with its key gives the same answer. Today the second save of the one state key `mock` conflicts and the host refuses the whole call with 409.
2. No answer, refusal or limit of the mock changes otherwise. The other places in the mock that save after a wait or without a commit are read and named in the PR; those with the same gap are fixed the same way, with one helper.
3. The PR says what the real kernel does when two role turns of one owner end together, shown by a test that exists or a new one on the scripted backend. If it loses one too, say so with the proof and change nothing there: that is its own slice.
- Touches: `mock/logic/src/`, `tests/role_mock.py` or a file beside it. Not the kernel, the providers or `wit/`.
- Constraints: a bounded retry that reads the state again and applies the change again, never a blind write; no retry in a test. A test that fails on main at least twice in ten runs and passes twenty in a row after the fix, in the gate if it takes under 30 seconds. ranking, attitudes, triage and rating pin this mock by commit: say in the PR body which commit they can take.
- PR body: `Fixes #228`.


### S598: the kernel hands the mod that started a session the identity the host shows that session's tools (Initiative part: context-editor / A3)
Main line. Sketched 2026-12-19 by Deputy Scissors; W2 (watane S596) merged at 8a8a4c58 the same hour. Builder Codex, reviewer Claude. The adversary runs: it carries a session's identity across the session-privacy fence (V5 "A session is private to the client that started it"; design/TECHNICAL 14). No spec-check of its own: the decompose rounds (agentic-harness r1, watane r2) read the owning sections, and outcome 4 is the spec edit.
Ledger: https://github.com/civic-tech-pioneer/watane-mods/blob/main/initiatives/context-editor.md. Part A3, verbatim:
"A3: the kernel returns to the mod that called `sessions.start` the session identity of D-CE3 that the host gives it, and mints none (on the OpenAI path, where the kernel calls `toolset.call` itself, it opens one toolset per session or passes the host-issued per-session handle, as W2's design chooses): an additive owner-checked `sessions.tool-identity(session) -> result<string, error>` in a minor version of C5 (from `mods:agent@0.2.0`), `start` still returning `s<n>`; tests: the value at start equals what the host shows the tool's mod, a second owner gets `not-owner`, stable across `drive` restarts"
Demand D-CE4 (verbatim): "context-editor starts its session through the kernel (C5 `sessions.start`), so the kernel must return to its caller the D-CE3 identity of the session it started. Settled round 1: A3 (carry, never mint)". Contracts: C-agent (minor version; agentic-harness provides, context-editor consumes), C-session (watane provides: its four contract tests run on the real host).
W2 as built (watane 8a8a4c58, host/agent TECHNICAL 19.5 "Session tools", host/claude TECHNICAL "The run, MCP"): on the Claude path the host gives the identity in the `session` answer of `claude-code.start` / `claude-code-shell.start`; on the OpenAI path `toolset.open-session()` returns a `session-tools` resource whose `identity()` is what the tool's mod sees.

Outcomes:
1. A mod starts a session through `sessions.start` and calls `sessions.tool-identity(session)`: on the Claude path and on the OpenAI path, the value equals what the host shows the tool's mod when that session calls it (C-session, D-CE4).
2. Another mod (a second owner) asking for that session's identity gets `not-owner`; two sessions of one mod and profile give different values (V5).
3. The value is the same before and after a `drive` restart of the session; the kernel stores the host's value and mints none; `start` still returns `s<n>`.
4. C5 moves to a minor version from `mods:agent@0.2.0` (additive; mods built on 0.2.0 keep working), and design/TECHNICAL names the new function, where the identity comes from on each path, and why it grants nothing.

- Touches: `kernel/` (sessions, the OpenAI loop's toolset use, the Claude start path), the C5 WIT, provider glue if the Claude start answer passes through it, tests (dev's fake `claude` and scripted Responses server), `design/TECHNICAL.md`. Interfaces: C5 minor version (`mods:agent@0.2.x`); watane pin moves to a host carrying 8a8a4c58.
- Constraints: fakes only (no real Claude or OpenAI in any cloud test). The identity is never an authority in the kernel: it decides no grant, consent or call. Leaves out context-editor's record-and-compare (E7, context-editor#49).

### Stage B carry list (folded into stage B's end-to-end slices, never a slice of its own)

- S34 RISK 1: write keys for build and config files beyond the list (`Cargo.toml`, `conftest.py`,
  `pyproject.toml`, `justfile`, `Dockerfile`, ...): decide with the first slice that sets a
  `workspace` (rec: no write key outside a named source tree; else a longer list).
- S34 RISK 3: `session_firing` returns before re-arming and charging when a restart step fails, and
  a due firing with no step fails `quota` at the ceiling (`restart_firing` handles both).
- S26 accepted limits and S28's: verify with the real host's rollback (7) once wired.
- V27: decided 2026-11-30 (Human answers): the allowlist is the participant's; named in 14 "Not protected".
- S32 R1 (first, before any provider item reaches the kernel): in WASM a kernel error returns
  normally and the host commits writes made before it, while the crate assumes a failed call
  commits nothing: buffer writes in the crate until success (rec), or trap on error.
- S32 R2: provider item bodies go through the adapters (9.8), not straight into `Out`.
- S32 functional: an early wall-clock firing can stop a probe for good (the probe goes in stage B).
- S32 user-sim "felt wrong": the first tab freezes with no word when a second takes over; the status
  line reads Idle while probe items arrive; `probe.start` with two fields out of range names one.


### Upkeep

Upkeep is GitHub issues labelled `upkeep` (with `guard`, `core` or `polish`, and `spec` for spec-side items), filed from this list on 2026-11-28 as #97 to #121 (deputy skill, section 2).

## Deputy decisions
- 2026-12-18 (Deputy Scissors) S587 sketched without its own spec-check: an upkeep slice of tests, polish and accepted-risk lines already ruled at merge; it changes no requirement. Undo: run spec-check on design/ before S587 round 1.
- 2026-12-18 (Deputy Scissors) S575 merged on r3 approve (r1 5/8, r2 1/7, r3 0/6; adversary HELD). Accepted: R2.1, one offerer's skill answer over 4 MiB makes every skill collect a backend error (only approved bytes run; in 9.10 and 14). Ruled, not accepted: R3.1 (pre-S576 Claude sessions with an inline skill stop after upgrade) goes into S576 as outcome 5; the user-sim's one rejection was this point.
- 2026-12-18 (Deputy Scissors) S575 sketched without its own spec-check: it is the design slice for 9.2/9.10, whose first job is reading those sections against FUNCTIONAL; S576 waits on it. Undo: run spec-check on design/ before S575 round 1.
- 2026-12-16 (Deputy Paper) S560 merged on r1 approve 0/7 with user-sim REJECTED (1): the rejection was the PR body's claim that #280 is done; the deputy corrected the body (behaviour outcome ACCEPTED). Accepted R1.1, R1.2 (#371 records them in TECHNICAL 9.8, 9.7). Undo: #371.
- 2026-12-15 (Deputy Rock) S539 merged on r3 approve (r1 2/6, r2 1/8, r3 0/1; adversary HELD r2, user-sim ACCEPTED r3). r2 F2.1 ruled blocking (outcome 3 literal); accepted R2.1 (pending store base checks digest, not rev) and R2.2 narrowed ("writes nothing" = no profile, offer or access entry change). P2.3 -> #348, P2.7 + r3 P3.1 -> #349.
- 2026-12-15 (Deputy Scissors) S539 handed out ahead of the spec rollout draft #334 (waiting on the human, no meaning change): #334 rebases on it. `offers.profiles` is an `async func` (ledger C-offers-async). Skill offers left out into #343.
- 2026-12-14 (Deputy Paper) S523 merged on r2 approve with the user-sim's r2 REJECTED graded polish (it rested on one AGENTS.md row; both outcomes hold). Undo: #330.
- 2026-12-13 (Deputy Scissors) S503 r1: R1.1 (page_drive_finish read and delete in two host steps; needs a concurrent newer commit and no drop) and R1.2 (one more commit point, same as S424 r1 A1.2) accepted; lines via #324. deputy compares #296: judged from the reviewer's 375/1280 px screenshots and its P1.1/P1.6 list; the page drifts from TECHNICAL 18 in wording and glyphs only, sent to #324, no round. Undo: #324.
- 2026-12-12 (Rock): S425 BLOCKED (owner presence for a direct 0.2.0 attachment): option C. S425 ships fail-closed (`no-owner`), as the S424 ruling decided; the answered-ask journey (AGT-J6, AGT-F-8, F-10, F-14, F-15, F-42, F-47, F-49) waits on watane S460 (watane#626) and a follow-up slice here. Not B (a page heartbeat lease is a new boundary). Ruling: agentic-harness#293. undo: the follow-up slice.
- S424 split (Scissors for Paper, 2026-12-11, ruling 7618656919 on a-h#286): S424 delivers tasks 1 to 16 (kernel, providers, mock, C5-async and its conformance; outcomes 2, 3 and the conformance half of 4); S425 takes tasks 17 to 24 (console, installed demo; outcome 1 and the console half of 4). Clause: deputy skill 1, slices split along what can pass. Undo: fold S425 back into S424.
- S423 r1 (Paper, 2026-12-07): accepted R1.1 (`--repo` is not checked to serve `--site`; clients pin the key from the link, so no authority gain), R1.2 (a resume across a site change reports the new link for a version signed under the old site; predates S423) and R1.3 (the named repository must already serve the site; the script does not enable Pages). Each gets a line in TECHNICAL 17 via #280. Undo: check repo against site for github.io sites.
- S421 r2 (Paper, 2026-12-07): accepted two CI-supply-chain risks: mock-ci downloads the v0.1.5-rc.1 release archive by tag with no checksum (as before with v0.1.4), and clones attitudes and rating from main unpinned (deliberate: it tracks the consumers' current copy; read-only token). Neither reaches a session (TECHNICAL 14). r1's tag pin for the Watane source was not accepted: pinned by sha c480f11. Undo: pin the archive by checksum.
- 2026-12-01 (Deputy Rock, S228): accepted: an Enter deferred while the profiles load can reach `sessions.start` before an asynchronous profile check updates the page. The kernel still refuses; no authority boundary is crossed. To record in design/TECHNICAL.md 18's new-session paragraph.
- 2026-12-01 (Deputy Rock, S227): accepted as stage C test limits, which weaken no product boundary: the 500 ms no-question wait, the loose cause regex, `sessions.list max: 256`, and that sessions are counted only when the refusal shows.

- 2026-11-29 (Deputy Scissors, S199 merge, rung 1): accepted R1 and R2. R1: bidirectional controls in the folder subject can change how the console's status line looks; display only, since the consent is answered in watane's own window, and the limit predates S199. R2: Esc on an out-of-date folder-consent view sends `sessions.cancel`; this is the same kind as the S145 A1.1 stale-Esc limit. Each gets a line in TECHNICAL 14 via #193. Undo: strip the controls in 18.5; for R2 an interface change in 2.3 (`sessions.cancel` carries no turn or consent id, so the page cannot re-check the grant; S203 r1).

- 2026-11-28 (Deputy Scissors, S169 r1): S169's outcome narrows to the issues its PR closes; #112 and #102 go to the next upkeep slice (P1.4). Clause: deputy skill 2, upkeep outcomes are each issue's check. Undo: reopen them in S169.
- 2026-11-28 (Deputy Scissors, S169 r2): R1.1 withdrawn (its bound was false: deny rules reach the root up to 64 KiB/1 MiB, unseen in the store question); the refusal output is cut at 64 KiB like `ok_out`. Clause: deputy skill 4, a boundary risk is accepted only when cheap to undo and outside what the vision promises; the fix is one line. Undo: drop the cut.

- 2026-11-28 (Deputy Paper, S168 merge): two risks accepted, both outside what the vision promises and cheap to undo: integers above 2^53 in field digests compare as RFC 8785 doubles (the grant binds the exact bytes; at that size `max-tokens` and `ask-expiry` mean no limit); the FIFO jobs of a pre-stage-F loop on an edited profile run on (of a kind with TECHNICAL 14:3041). Lines in 14 via #147. Undo: a digest over exact integers; draining the FIFO on edit.

- 2026-11-28 (Deputy Rock, S168 BLOCKED): `manage.open` reads `manage-ask` and `manage-lease`; "reads nothing else" in 9.10 item 2 means no profile, client, access or access-fields state. Clause: 9.10 item 2 itself (its same-connection, other-connection and lease rules) and the Bounds row. The build team rewords the sentence. Undo: reword back.

- 2026-11-28 (Deputy Scissors, S165 r3 P3.4): the `factory/decisions/LOG.md` reconciliation index stays as coarse as it is; the entries it indexes are already in the specs. Undo: a finer index in any later design-lane slice.

(none in the veto window; the earlier ones wait in `factory/decisions/LOG.md` to be written into the specs that own them, #122)

## Human answers (2026-11-20, through the PO)

- 2026-12-08 (the human, relayed by the sync session): **hold: watane async redesign** (lifted for M2 on 2026-12-11: watane A4 and A5 done, v0.1.5-rc.5) ("It's async design first, then safety can come after."). Until watane's design document lands, sketch no slice that adds to or depends on watane host streams (host TECHNICAL 19.2), the call limits (6.2, 6.3), host durable requests (19.6) or system-one's start/poll/expiry. No sketched slice here depends on them today; S32 R1/R2 and stage B items that reach host streams or the call limits wait for the design.
- **2026-11-30, V27 decided (the human, to Deputy Scissors): the participant's allowlist is hers to get right.** "I would leave it just in the control of the user who configures things. If they somehow set up multiple aliases for localhost loopback interfaces, it is their responsibility to make sure that all of them are blocked. ... I would prefer to not introduce host components for this use case." So: no host egress broker and no resolved-address check; a name in the shell grant's allowlist that names or resolves to loopback, LAN or link-local is reachable, and TECHNICAL 4.2 and 14 ("Not protected") say so, the participant having chosen the allowlist. The shell path (stage F's implementer grant, TECHNICAL 17) no longer waits on V27. Undo: a refuse table or a dial-time check in a later slice.

- 2026-11-28 (to Deputy Paper) **S151-H: accept H1 to H5 as written; on H2, pkg limits the import to `mods:agent`.** PR #69 merged at 40fa22fa. The H2 limit goes into the design with the next design-lane slice (Upkeep).

- **2026-11-27, N5: (a), decided and closed** (the human, to Deputy Paper: "It is still a. Please record it as decided and not requiring any more of my time. If my mind changes on it, I'll get back on it"). The factory's implementer uses the Claude grant with shell and web; no `codex app-server` backend. Do not ask again; the human reopens it if they change their mind. Stage F's factory profiles build on (a).

- **2026-11-25, the human (to deputy-5): no test run in a cloud (CI or a cloud team) calls an external provider** (OpenAI, Jev or another judge, GitHub's API, any real service). Unit and integration tests use fakes: dev's scripted Responses server and scripted judge, fake `claude`, fake-watane. A check against a real provider is a deputy probe on the Mac (V7 on Jev). Checked 2026-11-25: no workflow in watane or agentic-harness passes a provider secret to a test.

- **2026-11-25, the human (to deputy-5):** (1) **S40-F6.1: (a)**, one more answer round with the narrow rule; if it does not succeed, (b): accept it as a known limit and fix it in Upkeep. (2) **V7: the judge is Jev.** Its API key is in the environment variable `TYPESAFE_API_KEY` on the Mac (never read it into a context or a log); spending limits are set at Jev, so the factory adds none. (3) **N5: (a) for now**, the Claude grant with shell and web; (b) may follow later. (4) **The Jev key stays on the Mac only**: no GitHub or cloud secret. V7 and every check against the real judge run on the Mac, by the deputy, as a read-only probe with the key taken from the environment (never printed); cloud teams build and test against dev's scripted judge.

- 2026-11-24 watane host 18 **Q38: (b)**, the human: a consent is kept per (origin client, provider, folder or account). TECHNICAL 8 cites watane host 19.7, which S103 writes to match; no change here.

S2 writes each into the document that owns it.
- **N1** Two Claude Code grants: file tools in confined folders, and shell-and-web inside Claude's sandbox.
- **N2** `auto` permission mode stays out.
- **N3** All listed changes to watane's contracts are accepted, F-AGENT-2/W6 included.
- **N4** Keep full fsync per write; decide after V8 (stage A) measures it.
- **N6** Stay on ACP v1, with the kernel's own entry ids, turn state and replay end.
- **N7** Workspace instructions off; a later opt-in profile field.
- **N8** watane gets MIT OR Apache-2.0 for all of it. A watane change: cross-project, not ours.
- **N9** Subagents stay `--agents=` flags, capped at 64 KiB.
- **N10** The host keeps the judge's key as an account bound to the judge's origin.
- **N11** The console shows only its own sessions; F-AGENT-6 stays as it is (asked after commit 3926a0d raised it).
- **R1** This repository is the kernel `mods:agent`; each provider has its own repository.

- **2026-11-21, the human:** (1) the three host-wire additions are accepted, with restart detection
  as a new interface `host-info` with `generation()` (in place of `caller.boot()`); `outcome` on
  `answered` and checks closed by the host with `expired` as written. (2) Session allows use a scope
  key per tool: a pure scope function turns a call's input into the smallest part that decides
  what it can reach and that a person can judge at a glance (Bash: the exact command; file edits:
  the workspace; a web fetch: the host; a skill: its name). A tool without one, or an input that
  cannot be scoped safely, gets no key and always asks. The kernel computes the key from the input
  that will run and shows it on the ask; "allow for this session" stores (tool, key); a later call
  is allowed only when its fresh key equals a stored pair exactly; take-back and session end remove
  it. (3) Bash: the exact command. (4) The sandbox is the boundary for Bash allow rules.

- **2026-11-23, the human, on S35-CAP** (PR #43 at the round cap): "Yes, one more round". Option (a): one more
  answer round for F5.1 by the builder (Claude), then a sixth review by Codex. The merge needed R-B1 too (answered below).

- **2026-11-23, the human, on R-B1:** (b). "b is fine with me ... I favor the pragmatic approach here and keep it
  together until there's real evidence that they ought to be apart." The provider stays as `provider/` in this
  repository; TECHNICAL 17 (stage B) gets one boundary list and drops "its own repository". S35's r5 answer
  round makes that change, so review r6 covers it. S35 merges on an approving r6 and green CI.

- **2026-11-23, the human, on the S35 composer ruling:** "I agree with the reviewers that it ought to work that
  way. But at the same time, if it is a lot of hassle to get it to work, it's not the kind of feature that needs
  much of our attention, especially because it's fairly rare." The ruling stands for S35; an Upkeep line (polish,
  low priority) keeps the recoverable sent text.
- **2026-11-23, the human, on watane S100's top-level resolved `path`** (Deputy decisions, for S36): "Sounds good.
  Approved." No longer a pending veto.

- **2026-11-23, the human, on the R-B1 vision edit:** "That should not have lived in vision, because it's way too
  specific, And only belongs to the technical documentation, as an option. So good to remove it there." VISION drops
  the repository rule entirely; TECHNICAL keeps a provider's own repository as an option for later.
- **2026-11-23, the human, on R-B4** (the built-in `scratch` profile): "Sounds good to me." Option (a), as S35 built it.
- **2026-11-23, the human, on V27:** "In principle, what I would like is that the profile at least has the option to
  block or allow access to localhost via whatever mechanism that may be. I could imagine that it's complex though, so
  I'm willing to take a best effort and a report on exactly what can be done and what are the limitations. I'll take
  the decision from there." Read as: a profile setting for local network access (loopback, private and link-local
  ranges), denied by default. Spike S37 reports the mechanisms; V27 is decided after it.

- **2026-11-23, the human, on N5:** "I'm leaning towards B as Well. But let's revisit this only once we have actually
  started at E stage E, that is." A leaning, not a decision: (b), a `codex app-server` backend in the host, keeps a
  second vendor for cross-checking. Revisit when stage E starts.

- **2026-11-23, the human, on S35-MERGE:** "Merge": merge PR #43 once CI on 8a9e512 is green, with no seventh review;
  then hand out S36. The user confirmed it in the deputy's session ("Yes, merge S35"); merged at 042b0dd.

- **2026-11-23, the human, with the monitor, on reviews** (watane-mods PR #5): the review lead triages blocking versus
  polish (polish never holds a merge; it goes under Upkeep); the lead may propose to accept a blocking finding (security
  only if cheap to undo and outside the vision's promises, else the human); no fixed round cap, each review ends with the
  trend and the lead's call, and from round 4 the deputy writes why one more round is worth it; the deputy rules when a
  finding comes back twice. "find a balanced perspective on building out many features of the product versus building
  few features perfect".

## Waiting on the human




- **S40-CUT (2026-11-24): restart recovery of OpenAI sessions has stalled three rounds** (each fix opened a new path where the global restart pass acts under the wrong origin). Proposed cut, by J11's own words for Claude ("Notes shows the session as not running, with everything up to the last finished message; she sends 'continue'"): after a host restart, an OpenAI session that was mid-turn shows not running with its transcript up to the last finished message; its open and pending calls are aborted; the restart pass sends nothing, opens nothing and asks nothing for it; the owner's next message continues it under her own origin. Keeps: everything else in S40 (profiles, refusals, streaming, tools, pause until reset, the meter). Becomes a known limit: an OpenAI turn does not continue by itself after a restart (TECHNICAL 9.5's restart row and case 22's reissue, Upkeep). Undo: an owner-scoped recovery in a later slice. Recommended: take the cut. DECIDED 2026-11-25 by the deputy under the new cut-early rule (mboogerd/claude-plugin#3, asked by the human): cut taken; answer r3 with the cut to Claude, routine `trig_014rQUrVhYxDfSZTELMCedUR`, fires 06:37 UTC. The human may veto; the undo is an owner-scoped recovery slice.

- **S35-MERGE: PR #43 after the extra round (r6: `changes (2)`, adversary HELD, user-sim ACCEPTED, F5.1 closed, CI gate
  green).** F6.1 (PLAN.md on the branch still shows R-B1 open) is done on main; the slice does not touch PLAN.md. F6.2 is
  a one-line citation in `provider/BOUNDARIES.md` (cite 3629c5c, not 866d325); the builder fixes it now (routine, 08:45
  UTC). Options: (a) the deputy checks F6.2 with Codex's own command (`git show <sha>:design/TECHNICAL.md | grep -Fx` each
  copied row, exit 0) and green CI, then merges with no seventh review (rec: a citation, checked mechanically); (b) one
  more Codex review round first. Undo: (a) a revert of the merge.

## Friction

- (2026-11-26, Deputy Scissors, S134) CI `gate` was cancelled at its 15-min limit on 5535d7f (runs before took ~7 min); green on rerun. Watch for a second sighting.
- (2026-11-26, Deputy Paper, S144) third sighting: CI `gate` cancelled at its 15-min limit on 30df2491 (S134, S140 r1, S144 r1); rerun once. A factory proposal to the human (README "Keep it lean"): raise the gate job's `timeout-minutes` to 25 or split the slow browser suite into its own job, after measuring where the 15 min go.
- (2026-11-26, Deputy Paper, S138 r4) a Claude review routine that waits for CI with ScheduleWakeup never wakes (the run ends idle): review briefs must say "do not wait or schedule; if CI is running, post with CI pending and the deputy weighs CI".

(older lines archived in `factory/DONE.md`, "Friction archive")

## Suite time

- S131 (2026-11-26, `Linux 6.18.44-fc-v880 x86_64`, 4 cpus, a cloud VM; load average 2.6 to 4.3 from the runs themselves): console
  `npm test` 635 tests 38 s, `test:slow` 21 s; kernel `cargo test` 621 + 6 + 1 in 5 s (warm); gate 79 s. By hand: `test:host`
  25 pass, 7 skip, 212 s; `test:host:c` 6 pass, 36 s (warm); `test:host:d` 9 pass.
  - **Stage C budgets** (TECHNICAL 17 row C, the kernel and host part, on dev's fake `claude`; the real `claude` run is the
    human's): `npm run test:load:c`, the stage B load (8 sessions, 4 `page` in Chromium and 4 `local/loadclient`, each 50 deltas
    and 5 entries of 4 KiB a second) on a participant home of watane c52d2aa (S129) whose app is the fake `Confirm` of
    `console/test/host/home`, each session started with `start-in-folder` in a folder new to it (8 consents asked and granted per
    run). r1 (F1.7), the home built with `console/test/host/home/commit-clock.patch`, load average 1.4 to 2.7: item delay p95
    5.0, 4.9, 6.0 ms (budget 100; max 122, 114, 149 ms); Stop to `idle {interrupted}` at the page p95 16.8, 12.0, 11.0 ms (budget
    2 000); writer busy share over the common window 19.9, 20.8, 21.4% (about 3 130 commits; budget 50). State bytes per entry:
    as B (the crate's `s36_load`). The first three passes (before r1, stock home: writer not measured): item p95 6.8, 4.5, 5.0 ms,
    Stop p95 11.9, 13.9, 13.8 ms. Stage B on the same machine and host, same day: item p95 12.0 ms, Stop 19.5 ms.
  - **Stage D budgets, remeasured** (S128 P2.5): `npm run test:load:d` on watane 548b4e1 with `stage-d-tools/watane.patch` (which
    builds `watane-host` and `watane-dev` at opt-level 2 in the dev profile; each Claude delta carries a marker ~37 bytes longer
    than the stage B load's). Five runs: item p95 17.5, 17.2, 18.3, 23.2, 24.1 ms (budget 100); Stop p95 44.9, 44.0, 38.4, 36.3,
    46.8 ms (budget 1 000); writer busy 28.9, 27.7, 29.0, 30.5, 30.8% (budget 60); cadence 8/8 OpenAI sessions at one step a second
    (runs 4 and 5 print it; 1 to 3 had no cadence fault). Runs 1 and 3 pass; runs 2, 4 and 5 fail only the source check: one fake
    `claude` wrote no delta for 40.9 to 46.4 ms, over the 2x spacing of 40 ms (S36 F7.3, the second sighting: the deputy's
    "widen to 3x if it fails again"; the rule is also TECHNICAL 16's, which this slice may not touch).
    r1 (F1.8, the deputy's ruling: the rule kept at 2x, P2.1's second-step cadence window in force for all eight runs), three
    more runs on a quieter start (load 1.6 to 2.1): item p95 19.6, 18.9, 20.0 ms; Stop p95 58.9, 34.6, 40.0 ms; writer busy 29.0,
    28.7, 29.3%; cadence 8/8 each. Runs 2 and 3 pass; run 1 fails on completeness, not spacing: one OpenAI session (`s9`) had one
    source item and 4 of its 32 tool calls missing at the page within the window (undiagnosed: possibly its last step cut by the
    Stop at the window's end; reported in PR #58). **The stage D Budget row stays open**: 4 of 8 runs pass, every budget held in
    all 8.

- S4: console `npm test` 167 tests 6.2 s; `test:slow` 7.5 s; gate with kernel 24 s (2026-11-20).

- S3: kernel `cargo test` 57 tests in 0.05 s; CI gate job 17 s (2026-11-20, macos-15).

## Human answers
- **2026-12-07, the human (to Deputy Paper): A2 outcome 3 runs nightly on the human's Mac, best effort.** "I believe I already mentioned that this can run on my mac nightly. But no big deal if it fails, best effort is acceptable here." C5 against the installed release leaves required CI; a Mac script runs it nightly; a failure becomes an issue, not a block. On publishing: "You have my approval to publish", on the civic-tech-pioneer account; order: "Just follow the topological order of dependencies."
