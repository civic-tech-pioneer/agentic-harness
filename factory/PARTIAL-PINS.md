# Partial requirement pins

These tests check part of an AGT-F requirement; the unchecked part remains open.
Currently, `.claude/factory/spec-trace.sh` does not count their AGT-F test citations
as `built`: its evidence search reads only the test lines that contain `F-`
followed immediately by an uppercase letter, and `AGT-F-` is followed by a digit.
An AGT-F citation on a line that also names such an id (as AGT-F-32 does beside
F-AGENT-9) is counted. For example, it reports AGT-F-22 and
AGT-F-34 as `claimed` from `factory/DONE.md`; an `F-<UPPERCASE>` id added beside
either citation would make it report `built`. A trace status does not establish
that the whole requirement is tested; use the checked and unchecked parts below.

| Requirement | Checked here | Unchecked here |
|---|---|---|
| AGT-F-34 | `provider-checked/logic/src/tests.rs` asserts the provider verdict contains each judge question and score. | That the reasons reach a client and are visible there. |
| AGT-F-22 | `console/test/host/shell_s221.mjs` asserts the host launch's tools, sandbox flag, network domains, and web allows. | Workspace confinement of programs and web use. |

AGT-F-17, AGT-F-18, AGT-F-20, AGT-F-21, AGT-F-23, AGT-F-30,
AGT-F-35, and AGT-F-53 have no behavior in this repository to pin;
Watane's host or app holds those behaviors.
