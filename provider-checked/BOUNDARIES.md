# Boundaries of the checked provider

The provider rows of `design/TECHNICAL.md` section 14 of this repository (agentic-harness, which holds
this provider in `provider-checked/`, R-B1), copied for S127 (refresh them when they change). Section 14 is the
one boundary list (`factory/config.toml` `boundaries`); this is a copy.
Paths in "Files" are relative to the repository root or to the watane checkout, as there.

| Property | Holds by | Files |
|---|---|---|
| A failing check cannot let a tool run | `onFailure: block` confirmed in `initialize` (4.5); the checked provider commits an unsafe verdict before answering `deny` | watane `host/src/agent/claude/init.rs`, `control.rs`; `provider-checked/mod.toml`, `provider-checked/logic/src/judge.rs`, `provider-checked/logic/src/lib.rs` |
| "Safe" cannot widen the mode | checks answer `none` or `deny`, never `allow` (4.5); the checked provider answers an ask only `deny`, a safe ask goes to the owner (10) | watane `host/src/agent/claude/control.rs`; `provider-checked/logic/src/judge.rs`, `provider-checked/logic/src/lib.rs` (a safe ask goes on unanswered) |
| A judge key goes only to its judge | the account binding of `judge` (identity, value, origin parse and lifetime as 5): the provider it was entered for, `POST`, the account's origin in the provider's `[http]`, no redirects (5); the same binding means the session's excerpt (the tool call, its input and the 4 KiB transcript excerpt of 10) leaves the machine only to the participant's own judge | watane `host/src/agent/accounts.rs`, `app/` judge account; `provider-checked/mod.toml`, `provider-checked/logic/src/judge.rs`, `provider-checked/logic/src/lib.rs` |
| A mod in the middle gains no authority | host consent (8); the providers' `sessions` compare one pinned kernel identity (2.2, 10) | watane `host/` consent, `app/` consent storage; `mod.toml`; the providers' `mod.toml` and `src/lib.rs` (the unchecked one: `provider/mod.toml`, `provider/wit/world.wit`, `provider/logic/src/lib.rs`, `provider/BOUNDARIES.md`); the checked one: `provider-checked/mod.toml`, `provider-checked/wit/world.wit`, `provider-checked/logic/src/lib.rs`, `provider-checked/BOUNDARIES.md`; `factory/release.sh` pins the release identity |
| A session is private | owner checks on `sessions.tool-identity` as on every session call; the provider returns only the host's identified start value to the pinned kernel (2.2, 2.3, 9.3) | `kernel/src/sessions.rs`, `kernel/src/record.rs`, `kernel/wasm/src/component.rs`, `kernel/wasm/wit/world.wit`; `provider/logic/src/lib.rs`, `provider-checked/logic/src/lib.rs` |
