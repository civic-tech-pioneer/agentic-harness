# Spec log

A record (`AGENTS.md`, "Contracts and records"): why the contracts changed, newest first.

## 2026-12-14: spec-adopt; history out; split check; console split off

- Adopted the spec skills: `[spec]` in `factory/config.toml`; FUNCTIONAL in the rule vocabulary;
  watane ids cited as watane `F-..`; the probe ids of TECHNICAL 16 written as code so that they are
  not read as goals.
- History out of TECHNICAL: slice ids, review rounds, dates and "as built" labels removed; the
  stage A probe (9.9), the build plan's stage table, stage F's slices, the V8 and budget records
  and the 0.1 migration note moved whole to `NOTES.md`. Section 17 keeps the stages, the budgets
  and the release rules.
- split: agentic-harness into console (FUNCTIONAL 3.11, TECHNICAL 18, `design/console/`).
  - cohesion: one line covers it: the console shows the participant the sessions the kernel's
    page owns and lets them start, watch and steer them.
  - coupling: it reaches the rest only through the kernel interface (2.3) and the state rules that
    interface names (9.x); section 18 cites about 15 numbers outside itself, all of them 2.3, 9.x,
    14 or 16, and the rest cites 18 nine times (layout and test lines). Nothing depends on it.
  - code: `console/` and `manager/`, built into `ui/`.
  - complexity: a console slice is built from section 18, 3.11 and the kernel interface; console
    slices already were (S139 and S156 touched `console/` only, `factory/DONE.md`).
