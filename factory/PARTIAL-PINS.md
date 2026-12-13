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
| AGT-F-26 | `kernel/tests/it/openai_tools.rs` names AGT-F-26 on tests of approved toolset listing, refusal before a call, and separate effect keys and outputs per call; `console/test/host/stage_d.mjs` names it on an approved fixture call assertion. | Watane's host owns origin-scoped toolset consent and per-call budget enforcement. The Stage D fixture imports `mods:agent/sessions@0.1.0` and cannot link with the `0.2.0` kernel under Watane rc.5, so its assertion has not run on this build. R1.1's minimal WIT bump to `0.2.0` failed during Stage D setup: its generated `watane:host@0.1.0` dependency conflicts with `0.2.0`; its synchronous client logic would also need the new async sessions calls. The fixture migration remains open. |
| AGT-J4 (Stage C protected folder) | `console/test/host/stage_c.mjs` checks a `~/.ssh` folder fails `bad-launch` before any app question. | The kernel allocates the session before the host rejects that folder; its failed record remains charged until the participant deletes it. |
| AGT-F-22 | `console/test/host/shell_s221.mjs` asserts the host launch's tools, sandbox flag, network domains, and web allows. | Workspace confinement of programs and web use. |

AGT-F-17, AGT-F-18, AGT-F-20, AGT-F-21, AGT-F-23, AGT-F-30,
AGT-F-35, and AGT-F-53 have no behavior in this repository to pin;
Watane's host or app holds those behaviors.
