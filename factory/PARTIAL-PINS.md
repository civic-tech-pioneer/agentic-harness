# Partial requirement pins

These tests check part of a requirement. The untested part remains open even when
`spec-trace.sh` reports the requirement as `built` from the test citation.

| Requirement | Checked here | Unchecked here |
|---|---|---|
| AGT-F-34 | `provider-checked/logic/src/tests.rs` asserts the provider verdict contains each judge question and score. | That the reasons reach a client and are visible there. |
| AGT-F-22 | `console/test/host/shell_s221.mjs` asserts the host launch's tools, sandbox flag, network domains, and web allows. | Workspace confinement of programs and web use. |

AGT-F-17, AGT-F-18, AGT-F-20, AGT-F-21, AGT-F-23, AGT-F-30,
AGT-F-35, and AGT-F-53 have no behavior in this repository to pin;
Watane's host or app holds those behaviors.