- split check on the rest: none (coupling: the kernel (9, 11 to 13), the providers (2.2, 10) and
  the host parts (3 to 8) cite each other more than they cite inside any one of them; the
  providers' section 10 is cited 40 times from 4 and 14). The rest stays in the index.

## 2026-12-14: S512-8, host liveness and provider outcomes

TECHNICAL 9.4 now distinguishes a dropped drive future, cleaned up by
`DriveDrop`, from a future the host neither polls nor drops, covered by the
claim timer. Polling a live future can still write a heartbeat every 500 ms.
Sections 2.2, 9.3 and 12 distinguish a received provider terminal item from
kernel-side `unreadable` on a pipe with no final item, and record the checked
provider's `say` error as terminal `failed` with detail while consent refusal
keeps its own cause. Sections 2.3, 7 and 9.5 name the existing 50 ms awaited
ask and job-slot checks. No wire code or host behavior changed (#320 P2.3,
#291 P2.4).

## 2026-12-11: S424-1, Watane 0.2.0 async-first contract

The human's decision on [#282](https://github.com/civic-tech-pioneer/agentic-harness/issues/282)
removed two promises: AGT-F-24's "never inside a call" and AGT-F-39's
"Long work shall be a stream, a job or a timer." The earlier VISION deletion
was also the human's decision, as recorded below. FUNCTIONAL now requires a
visible, bounded and cancellable retry, a cancellable C5-async role turn
(AGT-F-58) and replay/live ordering during an awaited turn (AGT-F-59).
AGT-F-60 gives the kernel its own deadline, step cap and Stop on both backends.

TECHNICAL 2–18 follows Watane's released `host/wit/v0.2.0` contracts. The
public `mods:agent@0.2.0` ABI allocates a session with `start`, runs one
pending turn with `drive`, and exposes a direct attachment byte stream.
`role-turn` awaits one tool-less turn. Native allocation commits before an
outside effect; the long-lived instance owns host resources, and committed
entries reach live readers in order. The 0.1 stream callbacks, HTTPS stream
and deferred host request rules are retired from the implementation contract.

## 2026-12-08: "Never waiting inside a call" removed (the human)

The human, in watane's sync session, on [agentic-harness#282](https://github.com/civic-tech-pioneer/agentic-harness/issues/282)
(watane's async redesign, S434, lets a call await another mod's answer; this line forbade it):

> Let's just remove the lines altogether. It's not that big of a deal. Or maybe substitute it for the positive version: We rely on well-established Rust concurrency primitives, or something along those lines

- VISION, Boundaries: the line "Never waiting inside a call. Every call returns within its budget.
  Long work is a stream, a job or a timer." is removed, not replaced. The positive form, idiomatic
  component-model and Rust async forms first, is watane's TC-8, which this project already follows;
  a copy here would drift from it.
- Not changed now: the TECHNICAL and FUNCTIONAL text that describes calls that return at once
  (requests, `start`, `allow`); it changes with this project's migration part of the async-first
  initiative (M2).

## 2026-12-01: the look is Drift, the house style (the human)

The human chose Drift for watane and every mod on 2026-12-01 and asked for it across the whole
app and its mods. Recorded as the human's decision; the build is slice S261.

- TECHNICAL 18.4: the manager's own palette (Inter, JetBrains Mono, the frames' tokens) and the
  9/12-14/18 px radii give way to Drift: one copy of watane's `drift.css` and its fonts per page
  (console, manager, the checked provider's page), same-origin only; the pages' token names alias
  Drift's, one palette; Drift's rules (WCAG 2.2 AA both themes, never colour alone, 32 px
  targets, visible focus, reduced motion and transparency, one primary action, Undo over
  confirm) with a contrast test; never the app's consent treatment (watane F-LOOK-4).
- The frames ("Revision 2") still give layout, spacing and words; their colours and fonts no
  longer hold.

## 2026-11-29: S180, case 22's idempotent half (#114)

The sketch (Deputy Paper): undo S40's cut, keeping its promise that the restart pass acts under
no other origin than the owner's. FUNCTIONAL AGT-F-27 already asked for it; TECHNICAL followed.

- TECHNICAL: 9.3 R4 (OpenAI row), 9.5 "After a restart" and AGT-T-138, 14 "Not protected", 16
  cases 22 and 70. The restart step keeps an allowed idempotent call as `reissue`; the owner's
  next message reopens the toolset (a handle of an earlier boot is reopened at the next request)
  and runs it again under its key before the request; her input waits in `loop/<id>.held`.

## 2026-11-27: S151, factory profiles (stage F design)

The sketch (Deputy Paper): settle who writes a client mod's role profiles and its
`access/<identity>`, with whose consent; absent entries stay denied; a requesting mod never
provisions itself. N5 answered (a) by the human (PLAN, Human answers, 2026-11-27).

- FUNCTIONAL: term "profile access"; AGT-F-1 and AGT-F-2 extended; AGT-F-56 (the participant
  allows one version of one profile for one client, confirmed in the app, words named) and
  AGT-F-57 (shown and withdrawn in the kernel's page; withdrawal ends running turns); J11
  names the app's question; new journey AGT-J7 (the factory gets its profiles).
- TECHNICAL: new 9.10 (one writer, `manage`, callable only by `page`; `clients` listed by a
  client's own call; pinned entries `{profile, digest}`; the question through a proposed host
  request `agent-access.ask`; the reach text; withdrawal in batches of 16; profiles and their
  index; offers by collect with no source, adoption and stale). 2.1, 2.3, 8, 9.1, 9.3, 9.7
  "Revoking", 12, 14 (new row, the console row and "Not protected"), 15 (three watane rows,
  proposed, not accepted), 16 cases 78–85, 17 (stage F row, slices F-P1 to F-P3), 18.1.
- The adversary on the design (BREACHED 5, all spec gaps) fixed in the same slice: every read
  of a session's profile compares its digest, so no session runs an unallowed version; the
  reach names who answers asks, the programs' network, the changed fields, shows everything
  or asks nothing (4 KiB), escapes non-ASCII; `withdraw` ends children's owner-given turns;
  the host's page-chain rule tightened; the loopback route and the pkg import named.
- N5 recorded as answered in VISION, FUNCTIONAL, TECHNICAL and AGENTS.md.
- Open for the human: the consent-boundary changes and the proposed watane rows (the PR body
  lists them, with the Door C choices for the deputy).
- Review r1 (Codex, 9 blocking): the page identity holds no power over profiles. `manage`
  works only on a lease the participant opens in the app (`agent-access.ask(manage)`), bound
  to the page connection (`caller.connection()`, proposed), and each create, edit, restore,
  adoption and deletion is a `store` or `remove` question applied on the host's answer; no
  VISION change (the deputy's ruling). Also: the host ends an open `allow` question when the
  client's installation changes, and identity reuse after the answer is a stated limit;
  withdrawal completes on the kernel's own timer; per-version field digests for the changed
  fields; capacity counts open questions and questions end at a restart; three kinds of
  work after a change (new input, launches and reads, compiled work) and byte-identical
  restore revives on purpose; offers: changed, gone, unchanged, and AGT-J7 reordered; manager
  responses metadata only, 256 KiB; 17 separates AGT-J7 on the fakes from JF1-2's real start
  and its waits (shell provider path and grant, V27).
- The adversary on the r1 design (BREACHED 3): a loopback client could hold the one `manage`
  question slot (now the latest caller wins, with a pairing code, and `manage.close`); a reused
  `local/<slug>` identity against AGT-F-56 (AGT-F-56 now says a client is its watane identity,
  the limit in 14); a later `allow` cancelled a withdrawal (now a session-id cutoff). Its risks
  closed in the text: connection ids made and bound by the host, R1 and `ended` deletions
  named in "One writer", delegates and skills, duplicate keys, offer order and crowding, the
  same-origin console in "Not protected".
- Review r2 (Codex, 7 blocking), under the deputy's narrowed rulings: `manage.open()` returns
  the pairing code, which the host derives for the app from the same connection (2.1, 9.10);
  while a `withdrawing` item exists, its pre-cutoff roots and their children take no new
  work, launches and delegation included, and "The batch" states the bound once (16, or 21
  for a first cascade); defaults stand in only for absent top-level fields; a superseding
  `allow` reuses the old question's reservation in the same call; any change needs a new
  allow (AGT-F-56's words): entries pin the index's `rev` beside the digest, and the
  byte-identical restore no longer revives; stale persists through later gone and unchanged
  collects; "Bounds" lists each call's reads, `offers` is paged and offer names are profile
  names; 2.1 says dev's fake answers override the preview refusal.

## 2026-11-26: page timer origin under D001

D001 concluded (human ratification pending): "a page-owned session's timer firing carries its owner's authority when it reads the kernel's own installed identity (its origin client, TECHNICAL 8); every other owner stays strict, and a non-page owner's fallback to the kernel identity is still refused."

- AGT-T-138 and TECHNICAL 2.1 use the page's host-reported origin client (must, said). An authenticated page call obtains that identity through a reserved timer, an implementation detail inferred from the existing host contract.
- AGT-F-24's retry promise applies to the page's existing consent principal.
- Decision record: `factory/decisions/D001-page-timer-authority.md` on main.

## 2026-11-26: enforce session owner authority on timer firings

The human: "the kernel acts on a timer firing only under its session owner's authority (consumer half of watane S133/S136; F6.1)."

- AGT-T-138 added (must, said). TECHNICAL 9.5 compares Watane's resolved firing origin against the session's bound owner and defines local cleanup on mismatch. This closes the F6.1 known limit.
- TECHNICAL 2.1 and 15 copy the Watane S133 consumer contract. 9.3, 14 and case 22 reference that contract or its enforcement.
- The bound identity is the session's immediate caller identity (S133 P1.5). A page's owner identity remains `page`. Watane resolves page-origin firings to the installed mod identity, so the owner check takes the local cleanup path.
- Spec-check compared the owner check with AGT-F-26 and AGT-F-28. AGT-F-24's unconditional retry wording is in tension with the owner check. Its wording needs the product owner's decision about page authority.
- Deferred: install-generation binding (S133 P1.12) and recovery of an idempotent job under its original key (case 22).

## 2026-11-26: S134 r3, answers (build team, Claude)

No contract changed. The deputy's ruling on F3.1 recorded: if round 4 finds the live-update
mechanism of `Work.stopped` again, it becomes a known limit (the stored state is right and a
reattach shows it), not another round.

## 2026-11-26: S134 r2, answers (build team, Claude)

- TECHNICAL 16 "Budget record": the page-level stage F budgets are "not measured (needs
  watane-dev)", a known limit, by the deputy's ruling on r1 F1.9 (was "stage F is not done until
  they are measured"); the 10% history tolerance is also met by the p95 series.
- Deputy's rulings recorded: F1.4 on the build team's reading (toolsets by name), F1.5 OpenAI
  `persist: false` a known limit for root and child alike (11).

## 2026-11-26: S134 r1, answers to the Codex review (build team, Claude)

Who: the S134 build team, answering review r1 (PR #60). No `must`, vision statement or security
check weakened; each change narrows or states a gap.
- TECHNICAL 9.7, the collision rule: only an *active* built-in collides, on every request
  (`task` in a root that names delegates; `skill` once built). Was "`task` or `skill`" (F1.7).
- TECHNICAL 9.7, the `toolsets` row: names only; a toolset has no adopted revision in the
  kernel, the host's checks decide what the child's own handle reaches (F1.4, a clarification).
- TECHNICAL 11 `persist`, and the 9.7 `persist` row: OpenAI `persist: false` is not built for
  any OpenAI session, a known limit (F1.5, found by the review; Upkeep).
- TECHNICAL 16 case 24 and the Budget record: a root's limit stop interrupts its live child;
  p95 per step; stage F not done until the page-level budgets are measured (F1.1, F1.9).

## 2026-11-26: S134, stage F terms and S132's polish (build team, Claude)

Who: the S134 build team, settling the deputy's spec-check findings on the sketch (PLAN, S134:
"the build team settles the first four with spec-change") and S132's review polish P1.1 to P1.12
(PR #59, "Review r1 by Claude"). No vision sentence, `must`, or security check changed; no
statement weakened. S132's nine Door C choices stand.

Statements:
- FUNCTIONAL 1, new terms **live child** (decided, said by the spec-check: `subagent-limits`
  names OpenAI children while FUNCTIONAL keeps "subagent" for Claude) and **model step**
  (decided, same source: `max-turns` counts OpenAI model steps, not turns). The field names
  stay (`subagent-limits`, `max-turns`: profile formats of 4.1); the terms say what they count.
  TECHNICAL 9.2 and 9.7 cite them.
- FUNCTIONAL AGT-F-36: "consecutive failed tool calls" becomes "consecutive failed or denied
  tool calls" (inferred from TECHNICAL 9.7, which already counted denials; the spec-check's
  unsure item 1), and a new sentence: a token cap with missing counts fails the turn and names
  it (inferred from TECHNICAL 9.7 `usage-unavailable`; unsure item 2). "native model-turn
  limit" becomes "native model-step limit" (the rename above).
- TECHNICAL 9.7 Admission: the order of the five checks and that the comparison step returns
  every refusal at once (P1.11); rules compare as written, globs as globs, no `describe`
  (P1.4); a `persist` row: `false` when the root's is (P1.3, a narrowing, fails closed).
- TECHNICAL 9.7: the live cap counts live children; a child the owner continues after its call
  resolved is the owner's work, intended (P1.2).
- TECHNICAL 9.7 terminal outputs: codes for a child request stopped `busy` (`busy`) and an owner
  interrupt of the child's first turn (`interrupted`); `aborted` only when the parent's call
  itself is aborted (P1.5).
- TECHNICAL 9.7: parent `interrupt` interrupts live children; parent `cancel` or `delete`
  cancels them; a child is never deleted with its parent (P1.1).
- TECHNICAL 9.7 Limits: a final text answer that crosses `max-tokens` ends `stopped`; the root's
  cap excludes its children's tokens, with the bound (P1.9); what counts as success and failure
  in the tool-error streak.
- TECHNICAL 9.7: Claude's `max-tokens`, `max-tool-errors` "refused" (11), not "rejects in stage
  F" (P1.11); `subtype: "error_max_turns"` named; a known limit for the unprobed
  `model_usage_since_last_result` (P1.6, fails safe).
- TECHNICAL 9.3 R4: the paused-child row holds for every child, intended (P1.8).
- TECHNICAL 17: how the stage F fixture keeps each child to one request slot (P1.7).
- TECHNICAL 16 cases 23 and 24: `usage-unavailable`, a denial in the streak, a child interrupt,
  cancel and delete, and a `task`/`skill` toolset collision (P1.10).
- Wording: a blank line before "The function and its lifetime", a straight apostrophe in 14
  (P1.11).

Not changed: P1.12 (`factory/spec-check-S132.md` is the deputy's record).
