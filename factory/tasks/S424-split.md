# S424 task cut and split decision

Start: 2026-12-11 11:11:39 UTC. Source: `factory/PLAN.md` S424 and its async-first M2 entry, on `origin/main` 821359b. The release dependency is watane v0.1.5-rc.5, whose source checkout is at 9a079907875ba54ebc81c80e6dc3d985b6c884e1.

The S424 sketch requires a replacement of four mod WIT worlds, the host WIT copies, the native kernel's drivers, two Claude providers, the OpenAI transport and loop, the mock, the public C5 surface, the console's browser client, the installed demo and three CI jobs. Watane 0.2.0 removes `streams`, `stream-sink`, `stream-producer`, and `https-stream`; it makes Claude and toolsets resources and introduces `state.commit`. Existing code uses all the removed interfaces. A superficial WIT version bump cannot build.

## Proposed first part: backend and conformance (S424)

1. Specify M2 and C5-async, remove the two superseded functional sentences, define cancellation, state commit and session lifetime in TECHNICAL, and record the human's #282 decision in `design/LOG.md`.
2. Replace the four host WIT copies and mod worlds with watane 0.2.0; settle the exported `mods:agent` and `mods:claude-code` WIT in the specs and copies.
3. Migrate the kernel's state adapter to fallible host state and explicit `state.commit`, with rollback and conflict tests.
4. Migrate the unchecked Claude provider to the 0.2.0 session resource and async events, commands and cancellation.
5. Migrate the checked Claude provider and its judge transport without letting unchecked input cross before its verdict.
6. Migrate kernel session start, say, interrupt and cancel to async calls and host resources.
7. Replace transcript attach and live delivery with replay followed by a WIT stream; retain owner checks and no lost or doubled entry.
8. Migrate ask and answer paths, including first-answer wins, expiry and session allows.
9. Replace the OpenAI `https-stream` transport with account-bound HTTPS and the async Responses loop, preserving pause and backoff.
10. Migrate toolset opening, per-call dispatch, repeat safety and broker admission to 0.2.0 resources.
11. Add the kernel's own turn deadline, step cap and Stop, independent of host call time limits.
12. Define and implement one awaited C5-async role turn with typed failures and drop cancellation in the kernel.
13. Migrate the scripted mock to the same 0.2.0 sessions and C5-async contract.
14. Make `c5_conformance.mjs` run the identical async assertions against the kernel and mock.
15. Move `factory-ci.yml`, `installed-agent.yml`, `mock-ci.yml` and the installed Mac wrapper to rc.5; pin the downloaded archive digest; update host WIT copy check for the release.
16. Run backend release journeys with fake Claude and scripted OpenAI in CI, then the whole backend gate.

These are 16 distinct interfaces or components. The first part would deliver a callable async backend and conformance proof, but its PR would not claim the S424 console outcomes.

## Proposed second part: console and installed demo (new slice id from deputy)

17. Migrate the console's browser API adapter to async sessions and streamed events.
18. Show live replay and status in the transcript with the existing follow-at-end behaviour.
19. Show Claude asks with full input, diff and deadline, and submit one answer.
20. Show OpenAI pause and named Stop, deadline and step-cap results.
21. Show consent withdrawal as an ended stream with its cause.
22. Migrate the console view and layout tests to the async client.
23. Migrate the installed fake-Claude and scripted-OpenAI journeys to rc.5 and add a real-install console check.
24. Run the full gate and slow page, host and installed suites; trace every S424 requirement id.

The 24 tasks exceed the foreman section 1 limit of 20 for one PR. Each count is a separate compile or test boundary, not a phase label; combining them would hide an independent regression surface. The two parts can be merged in order. The console part can build against the merged C5 and sessions WIT rather than a speculative interface.

## Decision requested

May the deputy split S424 into a backend and conformance PR (tasks 1–16 on `slice/S424`) and a new console PR (tasks 17–24, new id), moving S424 outcomes 1 and 4's console checks to that second PR?

- **Recommend split.** Undo cost: no code undo; the deputy adds the second sketch and its requirement trace. The first PR proves the async backend, C5 and mock without claiming the console demo.
- **Keep one S424 PR.** Undo cost: none, but it contains 24 task surfaces and cannot satisfy the foreman 20-task review limit without changing that process rule. The backend and console must be rebased and reviewed together.

No product, wire or security contract is relaxed by the proposed split. The existing main branch stays the working release until both parts land.
