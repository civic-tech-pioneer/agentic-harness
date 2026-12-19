# Agentic harness: technical specification

How the agent layer does what `FUNCTIONAL.md` says. Each answer to an open point of the proposal
(`N<n>`, `R<n>`) is a rule in the section that owns its fact, cited by its id. Origin:
`ARCHITECTURE-PROPOSAL.md` (revision 4) and `NOTES.md`.

Sections 1 to 17 and 19 are the backend, which comes first, and are in this file. Section 18 is
the console, a capability with its own documents in [`console/`](console/TECHNICAL.md). It uses
only the kernel interface of 2.3, and a console slice that needs more adds it to the backend
sections first.

## 1. Parts and layout

Realises: – (the parts of the layer and where each lives; VB1)

| Part | Where | Owns |
|---|---|---|
| Component pipes | Watane host 0.2.0 runtime | futures, streams and cancellation (3) |
| H2 Claude Code | host, `host/src/agent/claude/` (`launch.rs`, `run.rs`, `control.rs`, `init.rs`) | launch parsing, flags, the process, stdin and stdout, `initialize` and `init` checks, pending asks (4) |
| H3 HTTPS streams | host, `host/src/agent/https_stream.rs` | one request, SSE splitting, idle timeout, account binding (5) |
| H4 Agent tools | host, `host/src/agent/tools.rs`, with the MCP broker of host 10 | handles, MCP tokens, keyed jobs (6) |
| H5 Requests | host, the W35 request table | effects applied after a durable commit (7) |
| H7 Timers | host, `host/src/agent/timers.rs`, host state | timers per mod, kept across restarts (7) |
| H6 Consent, accounts | app | consent words and storage, Sign in with ChatGPT, the token file, the judge key (8, 5) |
| WIT | Watane `host/wit/v0.2.0/` | the host interfaces of section 2 |
| pkg | pkg 4.5, 5.1, 7.2 | import and export rows, two grant kinds (15) |
| dev | `dev/` | a fake `claude` and a scripted Responses server, which also serves a judge origin (the judge fake, 16), for previews and tests (12) |
| M2 Kernel | mod `mods:agent`, this repository (R1) | profiles, offers, sessions, transcripts, broker, OpenAI loop, delegation (9) |
| M1 Providers | two mods `mods:claude-code`, from two publishers: both in this repository, the unchecked one in `provider/`, the checked one in `provider-checked/` (R-B1) | unchecked: start and hand off; checked: judge then forward (10) |
| C1 Console | the kernel's page, `ui/`, built from `console/` in this repository | starting sessions, the transcript, the status line, asks, the queue, the session list (18) |

**Capabilities.** One part of this unit has its own documents; the rest of the unit (the kernel,
the providers and the host parts) stays in this file, because its sections cite each other more
than any line between them would save.

| Capability | Sections | Code | Depends on |
|---|---|---|---|
| [console](console/TECHNICAL.md) | 18 | `console/`, `manager/`, built into `ui/` | the kernel interface (2.3) and the state rules it names (9.x); nothing depends on it |

**This repository** is the kernel `mods:agent` and its console (R1), and both providers: the
unchecked one in `provider/`, the checked one in `provider-checked/` (R-B1). A provider may move to
its own repository later if there is evidence it should; that is an option, not a rule (R-B1). The
kernel's pure logic is a plain Rust crate, `kernel/` (`agent-kernel`, serde only), with its own
tests; the WASM mod `kernel/wasm/` wraps it. Layout (a slice that renames a file updates sections 1
and 14 in the same commit):

- `kernel/src/`: `lib.rs` (exports), `error.rs` (12: codes, problems, refusals), `profile.rs`
  (4.1, 4.2, 9.2: parsing and grammar), `overlay.rs` (9.2: overlays that only narrow), `refuse.rs`
  (11), `check.rs` (9.2 `check`: every refusal at once), `named.rs` (2.3 `profiles` and `check` by
  name, 9.1 `access/`), `sessions.rs`, `queue.rs`, `record.rs`, `state.rs`, `active.rs`, `transcript.rs` and
  `quota.rs` (9.1, 9.3, 9.4: records, keys, queue, quota, entries, attach), `launch.rs` (4.1, 4.6,
  9.2: the launch document), `call.rs` (2.1: one exported call), `broker.rs` and `rules.rs` (9.6,
  session allows), `delegation.rs` (9.7), `manage.rs`, `access.rs`, `offers.rs` and `withdraw.rs` (9.10:
  manager authority, pinned entries, offers, withdrawal), `openai/` (9.5: `wire.rs` the wire
  history, repair, the body and its budget; `answer.rs` the host's https items classified;
  `run.rs` the loop's states, requests, retries, pauses, slots and restart; `tools.rs` toolsets,
  the broker's OpenAI asks and the jobs; `task.rs` delegation; `skill.rs` the listing and read of
  compiled skill files, 11), `adapters/` (9.8); `kernel/examples/check.rs` (the maker's command)
  and `kernel/tests/it/` (the tests).
- `mod.toml` at the root.
- `kernel/wasm/` (`agent-mod`, the WASM wrapper): `wit/world.wit` (2.3, the imports and exports of
  2.1) with `wit/deps/watane-host/` (2.1, "Exact text"); `src/lib.rs` (the exports, the owner
  checks by `caller.identity()`, the host and state over the imports; 14), `src/map.rs` (routing,
  including an access stream's items and end to 9.10's answers) and `src/component.rs`;
  `logic.wasm`, built from it by `factory/gate.sh` and git-ignored. It is prebuilt logic (watane
  dev 7.1): dev's builder takes only `logic/src` and the crates of its allowlist (dev 6.2:
  `wit-bindgen`, `serde`, `serde_json`), and the kernel needs the crates of 13.
  World `agent` imports the async, error-bearing `mods:agent/offers@0.2.0`
  collect and `mods:agent/skill-offers@0.2.0` collect (9.10).
- `manager/`: the profile manager view of the kernel's page, built into `ui/manager/` by the
  console's toolchain (`console/vite.manager.config.ts`; 18.1).
- `console/` (source) and `ui/` (built from it), 18.
- `mock/`: a test-only mod that exports the same `sessions` WIT as the kernel, against scripted
  answers (2.3).

A provider holds `mods:claude-code` with `logic/src/lib.rs`. Each is a self-contained mod: its own
`mod.toml`, `wit/world.wit`, `logic/` crate and tests, no path into `kernel/` or `console/`. The
checked one, `provider-checked/`, also holds `logic/src/judge.rs` (10: the System One request, its
reading and the threshold mapping), `mod.toml` with `[http]` for the judge's host, `wit/world.wit`
(`sessions`, `settings`, and the sink, producer and timer exports), `logic/src/lib.rs` (the owner
check, the judged sequence of 10 and the breaker, behind a `Host` trait tested natively) and `ui/`
(the thresholds page). The boundaries of both are the provider rows of 14, in this repository's one
boundary list (`factory/config.toml` `boundaries`); each provider's `BOUNDARIES.md` is a copy of
those rows beside it. The kernel links the unchecked provider as a local provider
(`kernel/wasm/deps.json`, `kernel/wasm/wit/deps/claude-code/`, written by `watane-dev add`).

`factory/release.sh <publisher-home> <publisher-channel-link> --loopback`
(wrapped by `factory/publish-test-mods.sh` in the installed journey)
assembles the two mod folders in a temporary directory. It builds the WASM
components, console and profile manager under the agent mod's `ui/`. It publishes
the prebuilt provider first, then uses `watane-dev add --release` to bind the
staged agent to that release. It checks and publishes the agent and prints
its install link. Both releases use the same test publisher. The publisher
app signs them on approval and exports the site. The configured loopback URL
serves that directory throughout publishing and installation.

A new source file starts with a `//!` line that cites its section here, as
every watane file does.

## 2. Interfaces

Realises: AGT-F-6, AGT-F-7, AGT-F-8, AGT-F-9, AGT-F-10, AGT-F-11, AGT-F-12, AGT-F-13, AGT-F-14, AGT-F-15, AGT-F-32, AGT-F-41, AGT-F-54, AGT-F-58, AGT-F-59

### 2.1 Host (`watane:host@0.2.0`)

The canonical host declarations are `watane/host/wit/v0.2.0/host.wit` and
`accounts.wit` at Watane 0.2.0. Kernel and provider worlds import those exact
interfaces; they do not declare a parallel stream, request or HTTP interface.
The host seam used by this layer has these exact function signatures, excerpted from those files:

```wit
interface state {
  get: func(key: string) -> result<option<list<u8>>, state-error>;
  put: func(key: string, value: list<u8>) -> result<_, state-error>;
  delete: func(key: string) -> result<_, state-error>;
  variant state-error { conflict, refused(code) }
  commit: func() -> result<_, state-error>;
}
interface caller {
  who: func() -> result<string, code>;
  identity: func() -> result<string, code>;
  connection: func() -> result<option<string>, code>;
  request-scope: func() -> result<option<string>, code>;
  cancelled: func() -> bool;
  on-cancel: async func();
}
interface timers {
  variant timer-error { too-many, bad-id, bad-delay, refused(code) }
  after: func(id: string, delay-ms: u64) -> result<_, timer-error>;
  cancel: func(id: string) -> result<_, code>;
  firing-origin: func() -> result<option<string>, code>;
}
interface timer-sink { fired: async func(id: string); }
interface claude-session {
  resource session {
    events: func() -> result<tuple<stream<list<u8>>, future<result<_, end>>>, session-error>;
    say: async func(content: string) -> result<_, session-error>;
    answer: async func(ask: string, d: decision) -> result<_, session-error>;
    interrupt: async func() -> result<_, session-error>;
    compact: async func() -> result<_, session-error>;
  }
}
interface claude-code {
  use agent-tools.{toolset};
  record starting { progress: stream<progress>, session: future<result<session, start-error>> }
  start: func(launch: string) -> result<starting, start-error>;
  record identified-session { session: session, identity: string }
  record identified-starting { progress: stream<progress>, session: future<result<identified-session, start-error>> }
  start-with-tools: func(launch: string, tools: borrow<toolset>) -> result<identified-starting, start-error>;
}
interface claude-code-shell {
  use agent-tools.{toolset};
  record starting { progress: stream<progress>, session: future<result<session, start-error>> }
  start: func(launch: string) -> result<starting, start-error>;
  record identified-session { session: session, identity: string }
  record identified-starting { progress: stream<progress>, session: future<result<identified-session, start-error>> }
  start-with-tools: func(launch: string, tools: borrow<toolset>) -> result<identified-starting, start-error>;
}
interface agent-tools {
  resource toolset {
    describe: func() -> result<list<tool>, tools-error>;
    call: async func(key: string, tool: string, args: string) -> result<string, tools-error>;
    open-session: func() -> result<session-tools, tools-error>;
  }
  resource session-tools {
    identity: func() -> result<string, tools-error>;
    call: async func(key: string, tool: string, args: string) -> result<string, tools-error>;
  }
  record opening { progress: stream<progress>, toolset: future<result<toolset, tools-error>> }
  open: func(toolsets: list<string>) -> result<opening, tools-error>;
}
interface agent-access {
  ask: async func(q: question) -> result<stream<list<u8>>, access-error>;
}
interface accounts {
  use wasi:http/types@0.3.0.{request, response, error-code};
  record sending { progress: stream<progress>, response: future<result<response, error>> }
  send: func(account: string, request: request) -> result<sending, error>;
}
```

**W-SKILL-CONSENT, supplied by Watane v0.2.0-rc.2.** The host
`agent-access.ask` question variant and app consent view need two distinct
skill operations. `skill-store(local-name, summary)` carries a kernel-built
summary of at most 4 KiB, and `skill-remove(local-name)` names the skill to
delete. Each uses the existing direct answer stream, page and connection
binding, cancellation, and open-question cap. The app must say “skill” in
its own save and delete words and display the kernel summary as untrusted
plain text. The `store` and `remove` cases say “profile” and cannot serve this need.
Watane v0.2.0-rc.2 supplies the skill cases and app words; Watane owns their WIT and implementation (8, 9.10).

The snippets omit unchanged type definitions only; the two host WIT files are
normative for their `code`, `end`, `progress`, `tool`, `question` and error
variants. `state.commit` is the durable point before a model, tool or consent
effect; awaited calls then use a new transaction and commit each completed
entry before publishing its live update. A conflict retries the bounded
state step without replaying an already issued external effect. A caller drop
sets `caller.cancelled` and resolves `caller.on-cancel`; each awaited turn
selects it alongside the host future or stream, cancels its resources, writes
an interrupted turn if its owner still has authority, and returns. A host
refusal is a typed WIT error and cannot be treated as a successful effect.
The host keeps origin client, grant and consent checks at each host operation.
A timer firing reads the typed `firing-origin` result and applies the owner
comparison of 9.5; timers serve deadlines and recovery, not ordinary turn
polling. The host's own 0.2.0 `accounts.send` uses a WASI HTTP request and
response, with the credential never exposed to the mod. `agent-access.ask`
awaits the app answer in the kernel's page chain, and the manager binds its
lease to `caller.connection` as in 9.10.

### 2.2 Providers (`mods:claude-code@0.2.1`)

```wit
package mods:claude-code@0.2.1;

interface sessions {
  use watane:host/claude-types@0.2.0.{start-error, session-error, decision};
  record started { session: string, direct: bool, identity: option<string> }
  start: async func(request: string, launch: string, input: string, toolsets: list<string>) -> result<started, start-error>;
  consent: async func(request: string) -> option<string>;
  events: async func(session: string) -> stream<list<u8>>;
  say: async func(session: string, content: string) -> result<_, session-error>;
  answer: async func(session: string, ask: string, d: decision) -> result<_, session-error>;
  interrupt: async func(session: string) -> result<_, session-error>;
  compact: async func(session: string) -> result<_, session-error>;
}
```

For a Claude profile with toolsets, the provider opens the compiled toolset
names under the origin client's host consent, holds that resource throughout
the session, and calls the host's `start-with-tools` (or its shell twin).
`started.identity` is exactly the host's `identified-session.identity`; the
provider does not derive or mint it. A profile without toolsets keeps the
ordinary `start` and returns `none` for identity. The kernel stores the value
before it reports the drive's tool calls. The provider interface is paired
with the kernel's 0.2.1 import; an older provider cannot supply this result.

`start-error`, `session-error` and `decision` have the exact cases of
`watane:host/claude-types@0.2.0`. The provider keeps the host-owned
`claude-session.session` resource in its long-lived instance and exposes an
opaque session id to the kernel. Both providers keep the host start's
`consent-pending {what}` progress in memory under the kernel session request
while `start` waits. The kernel polls `consent(request)` every 50 ms during that
wait and shows `consent {what}` in the live attachment. The entry is cleared
when start resolves or its caller drops; `consent` returns `none` to a non-kernel
caller. Two starts with the same request string can share this display-only consent entry; only one session is started. The typed `start-error` is retained; a refused start sends
no first input or judge request. `events` is a direct byte stream: a writer
in the provider instance copies host event items in order. Each item is one
UTF-8 JSON object. A non-kernel caller receives exactly one
`{"type":"error","code":"not-owner","message":"caller is not the kernel"}`
item, then closure. An unknown or lost provider session uses the same
shape with code `unknown-session` or `gone`. A normal host end sends one
final `{"type":"provider-ended","cause":"<code>","message":"<detail>"}`
item after all preceding events, then closes. The cause codes are fixed in
10 and 12; the kernel commits that end before it reports the turn's terminal
state. Dropping the
kernel's event reader ends that writer and closes or interrupts the host
session; it never grants another caller authority over the resource. The
checked provider's failed host `say` emits an `error` item with code `say`,
then a terminal `provider-ended` with cause `failed` and `say:` detail (10),
unless the host reports `Gone` (cause `gone`) or a consent refusal
(cause `consent-refused`).
Consent refusal keeps `consent-refused` as the terminal cause and its scope
as the message, even if a local error was recorded first. A pipe closed
without a final item gives the kernel a `provider-ended` outcome with cause
`unreadable`, never success; no provider terminal item is invented (9.3, 12).
The `events` export is async so its `spawn_local` writer remains within that
export's live computation after the direct stream reader is returned; a
sync export cannot host that writer. Watane's `async-provider` fixture uses
the same `async func() -> stream<list<u8>>` form.
The unchecked provider passes items through. The checked provider waits for
its judge before first input, each input, tool call and ask (10) and commits
its verdict before sending the approved action to Claude. The provider
compares `caller.identity()` with the kernel's pinned identity on every
method; methods other than `events` and `consent` return the shared `not-owner`
error. `consent` returns `none` to a non-kernel caller.
It does not expose a WIT
resource across a mod link: Watane 0.2.0 does not pipe mod-defined resources.

### 2.3 Kernel (`mods:agent@0.2.1`)

```wit
package mods:agent@0.2.1;

// The agent kernel (TECHNICAL 2.3). World `agent` links against host 19 with watane F-P2's
// `agent-access` and `caller.connection` (TECHNICAL 15).

interface sessions {

  record page { entries: list<string>, last: u64 }
  record session-info { id: string, title: string, profile: string, backend: string, workspace: option<string>, turn: string, updated: u64 }
  record queued-input { n: u64, input: string }
  record refusal { field: string, backend: string, model: string, reason: string }
  variant error { not-owner, unknown-session, refused(list<refusal>), queue-full, quota, paused(u64), backend(string), unknown-input, unknown-allow, behind(u64), too-large(u64), busy }

  start: async func(key: string, profile: string, overlay: string, input: string) -> result<string, error>;
  tool-identity: async func(session: string) -> result<string, error>;
  start-in-folder: async func(key: string, profile: string, overlay: string, input: string, folder: string) -> result<string, error>;
  record role-answer { session: string, turn: u64, answer: string }
  variant role-error { not-allowed(string), refused(string), unavailable(string), failed(string), unreadable(string) }
  // The string's leading code and cause are mapped in 12. `session-limit` is
  // reserved for the owner's stored-session cap; it is not a new WIT case.
  role-turn: async func(key: string, profile: string, text: string) -> result<role-answer, role-error>;
  record profile-info { name: string, backend: string, model: option<string> }
  profiles: async func() -> list<profile-info>;
  check: async func(profile: string, overlay: string) -> list<refusal>;
  record attachment { reader: u64, body: stream<list<u8>> }
  attach: async func(session: string, after: u64, caps: string) -> stream<list<u8>>;
  drive: async func(session: string) -> result<_, error>;
  read: async func(session: string, after: u64, before: option<u64>, max: u32) -> result<page, error>;
  say: async func(session: string, key: string, input: string) -> result<u64, error>;
  answer: async func(session: string, key: string, ask: string, decision: string) -> result<_, error>;
  interrupt: async func(session: string, replacement: option<string>) -> result<_, error>;
  cancel: async func(session: string);
  %list: async func(after: option<string>, max: u32) -> result<list<session-info>, error>;
  rename: async func(session: string, title: string) -> result<_, error>;
  delete: async func(session: string) -> result<_, error>;
  queued: async func(session: string) -> result<list<queued-input>, error>;
  unqueue: async func(session: string, n: u64) -> result<_, error>;
  take-back: async func(session: string, allow: string) -> result<_, error>;
}
interface owner-reader {
  use sessions.{attachment};
  attach: async func(session: string, after: u64, caps: string) -> attachment;
}

interface manage {                                   // the kernel's page, on the participant's lease only (9.10): else `not-owner`
  use sessions.{error};
  record stored-profile { name: string, digest: string, rev: u32, bytes: u32, offer: option<string>, stale: bool, gone: bool }
  enum standing { current, changed, stale }
  record allowed { profile: string, digest: string, standing: standing }
  record client-info { identity: string, allowed: list<allowed>, asking: list<string> }
  record offer-info { name: string, description: string, digest: string, bytes: u32, adopted-as: list<string> }
  open: async func() -> result<string, error>;
  close: async func() -> result<_, error>;
  profiles: async func(after: option<string>, max: u32) -> result<list<stored-profile>, error>;
  profile: async func(name: string) -> result<string, error>;
  put-profile: async func(name: string, profile: string) -> result<string, error>;
  delete-profile: async func(name: string) -> result<_, error>;
  clients: async func(after: option<string>, max: u32) -> result<list<client-info>, error>;
  forget: async func(client: string) -> result<_, error>;
  allow: async func(client: string, profile: string) -> result<_, error>;
  withdraw: async func(client: string, profile: string) -> result<u32, error>;
  offers: async func(after: u32, max: u32) -> result<list<offer-info>, error>;
  offer-text: async func(offer: string, digest: string) -> result<string, error>;
  adopt: async func(offer: string, digest: string, %as: string) -> result<string, error>;
}

world agent {
  import watane:host/state@0.2.0;
  import watane:host/caller@0.2.0;
  import watane:host/timers@0.2.0;
  import watane:host/host-info@0.2.0;
  import watane:host/accounts@0.2.0;
  import watane:host/agent-tools@0.2.0;
  import watane:host/reader-stream@0.2.0;
  import watane:host/agent-access@0.2.0;
  import mods:claude-code/sessions@0.2.1;
  import mods:agent/offers@0.2.0;
  import mods:agent/skill-offers@0.2.0;
  export sessions;
  export skill-manage;
  export manage;
  export watane:host/timer-sink@0.2.0;
}
```

Every `sessions` and `manage` export is `async func`, including
state-only reads and writes, so one world uses wit-bindgen 0.63's async
export bindings and no sync export attempts to retain a spawned task.
`drive` can remain awaited while an owner ask is open or an OpenAI tool job
awaits a slot; its cancellable checks run every 50 ms (7, 9.5).
The existing `offers` and `skill-offers` collects remain imports at
`mods:agent@0.2.0`, so installed offering mods keep linking. The new
`skill-manage` and `sessions` exports use `mods:agent@0.2.1`.

```wit
package mods:agent@0.2.0;

interface offers { // collect exported by offering mods, imported by the kernel
  use watane:host/refusal@0.2.0.{code};
  record offered-profile { name: string, description: string, profile: string }
  profiles: async func() -> result<list<offered-profile>, code>;
}

interface skill-offers {
  use watane:host/refusal@0.2.0.{code};
  record skill-file { path: string, content: string }
  record offered-skill { name: string, description: string, files: list<skill-file> }
  skills: async func() -> result<list<offered-skill>, code>;
}
```

The new manager export has the kernel's 0.2.1 version while taking the old
`offered-skill` type from its collect import:

```wit
package mods:agent@0.2.1;

interface skill-manage { // the kernel's page, on the participant's lease only (9.10): else `not-owner`
  use sessions.{error};
  use mods:agent/skill-offers@0.2.0.{offered-skill};
  record skill-offer-info { name: string, description: string, digest: string, bytes: u32, adopted-as: list<string> }
  record stored-skill { name: string, offer: string, digest: string, rev: u32, bytes: u32, stale: bool, gone: bool }
  adopted-skills: async func(after: option<string>, max: u32) -> result<list<stored-skill>, error>;
  skill-offers: async func(after: u32, max: u32) -> result<list<skill-offer-info>, error>;
  skill-offer-text: async func(offer: string, digest: string) -> result<offered-skill, error>;
  adopt-skill: async func(offer: string, digest: string, %as: string) -> result<string, error>;
  delete-skill: async func(name: string) -> result<_, error>;
}
```

The profile `offers` collect and the separate `skill-offers` collect are
async and error-bearing under Watane W34. Both are imports from the kernel
mod's own package, so no host version migration is needed. A profile offerer
keeps exporting only `offers@0.2.0`; a skill offerer exports
`skill-offers@0.2.0`. A mod may export both. Each subscription link is
separate (9.10), and the kernel exports the additional
`skill-manage@0.2.1` without changing the existing manager ABI.

The `agent` world imports `watane:host/state@0.2.0`,
`caller@0.2.0`, `timers@0.2.0`, `host-info@0.2.0`,
`agent-tools@0.2.0`, `reader-stream@0.2.0`, `agent-access@0.2.0`, `accounts@0.2.0`,
`mods:claude-code/sessions@0.2.1`, `mods:agent/offers@0.2.0` and `mods:agent/skill-offers@0.2.0`. It exports
`sessions`, `manage`, `mods:agent/skill-manage@0.2.1` and `watane:host/timer-sink@0.2.0`. It does not import
`claude-session`: providers own those host resources. The provider world
imports `state`, `caller`, `claude-code` (or `claude-code-shell`),
`claude-session` and, for the checked provider, `accounts`, all at 0.2.0;
it exports `mods:claude-code/sessions@0.2.1`. The mock exports
`mods:agent/sessions@0.2.1` and implements its direct attach stream and
awaited role turn against scripted answers.

`tool-identity` reads only the named session's stored host-issued tool identity, after
the same owner check as `read`. It returns `not-owner` for another client,
`unknown-session` for an absent record, and `backend` if no host identity has
yet been acquired. The read never grants access to the session, a tool or a
toolset. The kernel records the host's value when a `drive` first opens that
session's tools and never mints one. `start` keeps returning the kernel's
`s<n>` id and remains a state-only call; the first drive acquires tools.
The additive 0.2.1 sessions export accepts callers built for 0.2.0.

`start`, `start-in-folder`, `check` and `profiles` read the pinned entries of 9.10,
and `profiles` and `check` add the caller to `clients`. `digest` is the
SHA-256 of a profile's stored bytes, 64 lowercase hex. Every `manage` or `skill-manage`
response is at most 256 KiB, `profile`'s, `offer-text`'s and `skill-offer-text`'s aside (one text,
at most 1 MiB, 64 KiB and 1 MiB of skill content plus bounded metadata respectively; 9.10).

**Session lifetime.** `start` and `start-in-folder`
validate and commit a new session with its first input pending, then return its
id. `say` commits a later input. Neither call starts provider or account work.
The owner calls `drive(session)` to run one pending turn. At most one drive
owns a turn; a second returns `busy`. `drive` is owner-only and may await
provider events, an account response, tool calls or an ask. It commits the
running state before an outside effect and commits each completed entry and
state transition before forwarding a live event. A dropped drive receives
`caller.on-cancel`, interrupts or closes its backend work, and commits an
`idle {interrupted}` turn; Stop through `interrupt` or `cancel` signals the
same in-instance turn controller. Another call may attach or answer while
`drive` awaits. No polling timer drives an ordinary turn. Timers remain for
real deadlines and restart recovery. A process restart leaves an uncompleted
turn recoverable under 9.3's restart rules, never falsely running.

`sessions.attach` returns a direct `stream<list<u8>>` for nested callers; the
page calls `owner-reader.attach`, which returns the same body in a host-issued
`{reader, body}` record. Each item is one UTF-8 JSON
object), with no WIT result wrapper: Watane 0.2.0 accepts only direct linked
or page pipes with this payload. Its first item on a refusal is
`{"_meta":{"watane":{"type":"error","code":"<fixed code>","message":"<cause>"}}}` and the
stream then closes. Otherwise a writer spawned in the kernel instance sends
stored entries after `after`, one `synced` marker, then live events. The writer
belongs to the async `attach` export's computation after it returns the
reader; `spawn_local` cannot carry this writer out of a sync export.
Watane's page adapter accepts the tracked record, while nested callers use
the direct stream form. The writer
registers its cursor under the same state and in-memory order gate as the
replay snapshot; commits between snapshot and registration enter its pending
queue. A live event is enqueued only after the entry's `state.commit` succeeds,
in commit order. Thus replay, marker and live contain each committed index
once even when a drive commits during attach. Dropping the stream removes
only this attachment. A second attach of the owner closes its predecessor. Backpressure
bounds the writer and ends a lagging attachment. In M2 the attachment writer checks for committed
updates every 50 ms; the host reader stream reports drop and replacement, and bounds each write.
Known limit: a racing duplicate `role-turn` can store a successful
answer before the original records a later drive failure; the first stored
result wins for that owner and key.

A duplicate arriving after a completed role turn's Stop commit, but before
the original's finish, returns the completed answer instead of storing a
permanent `failed`. The answer stays in the
transcript.

Known limit: if finishing a role turn is refused at the
full state byte cap, an owner `say` into that role session before the retry
can let the retry claim the next turn or poll `busy` until its caller gives
up. On the claim path, `role_drive_begin` has already set `drive_active`;
the component then returns `role turn claim changed` without ending that
drive. The owner's queued input is consumed and the turn holds a provider
slot until its turn deadline. It requires both the full-cap refusal and a
later input from the same owner; another owner cannot reach the session. A later fix must settle when
no drive is active and `drive_turn >= turn`, and distinguish `busy` with no
pending input from `busy` because a drive owns the turn.

`role-turn` is one awaited C5-async call. It checks pinned access and rejects
any profile with tools, shell, web, delegates or other interactive asks. The
caller sends plain text whose serialized ACP text block is at most 256 KiB, and supplies its idempotency key.
The kernel creates a session, commits its first input, drives one turn by the
same path as `drive`, and returns its final plain text. The `turn` in the
answer is the session's monotonically increasing accepted turn number,
starting at 1, also stored in its turn entries. A duplicate key returns the
stored answer and creates no second session or turn, even after the owner deletes
the finished session. Before the drive claims its input, a role session may
read `idle {awaiting-drive}` without an answer. After the claim it becomes
`idle` only when the turn ends, never between steps: `completed` has its answer,
or unreadable result, ready and `interrupted`, `failed` or `stopped` has a typed failure. The owner
may delete while a turn runs; the turn ends and a repeated key returns a typed
failure, never a second turn. Its stored session counts toward the owner's
session cap until the owner deletes it; only the owner may free that slot, and
the kernel never deletes it on its own. If the caller drops the
call, `caller.on-cancel` interrupts the turn, drops provider/account work,
and records the interrupted state; a later duplicate returns the recorded
failure, never reruns it. `not-allowed` covers absent pinned access;
`refused` a profile/overlay/input that cannot run tool-less; `unavailable`
the owner's stored-session cap (`session-limit`), no backend, grant, account
or capacity; `failed` a model, limit or cancelled turn; `unreadable` a
completed answer with no representable final text. Some payloads have a
leading code and cause message; others are diagnostic prose without a leading
code. Section 12 names the mapping. The kernel does not expose a credential
to the role.

`input`, `overlay`, `decision` and `caps` are JSON: ACP content blocks, an
overlay document (9.2), a decision (below), and ACP client capabilities.

`start-in-folder` has the same key kind and idempotence rule as `start`.
Before launch it refuses `{field: "folder"}` for a non-Claude profile, a
path that is not absolute, or a control character; it returns
`too-large(4096)` for a path over 4,096 bytes. The host refuses a forbidden
folder (4.6).

`answer`'s `decision` has exactly one of `allow` or `deny`, its value `true`:

| Decision | Meaning |
|---|---|
| `{"allow":true}` | allow this call |
| `{"allow":true,"for":"session"}` | allow it and add its (tool, scope key), shown as `reach` (9.4, 9.6), to the session's allows; refused `{field: "decision"}` for an ask with no `reach` |
| `{"allow":true,"input":{…}}` | allow with a changed input; only for `AskUserQuestion` and `ExitPlanMode` (4.5) |
| `{"deny":true,"reason":"<text>"}` | deny; `reason` is optional, empty when absent |

Any other shape, `{"none":true}` among them, or `for`, `input` or `reason`
with the wrong outcome, is `refused` with one refusal `{field: "decision", reason}`. A
check's `none` exists only in the checked provider's `claude-session.answer`
(2.1, 4.5), never in a client's `answer`. `answer`'s `ask` is
the `id` of the ask entry (9.4; the ask id of the deadlines in 9.3), never the
tool call id. A check (`kind: "check"`, 9.4) is answered only by the checked
provider (10); the owner's `answer` to it is refused, `{field: "ask"}`.
`allow` in `take-back` is the id of an `allow`
entry (9.4). `too-large(u64)` carries the limit in bytes, always (9.3). `busy`: another drive owns the turn, a drive finds no provider or request capacity (9.5), the session holds 64 pending answers (9.3), or the active index is full at 1 024 sessions (9.3, A3); its message names the cap. `read`: 9.4. `read`'s `max` is 1 to 256: `max` 0 is `refused` with one refusal `{field: "max", reason}` (11), and a `max` over 256 reads as 256.

## 3. Component-model pipes (Watane 0.2.0)

Realises: AGT-F-38, AGT-F-59

Host 0.2.0 futures and streams replace the host 0.1 stream table. A linked
or page-facing pipe carries only `future<list<u8>>`, `stream<u8>` or
`stream<list<u8>>`, directly in a function result; this layer uses the last.
One item is in flight per pipe. A producer awaits room; the host does not
issue numbered item callbacks, ready notifications or hand-offs. A pipe
larger than the host's pair allowance closes, and the producer treats closure
as cancellation. A page attachment is a direct kernel stream. Its writer is
spawned in the long-lived kernel instance, not a fresh call instance; it
replays, sends `synced`, then drains the ordered live queue of 2.3 and 9.4.
The host closes returned stream ends when the caller's call ends. In M2 the
writer checks for committed updates every 50 ms and cannot promptly observe
a quiet reader's drop; the 9.4 known limit covers its cleanup and bounded
delivery. An attachment drop never cancels the session.
Provider and account event readers await their input pipes and use the same
cancellation branch as `caller.on-cancel`. The stream carries no authority
beyond its call: every action still checks owner, origin, grant and consent.

## 4. Claude Code (H2)

Realises: AGT-F-17, AGT-F-18, AGT-F-19, AGT-F-20, AGT-F-21, AGT-F-22

### 4.1 The launch document

JSON with `"version": 1`, parsed into a Rust type that refuses unknown
fields. Each value goes out as one `--flag=value` argument.

| Field | Grammar or rule | Goes to `claude` as |
|---|---|---|
| `profile` | the session's kernel profile name (9.2), set by the kernel: `[A-Za-z0-9._-]{1,64}` as host 19.3 takes it; the kernel leaves the field out for a name outside it | nothing: the host uses it only in the workspace consent's words (8, "{profile}"), never as an argument |
| `workspace` | a workspace id the origin client holds (8), or `scratch` for a new scratch workspace (4.6) | cwd |
| `extra-workspaces` | workspace ids, the same rule except that `scratch` is refused | `--add-dir=` each |
| `model` | `[A-Za-z0-9.\-\[\]]{1,64}` | `--model=` |
| `fallback-models` | the same, at most 4 | `--fallback-model=` |
| `effort` | `low`, `medium`, `high`, `xhigh`, `max` | `--effort=` |
| `system-prompt` | `{replace \| append: text}`, at most 64 KiB | `--system-prompt=` / `--append-system-prompt=` |
| `tools` | names from the grant's allowlist (4.2); an absent `tools` and `[]` both mean no built-in tools | `--tools=` |
| `allow`, `deny` | `Name` or `Name(arg)`, `arg` without parentheses, no control character anywhere; Name from the allowlist or `mcp__watane__<tool>`; no comma, space or leading `-` outside the parentheses; an allow `Bash(…)` follows the grammar below; under the shell grant no `WebFetch` allow (those come from the sandbox's domain list, 4.2) | `--allowedTools=`, `--disallowedTools=` each |
| `mode` | `manual`, `accept-edits`, `plan`, `dont-ask` | `--permission-mode=` |
| `ask` | bool; `true` refused under the shell grant, which has no permission prompt tool | `--permission-prompts=host --permission-prompt-tool=stdio`, or `--permission-prompts=none` |
| `pre-tool-check` | `{timeout-s: 5..120}` | the host's PreToolUse callback in `initialize` (4.5) |
| `agent-handle` | a handle the origin client holds | `--mcp-config=/dev/fd/3` |
| `subagents` | each exactly `{name [a-z0-9-]{1,64}, description, prompt, tools ⊆ tools, model}`; any other key is refused by name; 64 KiB in all (subagents stay `--agents=` flags, N9) | `--agents=` |
| `subagent-depth` | 0..3, default 1; 0 also removes `Task` | env `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH` |
| `skills` | effective `{name [a-z0-9-]{1,64}, files}` after the kernel resolves a profile `{"adopted":"<local name>"}` (9.2); paths under the skill folder, no `..`, 1 MiB in all; a `SKILL.md` that starts with `---` has strict frontmatter, below | the run folder's plugin, `--plugin-dir=` |
| `sandbox` | the typed record of 4.2, `{enabled: true, network?: {allowedDomains: [<plain domain>, …]}}` and no other key; required with the shell grant and refused without it (a profile whose tools hold no shell tool is refused with one; an overlay whose `tools-` takes every shell tool away drops it, so the launch is one `claude-code.start` takes) | the host's `--settings=`, which writes every other sandbox setting itself, `allowUnsandboxedCommands: false` among them: Claude's default is `true`, so "none of" in 4.2 means the key is written `false`, never left out |
| `json-schema` | at most 64 KiB, valid JSON Schema | `--json-schema=` |
| `max-turns` | 1..1000 | `--max-turns=` |
| `max-budget-usd` | positive | `--max-budget-usd=` |
| `session` | `{new: uuid}`, `{resume: uuid, at?: uuid, drops-turn?: uuid}`, `{fork: uuid, at?: uuid}` | `--session-id=`, `--resume=`, `--fork-session`, `--resume-session-at=`, `--resume-drops-turn=` |
| `persist` | bool | `--no-session-persistence` when false |
| `partial` | bool | `--include-partial-messages` |

The allow grammar for `Bash` (deny rules are not held to it). An allow
`Bash(<arg>)` is refused unless all of these hold:

- Bare `Bash`, with no parentheses, is refused: it allows any command; so is
  an empty `<arg>` (`Bash()`, `Bash(:*)`).
- `<arg>` has no non-ASCII character and none of `` ` ``, `$`, `{`, `}`, `;`,
  `|`, `&`, `<`, `>`, `'`, `"`, `\`: the shell would read more than a word.
- A colon appears only as one trailing `:*`.
- The first word (split on whitespace, after that `:*` is removed) is no path
  (no `/`), has no `~`, and is made only of `A-Za-z0-9._+-`.
- The first word, lowercased, is not an interpreter or runner: no name
  starting `python`, `pypy`, `node`, `perl`, `ruby`, `php` or `lua` (versioned
  names such as `python3.12`, `nodejs`, `perl5.36.0`, `luajit`), and none of these, because each runs, wraps or schedules
  another command: `.`, `ash`, `at`, `awk`, `bash`, `batch`, `builtin`, `bun`, `bunx`, `busybox`, `byobu`, `capsh`, `chroot`, `chrt`, `command`, `coproc`, `corepack`, `crontab`, `csh`, `dash`, `deno`, `doas`, `dtach`, `elixir`, `enable`, `env`, `eval`, `exec`, `expect`, `fakeroot`, `fc`, `fish`, `flock`, `gawk`, `gdb`, `ionice`, `irb`, `julia`, `ksh`, `lldb`, `ltrace`, `lua`, `mawk`, `mksh`, `nawk`, `nice`, `node`, `nohup`, `npx`, `nsenter`, `numactl`, `osascript`, `parallel`, `perl`, `php`, `pipx`, `pkexec`, `pnpx`, `prlimit`, `pwsh`, `r`, `rbash`, `rscript`, `ruby`, `run0`, `runuser`, `screen`, `script`, `sem`, `setpriv`, `setsid`, `sg`, `sh`, `source`, `ssh`, `stdbuf`, `strace`, `su`, `sudo`, `systemd-run`, `taskset`, `tclsh`, `tcsh`, `time`, `timeout`, `tmux`, `toybox`, `trap`, `ts-node`, `tsx`, `unshare`, `uvx`, `valgrind`, `watch`, `xargs`, `yarnpkg`, `zellij`, `zsh`.
  This list is the rule; the list in `kernel/src/profile.rs` (`RUNNERS`) must
  equal it (a test reads this list). A list of this kind cannot be complete, so a word not on it
  is not thereby safe: the shell grant's sandbox (4.2) is the limit (14, Not
  protected). `find` is
  allowed only with no `*` and no `-exec`, `-execdir`, `-ok` or `-okdir`.
- A package runner (table) needs a second word from its row and no option
  word (starting `-`) after it, and the rule has no `*` or `:*` anywhere
  (fail-closed: an option or a forwarder can name a program to run).

| Runner | Second words allowed |
|---|---|
| `npm` | `install`, `i`, `ci`, `test`, `ls`, `list`, `audit`, `outdated` |
| `pnpm` | `install`, `add`, `test`, `list`, `ls`, `audit`, `outdated` |
| `yarn` | `install`, `add`, `test`, `list`, `audit`, `outdated` (not `ls`: yarn runs a script named `ls`) |
| `uv` | `pip`, `sync`, `lock`, `add`, `remove`, `tree`, `venv` |
| `devbox` | `install`, `add` |

The `skills` frontmatter rule, for each file of a skill named `SKILL.md` in
any case and any folder. Frontmatter starts with `---` and a newline at
byte 0 (leading white space or a byte order mark before `---` is refused). It
ends at a line `---`. Its keys are `name` and `description`, each once; an
indented line continues the key above it and must not contain `:`; any other line is refused. Every
character is printable ASCII (space to `~`). A description has at most
1,024 characters before escaping. Trim the value and each continuation
and count one space between them, including when the `description:` value
is empty before its first continuation. Each refusal names its reason.

### 4.2 Grants and tools

| Grant | Built-in tools | Required |
|---|---|---|
| Claude Code (unchecked), `claude-code` | `Read`, `Write`, `Edit`, `Glob`, `Grep`, `NotebookEdit`, `Skill`, `Task`, `TodoWrite` | a workspace |
| Claude Code with shell and web (unchecked), `claude-code-shell` | the above and `Bash`, `WebFetch`, `WebSearch` | a workspace; `sandbox.enabled: true`; writes only in the workspaces; loopback denied only while no allowlisted domain names or resolves to a loopback address (probe `V27`, 14); none of `excludedCommands`, `allowUnsandboxedCommands`, `allowUnixSockets`, `allowLocalBinding`; a network allowlist of plain domain names |

There are two grants (N1): `claude-code`, file tools in
confined folders, and `claude-code-shell`, shell and web inside Claude's
sandbox.

**The shell grant** (host 19.3; the unchecked provider is its client).
A profile names only `sandbox.enabled: true` and, optionally,
`sandbox.network.allowedDomains`: at most 64 plain domain names (1 to 253
bytes, no IP address, no leading or trailing dot, labels of 1 to 63
`A-Za-z0-9-` that neither start nor end with `-`; the host lowercases them).
Any other sandbox key is refused: the host's `--settings=` writes the rest
(`failIfUnavailable: true`, `network.strictAllowlist: true`,
`allowUnsandboxedCommands: false`, the reads outside the working folders
blocked). The same list confines in-process `WebFetch`: the host writes one
`permissions.allow` rule `WebFetch(domain:<d>)` per domain and no bare
`WebFetch` allow, and the run has no permission prompt tool, so a fetch of
any other host is denied (a redirect to another host returns its URL to
Claude, and the next fetch needs its own rule). `WebSearch` runs on
Anthropic's backend and reaches no host from the participant's machine. So a shell launch is refused with
`ask: true` or with an `allow` rule on `WebFetch`. The kernel refuses each of
these before any start and before any profile question (11), and the
unchecked provider starts a launch whose `tools` hold `Bash`, `WebFetch` or
`WebSearch` through `claude-code-shell.start` (10).

### 4.3 Protected paths

The host's `--settings=` denies `Edit`, `Write` and `NotebookEdit` on Claude
Code's own protected list and on `.git/**`, `.claude/**`, `.agents/**`,
`.codex/**`, `**/.aws/**`, `**/CLAUDE.md`, `**/AGENTS.md`, `.mcp.json`,
`.envrc`, `**/.github/workflows/**`, `build.rs`, `package.json`, `Makefile`
and `.husky/**`. No launch can remove them.

### 4.4 The run

- **Fixed arguments:** `-p --input-format=stream-json
  --output-format=stream-json --verbose --restricted --strict-mcp-config
  --system-prompt-snapshot=off` and the host's `--settings=`. Never
  `--safe-mode`, `--bare`, `--plugin-url`, `--worktree`, `--bg`, `--cloud`,
  `--remote-control`, `--chrome`, `--ide`, `--file`, `--betas`, `auto` or a
  bypass mode (`auto` stays out, N2).
- **Binary.** The one the participant picked in Settings, at or above the
  minimum version: the first that answers `initialize` with
  `hook_on_failure_supported` and has the protected-path symlink fixes
  (2.1.295 or later).
- **Process.** Its own process group; the pid is recorded in
  `<home>/runs/pids`.
- **Environment.** Only `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_*`, `TMPDIR`,
  `SHELL`, a fixed `PATH`, `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH`, and
  `CLAUDE_CODE_OAUTH_TOKEN` when the participant set it. The host never reads
  that token.
- **MCP.** `{"mcpServers":{"watane":{"type":"http","url":…,"headers":{"Authorization":"Bearer <token>"}}}}`
  written to a pipe that the child inherits as fd 3.

### 4.5 The control protocol

1. The host writes `initialize`. With `pre-tool-check` it holds
   `hooks.PreToolUse = [{matcher: "*", hookCallbackIds: [<id>], timeout:
   <timeout-s>, onFailure: "block"}]`.
2. With a callback, the answer must hold `hook_on_failure_supported: true`
   and not `hooks_applied: false`; otherwise the host kills the group and
   ends the stream `mismatch`. Once this step has passed, the host pushes the
   item `{"type":"initialized","workspace":"<id>"}` on the `claude-code.start` (and
   `claude-code-shell.start`) stream. The host starts the process only after
   the workspace consent is held (8), so `initialized` never comes before it;
   the checked provider relies on that (10).
3. The `system/init` line must match the launch in tools, MCP servers,
   agents, permission mode (`manual` reads `default`) and plugins (exactly
   `watane-run` and Claude Code's `cc-plugin-*`). Skills are not compared.
   A difference: kill, `mismatch {field}`.
4. Then each stdout line becomes an item:

| Line | Item |
|---|---|
| `control_request` `can_use_tool` | `{"type":"ask","id":<host id>,"tool_use_id":<the request's tool_use_id>,"tool":…,"input":…,"path":<absolute path>?,"expires-at":<ms>}` |
| `control_request` `hook_callback` (PreToolUse) | `{"type":"check","id":<host id>,"tool_use_id":<the request's tool_use_id>,"tool":…,"input":…,"path":<absolute path>?,"expires-at":<ms>}` |
| `control_cancel_request` | `{"type":"ask-resolved","id":…,"by":"cancelled"}` |
| an `answer` the host accepted, whoever called it | `{"type":"ask-resolved","id":…,"by":"answered","outcome":"allow"\|"deny"\|"none"}`: `outcome` is the answer the host sent to `claude`, `none` only for a check (step 5) |
| an ask the host denied at its `expires-at`, or a check it has not answered at its `expires-at` | `{"type":"ask-resolved","id":…,"by":"expired"}` (step 5) |
| a line whose top-level `type` is any watane item type that can share the stream: `ask`, `check`, `ask-resolved`, `initialized`, `wrapped`, `consent-pending`, and the checked provider's `verdict` and `checking` (10); a slice that adds an item type to any of these streams adds it here | never passed through: the host pushes `{"type":"wrapped","line":"<the line, as a JSON string>"}` instead |
| a line that is not valid UTF-8, not exactly one JSON object, or that has a duplicate key at the top level | the same `wrapped` item (a byte that is not UTF-8 becomes U+FFFD in `line`; the kernel keeps this `line` as it is; the `\xNN` form of 9.8 is only for bytes that reach the kernel without the host, as in its fixtures): the host decides on the parsed value, so the kernel and the host never read one line two ways |
| any other line, known or not | the line unchanged |

   **`path`** (host 19.3 step 4): an `ask` or `check` of `Read`,
   `Glob`, `Grep`, `Edit`, `Write` or `NotebookEdit` carries `"path"` after
   `input`: the tool's own path input (`file_path` for `Read`, `Edit`, `Write`;
   `path` for `Glob`, `Grep`; `notebook_path` for `NotebookEdit`), resolved by
   the host with its symlinks resolved, absolute. An absent input path means
   the working folder only for `Glob` and `Grep`; for the other four it gives
   no `path`, as does an input that holds another of those keys, a path the
   host cannot resolve, and one its rules refuse. `input` stays as `claude`
   sent it. The kernel keeps `path` on the ask entry (9.4) and computes a file
   key only from it (9.6); a `path` that is not a string is not kept.

   `expires-at` is on the host's clock: for an ask, the time the host pushed
   the item plus 10 minutes, the same instant at which it denies the ask
   (step 5); for a check, the push time plus the hook's `timeout-s`. A
   `control_request` whose `tool_use_id` is missing, not a string, or empty is
   not passed as an ask or check: the host answers it deny (ask) or `deny` (check) at once and pushes
   nothing for it. So no `claude` stdout line can pass as a host item. The
   host's `id` of an `ask` or `check` item is unique on its stream: it is never
   reused, also after its `ask-resolved`. The host builds each `ask`, `check`
   and `ask-resolved` item from its own parsed value and serializes it
   itself; it never copies bytes of a `claude` line into an item. An
   `expired` or `cancelled` item has no `outcome`.

5. Writes to stdin are only these:

| Operation | Written | Rule |
|---|---|---|
| `say` | a `user` message with the content | refused `slash-command` when the first text block starts with `/` after white space |
| `compact` | a `user` message `/compact` | – |
| `answer` to an ask | `control_response` `{behavior: allow, updatedInput}` or `{behavior: deny, message}` | `none` refused; `allow(none)` sends the original input; a changed input only for `AskUserQuestion` and `ExitPlanMode` |
| `answer` to a check | `{}` for `none`; `{hookSpecificOutput: {hookEventName: PreToolUse, permissionDecision: deny, permissionDecisionReason}}` for `deny` | `allow` refused |
| `interrupt` | `control_request` `interrupt` | – |

   After any answer, and when an ask expires (10 minutes from the push of
   the ask item, at its `expires-at`; deny), the host
   pushes `ask-resolved {id, by}`: `by` is `answered` (with the `outcome` it sent) for an answer,
   `expired` for the expiry and `cancelled` for a `control_cancel_request`
   (step 4). The host pushes no other `by`. A second answer is `unknown-ask`.
   The host closes checks too: at a check's `expires-at` (the push time plus
   `timeout-s`, step 4) it pushes `ask-resolved {by: expired}` for a check it
   has not answered and writes nothing to stdin for it (`claude`'s own hook
   timeout, `onFailure: block`, already blocks the tool); an `answer` to it
   after that is `unknown-ask`. Nothing
   else is ever written: no `apply_flag_settings`, `mcp_set_servers`,
   `set_permission_mode`, `updatedPermissions` or second `initialize`.
6. A turn is over when `claude` reports itself idle, not at the first
   `result`.

### 4.6 Folders

- **Run folder** `<home>/runs/<random>/`: the plugin folder `watane-run`.
  Deleted when the stream ends; all of `runs/` is deleted at open, after the
  recorded process groups are killed.
- **Scratch workspace** `<home>/scratch/<random>/`, named by the host, owned
  by the origin client; a mod sees its id. It asks no consent (8): no participant folder is in it.
  As host 19.3 "Folders" states it:
  - **Made by the launch.** `workspace: "scratch"` makes a new one when the
    start applies; its id is `scratch:<32 hex>`.
  - **Seen in `initialized`.** The host's `initialized` item names the
    launch's workspace, `{"type":"initialized","workspace":"<id>"}`. The
    kernel keeps the first one a session's provider stream gives in the
    record's `workspace` (9.3), written once (a later one with another id
    is an `unknown` entry).
  - **Its folder, from `system/init`.** The id is not a path. The workspace's
    own folder is the `cwd` of the stream's first `system/init` line: `claude`
    reports its process folder, which the host set to the workspace folder
    (host 19.3 "Folders"), as `getcwd` gives it (symlinks resolved, as the
    host resolves an item's `path`, 4.5 step 4). The kernel keeps it once in
    the record's `folder` (9.3) when it is a plain absolute folder. The
    first `system/init` decides, even one with no usable `cwd`; a line the
    kernel cannot read as one JSON object (not UTF-8, not JSON, a key twice:
    an `unknown` entry) may be an init however it is spelled, so before the
    first init it decides too, with no folder (fail closed: no file keys): the record's
    `init-seen` is then set, and a later `system/init` with another `cwd`
    changes nothing; neither writes an entry. This is the one place the
    kernel learns the folder (9.6, 14).
  - **Held across a resume.** A session whose record has a `workspace` launches
    with `workspace: "<that id>"`; before initialization it relaunches with the
    original picked folder, or with `scratch` for a scratch session.
  - **Lifetime.** It outlives its stream and the session's `delete`; the host
    deletes it with its owner mod (host 19.3).
- **Picked workspace:** `start-in-folder` takes an absolute path for a Claude profile.
  It refuses paths containing control characters with `refused [{field: "folder"}]`.
  The kernel passes it to the same provider as a scratch launch. The host
  resolves and validates it before asking (host 19.3, 19.7), and
  `initialized.workspace` is its canonical path. `list` returns the picked
  path for display, canonical once available. The requested path never grants
  file reach or a file-write scope key. Canonical, symlinks resolved. Refused: `/`, the home
  folder, the watane home and its ancestors, `~/.claude`, `~/.codex`,
  `~/.ssh`, `~/.aws`, `~/Library/Keychains`, the run and scratch trees;
  compared without case on a case-insensitive file system.

## 5. HTTPS and accounts (H3, H6)

Realises: AGT-F-23, AGT-F-24, AGT-F-25

The kernel calls `watane:host/accounts@0.2.0.send("openai", request)` with a
WASI HTTP request to `POST https://api.openai.com/v1/responses`, then awaits
the returned `sending.response` future and reads the response body stream.
Watane's working `host/tests/fixtures/src/accounts-v2/src/lib.rs` and
`host/tests/fixtures/mods/accounts-v2/wit/deps/` show the compatible guest
bindings and WASI HTTP dependencies for the kernel and checked provider.
The checked provider calls the same import with `"judge"` and a request to
its configured System One origin (10). The host supplies the account
credential, which never enters a mod, and enforces the account, origin,
method, header, size, consent and no-redirect checks of Watane host 19.4.
OpenAI account use first waits for the app's consent; judge account use
requires the participant's key entered for this provider and exact origin.
`progress` reports pending consent while that wait lasts. A refusal is the
host's typed `accounts.error` (2.1), not an empty response. The caller drops
or cancels both the response future and body stream when a turn stops. The
kernel decides retry and pause policy (9.5); the host makes no model retry.
The app keeps the ChatGPT plan tokens and judge key in its protected account
store; the host refreshes and injects them only for the corresponding bound
request. A preview with no app refuses account use unless the dev fixture
supplies the documented fake answer. The judge origin and key are shown and
removed in the app; removing a key ends dependent judge work.

## 6. Agent tools (H4)

Realises: AGT-F-26, AGT-F-27, AGT-F-55

`agent-tools.open(toolsets)` returns `opening`: a consent progress stream and
a future for one host-owned `toolset` resource. The drive task awaits the
future; a participant's answer can therefore be pending while the kernel
serves other calls. `toolset.describe()` is synchronous and checked by the
host. `toolset.call(key, tool, args)` is asynchronous: it awaits one call of
the tool's mod with that mod's own invoke budget. In Watane host 19.5 and
runtime 6.2, each call has a separate state-write and outbox allowance and
transaction. Calls of the same tool mod share its instance memory, handles
and stored-state quota; the host sets no guest fuel or wall-time limit per
call (runtime 6.3). On the OpenAI path the kernel calls
`toolset.open-session()` once for each kernel session, records the returned
`session-tools.identity()`, and makes that session's tool calls through
`session-tools.call`. It keeps both resources in instance memory for later
drives of that session. It never uses the identity for a grant, consent, or
call. A new host generation invalidates the resource; a changed identity on
reopen fails the drive rather than relabeling the recorded session. A dropped
drive drops its pending calls; the resources stay in the instance until the
session is deleted or the host restarts. The host checks origin-client consent and the toolset
scope on open and call; no handle string or MCP token enters kernel state.
The call key deduplicates a tool effect as host 19.5 defines. `parallel` and
`idempotent` come from the tool's annotation, default false; only the
idempotent kind may be reissued after restart under AGT-F-27. The kernel
limits simultaneous calls and records one result per tool call (9.5).
Manager functions are unavailable through a toolset by default.

## 7. Transactions, durability and timers

Realises: AGT-F-38, AGT-F-40

Watane 0.2.0 keeps a transaction per root task. A call's writes commit when
it returns its value; a long async turn calls `state.commit()` before its
first external effect and after each completed state transition. A nested
call, account send or tool call happens when awaited and is not rolled back
by a later failed commit. The kernel therefore stores an idempotency key and
a durable intent before each effect, and never retries a non-idempotent
effect after a conflict or restart. A `state-error.conflict` causes a bounded
read and retry of the state step; host refusal or cancellation fails closed.
Live events become visible only after the commit of their entries (2.3,
9.4). The host's writer keeps full durability for every commit (N4).
An awaited drive checks an open owner ask and OpenAI job-slot capacity at
50 ms intervals (2.3, 9.5). These cancellable waits neither retry nor
duplicate an external effect.

Timers are durable host imports: `after(id, delay-ms)` and `cancel(id)` return
typed results, and `timer-sink.fired` is async. They implement ask expiry,
usage-limit reset, turn deadlines and restart recovery, never a polling loop
for an ordinary turn. An id is at most 128 bytes, the host allows 256 live
ones, and a delay is at most 30 days. The kernel keeps at most one timer per
session for its earliest deadline, uses a 30-day intermediate firing for a
later deadline, and checks `firing-origin()` against its bound owner before
owner-scoped work (9.5). If the timer fails, the kernel records a named
limit or failure rather than leaving a turn running without a driver.

## 8. Consent (H6)

Realises: AGT-F-28, AGT-F-29, AGT-F-30, AGT-F-31, AGT-F-56

| Consent | Asked when | Kept for | Words |
|---|---|---|---|
| Workspace | a launch names a folder new for the origin client | as watane host 19.7 keeps it (watane Q38, open: whether the key also names the provider) | "Let {origin client} have agents work in {folder} ({profile}, through {provider})?" |
| Account | an `accounts.send("openai", request)` new for the origin client (the `judge` account asks none: entering its key is the consent, 5) | as watane host 19.7 keeps it (watane Q38, open: whether the key also names the provider) | "Let {origin client} use your ChatGPT plan?" |
| Toolset | `agent-tools.open` with a toolset new for the origin client | (origin client, toolset) | "Let {origin client}'s agents call: {functions}?" |
| Profile manager | the kernel's `manage.open` (9.10) through `agent-access.ask(manage)` (2.1), from its page | by the kernel, as `manage-lease` bound to that page connection, until the participant ends it in the app, the connection closes, or 30 minutes (9.10); the host keeps nothing | "Open {kernel}'s profile manager with the code {code}? Grant it only if your manager window shows {code}. It shows your agent profiles and which mods may use them. Each change asks you here." ({code}: the pairing code of 9.10) |
| Profile access | the kernel's `manage.allow` (9.10) through `agent-access.ask(allow)` (2.1), for a client and a version of a profile the client has no entry for | by the kernel, as a pinned entry of `access/<client>` (9.10); the host keeps nothing | "Let {client} start agents with {kernel}'s profile "{profile}"? It can: {reach}" ({client} and {kernel} the names watane shows for those mods, "the agent console" for `page`; {reach} as plain text, 9.10) |
| Profile change | the kernel's `manage.put-profile`, `adopt` or `delete-profile` (9.10) through `agent-access.ask(store)` or `ask(remove)` (2.1) | applied once by the kernel (9.10); the host keeps nothing | "Save {kernel}'s profile "{profile}"? It can: {reach}. Changed: {fields}" (or "New profile", "Adopted from an offer; watane does not say which mod offered it"); "Delete {kernel}'s profile "{profile}"?" |
| Skill change (W-SKILL-CONSENT, Watane v0.2.0-rc.2) | the kernel's `skill-manage.adopt-skill` or `delete-skill` (9.10) through distinct host `skill-store` or `skill-remove` questions (2.1), after the page manager shows the full record | applied once by the kernel after a bound granted item; the host keeps nothing | The app must name **skill** and the local skill name in its own save/delete words; for save it shows the kernel-built summary (local name, offered name, digest, byte count and no-source statement), at most 4 KiB, as untrusted plain text. The app never receives offered file bytes in the question |

- **Origin client:** the page's mod for a page call; the mod of the handle
  for an agent's call; for an item, job or timer, the origin of the call that
  opened it. The host carries it with the chain.
- Stored with the grants (host 4.4); shown and withdrawn in the manager like
  grants. A withdrawal ends dependent streams with `gone` and closes
  dependent handles (host 19.7).
- **Grant words:** "Can start Claude Code with your Claude account, to read
  and change files in folders you choose. Not checked by watane." and "Can
  start Claude Code with your Claude account and let it run programs and use
  the web, inside Claude's sandbox. Not checked by watane." The plan of every
  mod whose call links reach either grant adds "Uses Claude Code through
  {provider}."
- **While a consent waits,** a request's requester gets `consent-pending
  {what}` once (`what` as in `consent-refused {what}`, 12); the kernel shows
  it as the activity `consent {what}` (9.3).
- **Previews** refuse both grants and accounts.
- **Profile access** is not stored with the grants: the participant sees and
  withdraws it in the kernel's page (AGT-F-57), and only the participant's
  answer in the app writes it (9.10). The same holds for the profile
  manager's lease and for each profile change: the kernel's page proposes,
  only the app's answer authorizes (9.10, "The manager's authority").

## 9. The kernel (M2)

Realises: AGT-F-1, AGT-F-2, AGT-F-3, AGT-F-4, AGT-F-5, AGT-F-6, AGT-F-7, AGT-F-8, AGT-F-9, AGT-F-10, AGT-F-11, AGT-F-12, AGT-F-13, AGT-F-14, AGT-F-15, AGT-F-16, AGT-F-36, AGT-F-37, AGT-F-41, AGT-F-42, AGT-F-43, AGT-F-44, AGT-F-54, AGT-F-57, AGT-F-58, AGT-F-59, AGT-F-60

### 9.1 State

**0.2 allocation and resource boundary.** The native `Kernel::start_call`
and `say` allocate and validate only: they write the session, idempotency
key, transcript input and pending turn, and make no provider, account or
tool call. The native drive transition then reserves a slot and writes its
effect intent. The WASM wrapper commits it with `state.commit()` before
awaiting the provider/account/tool resource. It passes received bytes into
the existing adapter logic and commits each resulting entry before the
in-instance broadcaster sees it. Host `session`, `toolset`, response future,
body stream and attachment writer live only in reactor memory; the host-issued
reader generation and its session id are stored for a fresh presence check,
but confer no authority without a successful host write. No synthetic stream
id or deferred host effect is persisted. The durable record keeps
only session/turn number, keys, pending intent, transcript and deadlines.
In M2 the attachment side checks committed state every 50 ms and uses the host reader stream to notice drop and bound each write.
It may also keep the provider's opaque `started.session` string with the
host boot generation for adapter routing. That string is neither a WIT
resource handle nor authority: it is invalid after a restart, is cleared by
generation reconciliation, and every provider call still checks the pinned
kernel caller. The provider alone keeps the host session resource in memory.
If the provider instance is recreated within the same host generation, an
old token returns `gone` or `unknown-session`. The kernel clears that token,
ends its active turn with a named provider loss, and follows the recorded
resume rule before any new work; it never treats the token as proof that a
resource still lives.
After a restart the native reconciliation reads that intent and the host
generation, and applies the idempotent retry rule of 7 and 9.5.


The kernel's state (host 7: key-value, 4 MiB per value, no prefix scan):

| Key | Value |
|---|---|
| `profile/<name>` | a profile (9.2) |
| `access/<identity>` | a JSON array of pinned entries `{"profile", "digest", "rev", "skills"?: [{"name", "digest", "rev"}]}`, at most 64; `skills` is the adopted-reference snapshot of 9.2 (absent means none), written only as 9.10 says; a name is allowed only while its entry holds: its digest and `rev` are the stored profile's, every pinned skill adoption revision and digest still matches, and neither the profile nor an adopted skill is stale or gone (9.10), and any other value, an array of names included, is unreadable. The rest of this cell names an entry's profile as "the profile names". `<identity>` is the caller's identity as `caller.identity()` gives it (2.1). An absent or unreadable value (not a JSON array of pinned entries, 9.10) allows none: fail closed, with one exception, the console's first run: for the identity `page` only, an absent `access/page` allows the built-in profile `scratch` and nothing else (an unreadable one still allows none). `profile/scratch` absent reads as the built-in `{"backend":"claude","partial":true,"ask":true}`: Claude's default model, no built-in tools, mode `manual` with its asks sent to the owner (`ask: true`, 4.1: without it the host denies every `can_use_tool` at once and pushes no ask, host 19.3), no allow rule, in a scratch workspace by default (4.6), which is less than any profile the participant can make: with no built-in tool and no `agent-handle`, `claude` has no tool to ask about, and every allow is the owner's own answer to one call. The first-run allowance covers only that built-in: a stored `profile/scratch` is a profile like any other and needs `access/page` to list it, and a stored `access/page` replaces the allowance `start` and `check` (2.3) check it before they read `profile/<name>` and refuse a name not listed with one refusal `{field: "profile"}` and one reason, whether or not the profile exists, so a client learns nothing about profiles it is not allowed to use (a listed name with no profile is refused `{field: "profile", reason: "no such profile"}`; `check` takes the profile by name, and an OpenAI profile without a model is refused `{field: "model"}`). `profiles()` lists the names the caller may use in this key's order, at most 64, each with the `backend` (default `claude`) and `model` of its stored profile, a name with no stored profile left out; it reads this key and at most 64 `profile/` keys, and for `page` with no `access/page` it lists the built-in `scratch`. A child session's profile needs no separate entry (9.7). Each call that gives a session more work reads it again (9.7, "Revoking") |
| `adopted/<local skill name>` | the exact approved `SKILL.md` UTF-8 bytes; the source-free offer name, digest and adoption revision are in the `adopted-skills` index (9.2, 9.10). Profile and skill names are separate key namespaces and may coincide. No client can write it |
| `adopted-skills` | ordered index of at most 64 `{name, digest, rev, bytes, offer, stale, gone, uses}` rows; `uses` is at most 256 stored profile names referencing this local skill, refreshed for display by scanning stored profiles (9.10), never used as deletion authority. At most 64 rows × 256 names fit within the 4 MiB value limit. Standing changes rewrite this bounded index, never the 1 MiB adopted content. `skill-manage.adopted-skills` pages its metadata without a prefix scan |
| `profiles` | the profile manager's index (9.10): a JSON array of at most 256 `{name, digest, rev, bytes, offer?: {name, digest}, stale?, gone?}` of at most 448 bytes each, in the order stored; `digest` and `bytes` are the stored profile's, `rev` the count of granted `store` answers for the name; written only by the answer to a `store` or `remove` question and by `manage.offers` (the stale and gone flags) |
| `clients` | the identities the participant may allow (9.10): a JSON array of at most 64, in the order of their first `profiles` or `check` call; `page` and `agent:` identities never in it |
| `access-ask/<question>` | durable proposal metadata `{kind, client?, profile?, digest?, rev?, text?, local?, offer?, offer-digest?, base-digest?, skill-bytes?, skill-pins?}` keyed by a kernel question id; skill adoption stores the exact approved skill record in `skill-bytes`, deletion its local name and base digest, and allow its proposed skill pins (9.10); no WIT stream resource is persisted. An in-instance worker holds the direct `agent-access.ask` stream. Delete on answer, cancellation, lease loss or restart (9.10) |
| `access-asks` | bounded ids of pending question intents, not stream ids; at most 2 beside the manager question and lease (9.10) |
| `access-fields/<identity>/<profile>` | the field digests of the version an entry of `access/<identity>` allows (9.10, "Field digests"): at most 32 `{field: digest}`, written and deleted with that entry |
| `manage-ask`, `manage-lease` | `{question, connection}` metadata. The direct host question stream is in reactor memory only; the lease is written only on its granted item and cleared on stream close, page connection close or restart (9.10) |
| `withdrawing` | `[{client, profiles: [{name, below}]}]`: the withdrawals whose running turns the kernel still ends, `below` the session-id cutoff (9.10, "Withdrawing"), at most 65 clients of at most 256 names; with it the kernel's own timer `withdraw`; while an item is here, the sessions below its cutoff and their children take no new work |
| `key/<owner>/<key>` | `<owner>` is written percent-encoded as one path segment (`%` to `%25`, then `/` to `%2F`), because identities contain `/` (2.1) and the raw form is not one key per (owner, key). The value is `{call, owner, session?, value}`: `call` is `start`, `say` or `answer`; `session` the session a `say` or `answer` acted on; `value` the result returned. The result of the first call with that key that changed something; kept after a delete. A call that fails and changes nothing (any error of 2.3: `busy`, `queue-full`, `quota`, `too-large`, `refused`, `paused`, ...) is not kept, so a retry with the same key can succeed. The same key with another call kind, owner or session is refused, one refusal `{field: "key"}`; a kept result is never overwritten |
| `session/<id>` | the session record (9.3) |
| `page-origin` | the installed mod identity reported by the reserved page-origin timer (9.5); absent until the host supplies it |
| `next-id` | the decimal number of the next session id `s<n>` (the WASM wrapper's `new_id`): one write per new id; absent reads as 1 |
| `owner/<owner>/<n>` | page n of the owner's session ids, a JSON array of at most 256; `<owner>` percent-encoded as in `key/` above. `start` adds the id to the first page with room (by the page counts of `quota/<owner>`), opening page `pages.len()` when none has room; the record's `owner-page` names its page, so `delete` reads only that page; an emptied page is deleted and its count stays 0. `list` reads the pages in order. The per-owner session cap (9.3 Quota, default 64) bounds the pages: one page by default |
| `queue/<id>` | `{next, inputs: [{n, input}]}`: the session's queued inputs (9.3), apart from the record; `input` is the input JSON as a string, `next` the number the next input takes. An emptied queue keeps `next`, so a number is never used twice in one session |
| `entries/<id>/<n>` | chunk n of the transcript: at most 256 entries and at most 64 KiB, or exactly one entry when that entry is over 64 KiB (an entry is at most 256 KiB, 9.4); an append that would take the last chunk past 64 KiB starts a new chunk, so an append rewrites at most 64 KiB plus the entry and earlier chunks are never rewritten; the session record's `chunks` lists the first index of each, so a read starts at the right chunk without reading the ones before |
| `wire/<id>/<n>` | chunk n of the OpenAI wire history; the loop state's `wire-chunks` (in `loop/<id>`) lists the first wire index of each, so a request finds the chunk holding `active` (9.5) and reads none before it |
| `loop/<id>` | the OpenAI loop state (9.5), with `active`, `wire-chunks` and the rendered skill listing |
| `skills/<id>/<name>` | for OpenAI, the exact `SKILL.md` bytes read for an allowed skill call (11), written at root start or child admission and charged to the session. Claude does not write this key: each launch re-resolves its profile's live adoption under the session's pins (9.7) |
| `skill-revisions/<id>` | for OpenAI, validated skill names followed by NUL and 32 raw SHA-256 bytes of each saved `SKILL.md`, repeated; malformed records read as empty (11). Adopted `{name,digest,rev}` pins live in the session record's `skill-pins` and in `access/<identity>.skills` for both backends (9.2, 9.7) |
| `quota/<owner>` | `{bytes, sessions, pages}`: the owner's bytes and stored session count (including finished role sessions until owner deletion), the bytes counting every key the owner causes (9.3, Quota), and `pages` the entry count of each `owner/<owner>/<n>` page; later its live session timers (9.3) and its slot counts per kind (9.5), the slot counts tagged with the generation of `slots` (9.3): counts of an older boot read as zero, so the restart pass need not find every owner. Absent reads as all zero |
| `quota` | `{bytes, sessions}`: the kernel-wide account, bytes and sessions of all owners (9.3); absent reads as zero |
| `adapter/<session>` | the Claude adapter's durable parse state for the session (9.8), including the boot-scoped provider cursor; reset when its provider routing token is invalidated; counted in the session's `bytes` |
| `live/<id>/check` | a checked provider's current display-only `{"boot", "turn", "on"}` for a pending judge check, with `on` at most 256 bytes; the direct-attach snapshot reads it only for the current boot and active drive turn. It is not a transcript entry, is charged to the owner and account but not the session record's `bytes` (9.3), and is deleted on verdict, provider end, restart or session deletion. Parallel checks share this key: the first verdict clears the display activity even if another check remains pending, as the live push does (R1.2) |
| `active/<n>`, n 0..3 | A1: page n of the sessions whose turn is `running`, `waiting` or `paused`, each entry the pair `[id, boot]` (not an object, so that 256 entries with 64-byte ids fit the 24 KiB page; `boot`: the generation of the session's last restart step, or of the call that added it). At most 256 entries per page, so at most 1 024 listed sessions; a page is at most 24 KiB (a session id is at most 64 bytes, 9.3). The record's `active-page` names the page that holds the session while it is listed. Kept by every turn change that enters or leaves the index (9.3, A2); it is what the restart pass reads in place of a prefix scan |
| `slots` | `{provider, request, job: counts; timers; boot; active: four page counts; restart: pass cursor}`: bounded live drive and host-operation reservations, live session timers, host generation and active index. Counts tagged with an older boot read as zero; attachment writers and resources are not stored (9.3, 9.5) |
| `slots/wait/<n>` | `{session, boot}`: a session waiting for a slot, with the generation of the call that queued it; an entry of an older boot is skipped (9.5) |

### 9.2 Profiles and overlays

A profile holds the launch fields of 4.1 that are not chosen per session
(`workspace`, `extra-workspaces`, `agent-handle` and `session` are; `profile`
is the kernel's, its own name), plus
`backend` (`claude` or `openai`), `toolsets`, `delegates` (profile names),
`max-tool-errors`, `max-tokens`, `ask-expiry` and `subagent-limits`.
The kernel accepts `delegates` and `subagent-limits` only on OpenAI profiles.
`subagent-limits` (it limits OpenAI child sessions, not Claude subagents, 9.7) is an object with optional `live` (1..20, default 4)
and `depth` (only 1, the default). Depth counts edges from the root. Other
values and unknown keys are refused by field. Neither field can be set
by an overlay.

**Skill record (AGT-F-2).** A profile's existing inline `skills` element is
`{name, files}` as in 4.1: `files` maps relative paths to UTF-8 text. An
adopted reference is instead exactly `{"adopted":"<local name>"}` in that
same array; it supplies neither text nor an alias at session start. The
local name and every effective skill name use `[a-z0-9-]{1,64}`; duplicate
effective names are refused on `skills[i].name`. A missing, stale, gone or
unreadable adoption is refused on `skills[i].adopted` before any launch or
model request. Compilation resolves each reference to the stored approved
skill record, then applies the overlay and 11. An overlay's `skills+` accepts
inline elements only; `{"adopted":...}` is refused on `skills+[i].adopted`: the client cannot select a
new instruction source that the profile did not name. The effective profile has at most 1 MiB of skill path and content bytes
across inline and resolved adopted records, as the 4.1 launch bound requires.
Every Claude and OpenAI root session pins each adopted name, revision and digest in its record; a child checks its root's pins and can use only the root's approved subset (9.7). OpenAI saves the exact `SKILL.md` bytes at root start or child admission; Claude re-resolves approved bytes under the root's pins at each launch. An inline skill has no
offer or adoption state. A profile store refuses `skills[i].adopted` when the local adoption is absent, stale, gone or unreadable; an offered profile containing an adopted reference is discarded at collect so an offering mod cannot select a participant's local adoption.

An offered skill is `{name, description, files}`. Its offer name is the
future effective skill name and is independent of the local name under which
the participant stores it. The description is printable ASCII after 4.1 frontmatter folding, at most 256 UTF-8 bytes. For
the portable offered form, `files` contains exactly one `{path:"SKILL.md",
content:<UTF-8 text>}`. The path has precisely that case; no empty, absolute,
dot or nested path, duplicate path or extra file is accepted. `content` is
nonempty and at most 1 MiB in UTF-8 bytes. It starts at byte zero with the
strict 4.1 frontmatter, whose `name` equals the offer name and whose
`description` after folding equals the offered description; both keys are
required. The kernel applies the same 4.1 frontmatter and 11 validation at
collect and at compilation. This single-file form runs on Claude and OpenAI;
a profile's inline multi-file skill remains Claude-only under 11. A bad
record is discarded at collect or refused by field at profile check, never
silently shortened or normalized.

The skill offer digest is lowercase hex SHA-256 of UTF-8 bytes of the RFC 8785
canonical JSON object `{"name":name,"description":description,"files":
[{"path":"SKILL.md","content":content}]}`. JSON string values preserve their
exact Unicode scalar sequence; no newline or Unicode normalization is done.
This covers every byte the participant sees and every byte the session gets.
The adopted index and content key together store the digest and exact accepted fields, not just a
pointer to the current collect. For OpenAI, `skill-revisions/<id>` additionally holds the
SHA-256 of the saved `SKILL.md` bytes, as 11 already does. The offer digest is
for adoption and stale detection; the file digest is for an OpenAI tool snapshot.

Those four per-session fields are refused in a profile (`refused`, the field
named). `ask-expiry` is in seconds, a whole number from 0 up; Claude accepts
only 600 (11). `max-tool-errors` is 1..4294967295, `max-tokens` a whole number
from 1 up.

An overlay holds exactly these keys:

| Key | Effect |
|---|---|
| `system-prompt-append` | text added after the profile's prompt |
| `skills+` | skills added; one named like an existing skill is refused |
| `tools-` | tools removed, also from each subagent's `tools` |
| `deny+` | deny rules added |
| `max-turns` (1..1000), `max-tool-errors` (1..4294967295), `max-tokens`, `max-budget-usd`, `subagent-depth` (0..3; the profile's value defaults to 1) | each only lowered: a higher value is refused, naming the profile's value; where the profile sets none, the overlay's value stands |

Every other key is refused as `overlay.<key>`. The widening keys are refused
by name: `tools` and `tools+` (adds tools), `allow` and `allow+` (adds allow
rules), `workspace`, `extra-workspaces` and `workspaces+` (adds workspaces),
`subagents` and `subagents+` (adds subagent profiles), `mode` (changes the
permission mode), `system-prompt` (replaces the instructions); any other key
is "not an overlay field".

No profile field reads workspace instructions (`AGENTS.md`, `CLAUDE.md`)
(N7); an opt-in profile field is later
(`FUNCTIONAL.md` section 5).

Compilation: profile, then adopted offers it names, then the overlay; then the
refuse table (11) for the backend and model (a Claude profile without `model` is checked with the model `"default"`, `claude`'s default model, and launches with no `--model=`; an OpenAI profile without `model` is refused `{field: "model"}`, since OpenAI has no default model to check `effort` and `json-schema` against). Every refusal is returned at
once; `check` runs only this step.

### 9.3 Sessions

A start allocates a session with turn number 1 and a pending first input.
Each accepted later input increments the per-session turn number when its
turn begins. The owner calls `drive` to run a pending turn; only one
in-instance controller may own it. Its cancellation token is shared with
`interrupt`, `cancel`, profile withdrawal and the deadline timer. A second
drive is `busy`. Dropping the owner drive call signals `caller.on-cancel`;
the controller ends that turn and writes one `idle {interrupted}` state.
These state transitions are committed before their corresponding live
notifications. There is no timer poll or provider start in `start_call`.
Before a drive exists, the visible state and first turn entry are
`idle {awaiting-drive}`. The drive atomically takes that input and commits
`running` before its first effect. A dropped drive consumes that input and
commits `idle {interrupted}`; a repeated `drive` cannot rerun it. The owner
may send a new input for a new numbered turn.
The M2 attachment writer checks for committed updates every 50 ms; its host reader stream bounds delivery and does not change who owns the drive.
For `interrupt` of an active Claude drive, the 0.2 wrapper validates the owner and any replacement,
then writes 4.5's `control_request interrupt` to that turn's live provider resource before it
commits `idle {interrupted}`. A resumed turn uses its new provider routing id, not the earlier
resource or the Claude session UUID. The drive keeps its event reader while that write is in
flight and does not send a second interrupt in cleanup. A failed or unacknowledged
write is bounded within the 2 s Stop budget of 17; a timed-out write continues
as a detached task. Stop still commits
`idle {interrupted}` and closes the turn (AGT-F-60).


Session record: `id` (made by the kernel, at most 64 bytes), `owner`, `key`, `profile`, `profile-digest` (the digest of the profile version `start` checked, 9.10; absent for the built-in `scratch`), `skill-pins` (sorted `{name,digest,rev}` pins for every referenced adoption, empty if none), `backend`, `tool-identity?` (exact host-issued identity for this session's tool calls, kept through restart; never used for authority), `title`,
`workspace`, `requested-folder` (the launch path of a picked folder, for display and retry before initialization), `folder` (the workspace's own folder: the `cwd` of the first provider `system/init`, kept once when it is a plain absolute folder, 4.6; absent before it), `init-seen` (true once the first `system/init` was read: only that one sets `folder`), `claude-uuid`, `parent?`, `task-call?` (on a child: the root's `task` call id while its delegated first turn is outstanding, 9.7), `children`, `turn`,
`boot` (the generation of the session's last restart step, or of its creation; "Restart" below), `owner-page` (the `owner/<owner>/<n>` page that lists it, 9.1), `bytes` (the bytes of the session's keys other than its record, 9.3 Quota, so `delete` frees them without reading them), `active-page` (the `active/` page that lists the session, absent when it is not listed; 9.1),
`allows`
(session allows `{id, tool, key}`, 9.6), `owed-idles` (the `idle` lines `claude` still owes for turns `interrupt` ended, below; absent when 0), `pending-answers` (Claude asks the kernel answered itself that the host has not yet closed: `{ask id: {i, toolCallId, kind, outcome, by, for?, reason?, input?}}`, the pending answers of 9.8 rule 4; `toolCallId` is the ask's call, kept so a later ask on the call is compared without reading every ask (9.8); `input` is the changed input an `allow` carried (2.3), shown in the decision entry and not counted in the 1 KiB; `i` and `kind` are the ask entry's index and its `ask` or `check`, so the decision entry can repeat the ask, and follow the kind rules of 9.8 rule 4, after a restart without the adapter; kept in the record so they survive a restart, charged as control records, 9.3),
`chunks` (the first index of each entry chunk, 9.1), `provider-session?` (the opaque provider routing token with its boot, invalid when that provider resource is gone), `deadlines` (each `{what, at}`, at most 64; below), `open` (the open asks and checks, each `{id, kind, i, expires-at?}`: the ask id, `kind` `ask` or `check`, the index `i` of its ask entry (9.4), and that entry's `expires-at` when it has one; an open ask leaves `open` when it is decided or closed. A decision entry can repeat its ask (9.4) after the adapter's memory is gone (a restart), and `waiting.expires-at`, the earliest open ask's, is recomputed without reading entries), `next-index`, `created`, `updated`. The queue is not in the record: it lives
in `queue/<id>` (9.1), at most 32 inputs, each numbered from 1 per session.

**Sizes.** Every input (`start`, `say`, an `interrupt` replacement) is at
most 256 KiB serialized, else `too-large(262144)`. The queue holds at most 32
inputs and 2 MiB in all, counted in stored bytes: each input as the JSON string the queue stores (escapes included, without its quotes); past either, `queue-full`. So `queue/<id>`, the `queue` push and
`queued` carry at most 2 MiB of inputs, under the 4 MiB item (3). The record is at most 512 KiB; its variable fields:

| Field | Cap | Past it |
|---|---|---|
| `key` (a client key, also in `key/<owner>/<key>`) | 256 bytes | `too-large(256)` |
| `title` | 256 bytes | `rename` refuses `too-large(256)` |
| `requested-folder` | 4096 bytes | `start-in-folder` refuses `too-large(4096)` |
| `children` | live delegation only, at most 20 child ids (the originating `toolCallId` is the child's `task-call`, and the root's open call is `child {session}` in its loop state, 9.5), charged to the record byte cap; a finished child leaves the list, its id stays in the parent's transcript (9.7) | – |
| `allows` | at most 64 session allows and 64 KiB in all, each at most 1 KiB (its tool and key) | an answer `for: session` is refused `too-large(65536)`; the ask stays open |
| `chunks` | 16 384 chunk starts, 8 bytes each (u64), so 128 KiB of the 512 KiB record | the session is at its quota: the turn ends `stopped {limit: quota}` and new input is refused `quota` |
| `overlay` | the overlay `start` was given, kept when it narrows anything, so a later launch (a new provider resource after idle release, provider loss or restart) narrows as the first did (4.1, 9.2). A later launch is compiled and checked as `start` is (9.2 compilation and the refuse table, `check(profile, kept overlay)`): any refusal refuses the call that needed it (`say`, `interrupt` with a replacement) `refused(<the refusals>)`, and it writes nothing and starts no drive | the record's 512 KiB: `start` is refused `too-large` |
| `deadlines` | 64 | – (an open ask past the 61st is denied `timers`, below) |
| `open` | one per open ask or check, with `{id, kind, i, toolCallId, expires-at?}`. An ask with a kernel deadline (the OpenAI loop's, `ask-expiry`) is bounded by `deadlines` (a 62nd is denied `timers`); a Claude ask or check takes no kernel deadline. At most 64 open asks and checks, the pending answers counted in (`open` + `pending-answers` <= 64); past it the ask is denied at once, `by: kernel`, reason `busy`, its ask and decision entries written in that call and a `Request::Answer` deny sent, so `cancel`, R4 and `ended` write at most 64 decisions in one call | – |
| `pending-answers` | 64 (one per Claude ask the kernel answered that the host has not closed), each at most 1 KiB without `input` (the decision's input is bounded by the record's 512 KiB: a pending allow that would push the record past 512 KiB is refused `too-large(524288)` and writes nothing) | the kernel sends no further answer to a Claude ask of the session until one closes: the owner's `answer` is refused `busy` (2.3), and a session allow or the "no owner attachment" deny leaves the ask open for the host to close at its `expires-at` (4.5) |

| Turn state | Meaning |
|---|---|
| `running {activity?}` | a turn is under way; `activity` while it lasts: `checking {on}` (the checked provider asks its judge, 10), `compacting`, `consent {what}` (a request waits for the participant in the app, 8). The activity is live only: pushed as a `turn` update and kept out of the record and entries. Pending consent is committed as a turn update before the attachment broadcaster receives it. `initialized` clears it |
| `waiting {asks}` | an ask is open |
| `paused {until}` | a usage limit, or retries ran out; the `resume` deadline resumes it (below) |
| `idle {stop}` | `completed`, `interrupted`, `stopped {limit}` (names the limit; `stopped {limit: busy}` when an OpenAI turn's later request finds no request slot, 9.5 Slots), `failed {error}` (`failed {timers}` when a retry finds no timer slot, below) |
| `unknown` | written by the restart step ("Restart", R4) for a Claude session that was `running` or `waiting` when watane stopped, and by nothing else; it ends with the next `say` (R5), which resumes the Claude session |
| `resume-lost` | `claude` refused a resume; the next `say` starts a new Claude session seeded with a summary |

The turn state is this JSON, one line per state:

```json
{"state":"running","since":1763600000000,"activity":{"kind":"checking","on":"<ask id>"}}
{"state":"running","since":1763600000000,"activity":{"kind":"compacting"}}
{"state":"running","since":1763600000000,"activity":{"kind":"consent","what":"<text>"}}
{"state":"waiting","asks":["<ask id>"],"expires-at":1763600060000}
{"state":"paused","until":1763603600000}
{"state":"idle","stop":{"kind":"completed"},"seconds":12,"tools":3,"tokens":5400}
{"state":"idle","stop":{"kind":"stopped","limit":"<limit>"}}
{"state":"idle","stop":{"kind":"failed","error":"<error>"}}
{"state":"unknown"}
{"state":"resume-lost"}
```

`activity` is optional and live only; `checking` has `on` the ask id, or
`"input"` for a check of the input. The direct-attach snapshot reads a pending
`checking` from the owner-charged `live/<id>/check` key only while its boot and
drive turn match; a consent activity takes precedence. The display key is
outside the session record and transcript. `asks` and `expires-at` of `waiting` count asks
(`kind: "ask"`) only, not checks; `expires-at` is the earliest open ask's. `until` of `paused` is absent for a pause with no time. `stop.kind`
`interrupted` has the footer “Stopped after N s (interrupted) · M tools”; `completed`
has “Completed in N s · M tools”. `seconds`, `tools` and `tokens` are the turn's
wall time, tool calls and tokens, for the footer of 18.3; each is optional.
The body of a `turn` entry (9.4) and the `state` of a `turn` item (9.4, "The
wire") are this JSON; the entry has no `activity`.

- `start` and `say` and `answer` check `key/<owner>/<key>` first: the key kept for another call kind, owner or session is refused, one refusal `{field: "key"}`, and a kept result is never overwritten (9.1).
- An input whose first text block starts with `/` after white space (4.5's rule and its white space, host 19.3) is refused at `start`, `say` and an `interrupt` replacement, one refusal `{field: "input", reason: "slash-command"}`, before any write: the host would refuse the write to `claude` after the call committed, and the turn would never end (case 11).
- `say` while `running` or `waiting` queues; `queue-full` past 32 inputs or 2 MiB. On `paused` with no `until`, `say` resumes (starts the turn); on a timed pause it queues. `say` reads `access/` again, whether it starts a turn or queues (9.7, "Revoking"). `queued`
  lists the queue; `unqueue` removes one input not yet taken, and refuses
  (`unknown-input`) one that is gone. Each change pushes `{"type":"queue",
  "inputs":[…]}` under `_meta.watane`.
- `interrupt` signals the in-instance drive controller, interrupts the
  provider resource when present, closes open asks with their recorded
  decisions, and commits `idle {interrupted}` once. A driven role turn’s
  key settles as the typed `failed {interrupted}` result before a
  replacement starts; cancel before `drive_begin` leaves the key pending.
  A replacement is a new pending numbered turn; the owner starts it with `drive`. A late provider
  event for the ended turn is discarded by turn number and boot-scoped
  routing token. `cancel` also cancels children and drops their queued inputs; the session's own pending input queue stays for `unqueue` or `delete`.
  `delete` removes the record, entries, queue and wire history but keeps
  idempotency keys; it signals the controller before freeing state. A failed
  delete has no effect. If a provider event pipe closes while the turn is
  active, the controller closes open asks and commits one
  `idle {failed {error: provider-ended}}` turn. A final provider item names
  its cause, including `consent-refused`; without one, the kernel names
  `unreadable` as provider loss (2.2, 12). A checked-provider host `say`
  error's terminal cause is `failed`, with its `say:` detail, unless the host
  reports `Gone` (cause `gone`) or a consent refusal (cause
  `consent-refused`) (10). A stale
  provider routing token returns `gone` or `unknown-session`, is cleared, and follows the
  same named provider-loss path even within one host generation (2.2).
- **Deadlines and the session timer.** The kernel holds one host timer per
  session, `s/<session id>` (7), due at the session's earliest deadline. A
  deadline is `{what, at}`, `what` one of `ask <ask id>` (9.6, `ask-expiry`),
  `retry` and `resume` (9.5), `idle` (legacy provider-stream release), or
  `turn-deadline` (9.5, the active owner drive); at most 64. Admission
  reserves room for the active turn deadline alongside other deadlines;
  an ask that would exceed 64 is denied `timers`. When the timer fires, the kernel handles every due
  deadline and sets the timer for the next one, or cancels it; a session
  whose deadlines are all gone frees its timer. OpenAI firings are subject
  to the owner check in 9.5. Live session timers are at
  most 240 kernel-wide (the host allows 256 per mod, 7; 16 are kept for the
  kernel's own use); the count is in `slots` (9.1) beside live drive and operation reservations
  and, unlike older-boot reservations, is not reset at a restart: timers are kept across restarts (7), so the count stays true without a scan. One owner holds at most 120 of the 240 (half, as the slots of 9.5); a child session counts against its root's owner (as 9.5). At either cap, `drive_begin` refuses `busy` before consuming queued input; the other deadline-specific outcomes below still apply.
  A session that needs a timer at the cap (and at the host's `too-many`, if it
  ever comes) gets, by deadline: an ask, denied at once, reason `timers`; a
  retry, the turn ends `idle {failed {timers}}`; a usage limit, `paused` with
  no time (the next `say` resumes it, as after retries ran out); an idle
  release, the provider resource released at once. Nothing waits for a timer
  slot. The checked provider's judge timers (10) are the provider's own 256,
  for at most 8 sessions' streams: unchanged. The `idle`
  deadline (`now` + 10 minutes) is set when a Claude turn moves into `idle`
  while the session holds a live provider resource (not by `cancel`, which
  releases at once, nor by an end that starts the next queued input), and
  any call that starts a turn removes it. The timer and the counts
  (`slots.timers`, `quota/<owner>` `timers`) follow the record: a session
  holds a counted timer while its `deadlines` is not empty. A firing with
  no due deadline changes nothing but the timer: it sets it again for the
  earliest deadline (a deadline over 30 days ahead, 7). A session firing cannot fail, as the restart
  firing (R2): one whose restart step (R6) fails still sets the timer again (for the earliest
  deadline in the future, else after the idle delay) and charges what the step wrote, and a firing
  charges what it wrote past the reserve too; the next call on the session does its step.
- **Quota.** An owner's bytes (`quota/<owner>`) count every key the owner
  causes: session records, `queue/`, entries, wire chunks, loop state, skill snapshots,
  `adapter/` and its kept `key/<owner>/<key>` results (kept after a
  delete, so they stay charged). The kernel also keeps one account for all
  owners in `quota` (9.1): bytes and sessions. The kernel's state is at most
  256 MiB (host 7); 32 MiB of it is reserved for control records (session
  records, turn states, `slots`, `quota`, `adapter/` and the entries
  that record a stop), so owners together hold at most 224 MiB of the rest. The reserve is headroom, not a second account: every write is still charged to the owner that causes it, and the 224 MiB account counts them all; the reserve only lets the writes named next go on past it.
  Past the kernel's 224 MiB account (or an owner's quota) only these writes go on, into the reserve: the entry and turn state that record a stop, ask decisions (including denials by expiry), adapter cursor cleanup, slot and timer counts, and every `delete`. `rename`, a session allow (`for: session`) and new input are refused `quota`; so is everything else past the account.
  Past an owner's 64 sessions or 64 MiB (kernel settings by default; the owner's session ids live on as many `owner/<owner>/<n>` pages as the cap needs, 9.1), or past
  the kernel's 224 MiB: new sessions and inputs are refused `quota`, and a
  running turn ends `stopped {limit: quota}`, written from the reserve. Only a
  `delete` frees bytes (kept keys stay). A `role-turn` refused at the owner's stored-session cap returns `unavailable` with leading `session-limit` (12). Byte and account quota refusals remain `unavailable` without that code. The 64 MiB per owner stays a kernel
  setting; with the 224 MiB account it can be set higher without one owner
  taking the reserve.
  - *Bytes.* A key costs its name's bytes plus its value's. Charged to the
    owner of the session a call acts on (the caller for `start`): `session/`,
    `queue/`, `entries/`, `wire/`, `loop/`, `skills/`, `skill-revisions/` and `adapter/` of its sessions,
    its `key/<owner>/` results and its `owner/<owner>/` pages. Not charged
    (the kernel's own): `slots`, `slots/wait/`, `active/`, `quota`,
    `quota/<owner>`, `profile/`, `access/`, `adopted/`. A call adds the change
    in bytes of each charged key it writes or deletes to `quota/<owner>` and
    `quota`, and that of a session key other than the record to the record's
    `bytes`; `live/<id>/check` is charged to the owner and account only, and
    clearing that display key returns its charge. During an upgrade, a pending check can be refunded twice; the display key is temporary and the account charge can be understated by those bytes. A call that changes no
    charged byte writes neither account. A `delete` frees the record and its
    `bytes` without reading the chunks.
  - *Past.* An owner is past its quota when its sessions are at the cap (for a
    new session) or its bytes are at or over its cap; the account is past when
    its bytes are at or over 224 MiB. Each is read before the call writes (the flag lives only in the accounts the call read, never between calls), so
    a call that starts below a cap may end over it by its own writes (at most
    one input and what it records); the next call finds it past. No call
    takes the account past 256 MiB: one that would fails `quota` and, as
    every failed call, commits nothing (7). The exceptions cannot fail at
    the ceiling, since each ends a turn or closes a session's work and frees
    what it holds: a firing of the restart pass, provider event pipe closure, `cancel`, `interrupt` without a replacement, and a provider
    item while past (among them the one that ends the turn `stopped {limit:
    quota}` and sends provider `interrupt`). What they
    wrote, even a restart step that failed, is charged to both accounts and
    the record's `bytes`, and what they write is bounded in bytes: at most 64
    decisions and one `turn` entry beyond the record and the keys they
    delete, and every decision written while past is short (9.4), so once
    past a call writes at most one full decision (the one that crossed, at
    most the size of its ask entry) and the rest short (together within the
    record's 512 KiB plus 16 KiB, as they repeat only fields the record
    holds). A provider item while past stores nothing else (below). The 32
    MiB reserve covers what a call that starts below the account writes past
    it in the per-call budget. It is shared: about 45 owners crossing at once
    with full open asks can exceed it, and then the host's 256 MiB state
    limit can refuse stopping writes (14, Not protected). Past the account
    no call starts new work, so what calls write after that is bounded by
    the asks and active turns open when it crossed.
  - *Refused `quota` when past:* `start`, `say` (whether it starts a turn or
    queues), an `interrupt` replacement, `rename`, an `answer` with `for:
    session`. Not refused: `answer` without `for: session`, `interrupt`
    without a replacement, `cancel`, `unqueue`, `delete`, `read`, `list`,
    `queued`, the restart step, timers. The refusal's text names the cap for an
    owner's own caps (`64 sessions per owner`, `64 MiB per owner`); when the cause is
    the kernel's 224 MiB account or the state ceiling it reads "this mod's agent
    sessions are at their limit", which tells an owner nothing of other owners (14).
  - *Any call when past* (the owner or the account; a provider item, an owner's
    `answer`, `interrupt`, `cancel`, `unqueue`, the restart step, a timer, `attach`'s step): an ask decision
    and the host's `ask-resolved` are stored (short, 9.4); a turn change is written as an entry only when it ends an active turn (so a turn gets at most
    one `turn` entry past quota; a provider `Turn` that would change the record's turn
    without ending it is dropped: no entry, the record's turn kept, no push; an ask
    that closes or `close_all` writes no entry, while the record's turn follows (a
    `waiting` turn's asks shrink, then it is `running`) and the `turn` push goes out); a new
    ask is not stored and is denied at once (`Request::Answer` deny, reason
    `quota`); any other entry is not stored. When the session's turn is
    active, the first item not stored ends it `stopped {limit: quota}` (its `turn`
    entry from the reserve) and sends provider `interrupt`; queued inputs stay
    queued and no queued input starts while past. The same holds at the
    chunk cap (16 384, 9.3 Sizes): an entry that would take the session past
    it ends the turn `stopped {limit: quota}`, the room for that `turn` entry
    kept.
- **The active index.** A2: a call whose end state moves a session from
  `idle`, `unknown` or `resume-lost` into `running`,
  `waiting` or `paused` adds it to the first `active/` page with room (9.1); a
  call that moves it out removes it from its `active-page`. Each such change
  reads and writes `slots` and one page (at most 24 KiB each way) and the
  record it already writes. A change among `running`, `waiting` and `paused`,
  or a turn that ends and starts the next queued input in the same call,
  writes no page. `delete` removes the session if listed. A3: at 1 024 listed
  sessions, a `drive` that would add one is refused `busy` (2.3, 12;
  its message names the cap); it never waits. At the default 64 sessions
  per owner (below), 16 owners fill it: an accepted limit, as the slots of 9.5.
- **Restart.** Component-model pipes and in-instance turn controllers are
  memory only. A restart leaves any uncompleted drive with no driver, so the
  kernel detects the changed host generation and reconciles the active index.
  - **R1, detection.** Every top-level call reads `slots` and calls `host-info.generation()`
    (2.1). When they differ, that call first starts the pass: it sets
    `slots.boot`, zeroes older-boot drive and operation reservations (9.5; `timers` stays, 7), sets
    `slots.restart` to page 0, and sets the kernel's own timer `restart` (one
    of the 16 kept for the kernel, 7) with delay 0. It does no session's step
    itself unless it reads that session's record (R6). The same call
    clears the profile manager's question intents and lease; their direct
    streams were in the old reactor instance and no stream resource was
    persisted. It deletes the bounded `access-ask/<question>` keys listed
    by `access-asks`, then `access-asks`, `manage-ask` and `manage-lease`
    (9.10).
  - **R2, the pass.** Each firing of `restart` reads `active/` pages from
    `slots.restart` on (at most the 4 pages, 96 KiB) until it finds an entry
    whose `boot` is older, does that one session's restart step, keeps the
    cursor and sets `restart` again with delay 0; a firing that finds none
    cancels it. A firing whose session step fails marks that page entry current and goes on; R6 does the session's step when a call next reads its record. So the pass takes at most `A + 1` calls for `A` listed
    sessions, each reading at most 96 KiB of pages plus one session's step,
    and it lists no keys: no prefix scan. With no call after a start, nothing
    runs until one comes (a client's call or a due timer).
  - **R3, the step's bound.** A session's restart step reads and writes no
    more than an `interrupt` of that session or one step of 9.5 (the one-call
    bound of 17), whichever applies, plus its page. A second
    restart during the pass starts a new pass from page 0; entries of any older
    boot are stepped then.
  - **R4, the restart step.** It clears the old boot's provider routing token and adapter cursor,
    discards in-instance attachment/controller state, and sets the record's
    `boot` and its page entry's `boot`,
    then by backend and state:

    | Backend, state | Becomes |
    |---|---|
    | Claude, `running` or `waiting` | each open ask or check is decided `deny`, `by: kernel`, reason `restart` (a Claude ask has no kernel deadline, 9.6; it expires only at the host, 4.5), and each ask with a pending answer is decided with that answer (9.8 rule 4); the turn becomes `unknown` (written as a `turn` entry and pushed) and the session leaves `active/`; the queue is kept. A tool call that was streamed but has no `tool` entry gets none: it ran inside `claude`, whose process is gone, and the kernel stores no open calls; the `unknown` turn entry after it ends the turn |
    | OpenAI child, `paused` | drop and cancel its `resume` deadline, set the loop idle and the turn `unknown`, and leave the queue and transcript for explicit owner continuation (R5). This holds for every child, also one whose delegated call resolved long before (a child resumes only on its owner's word after a restart) |
    | Other `paused` sessions | unchanged; its `resume` deadline and timer are kept (7). Only the OpenAI loop writes `paused` (9.5); 9.8 gives nothing for a Claude rate limit, so a slice that adds one adds its row here |
    | OpenAI, `running` (loop `requesting`, `ready` in the FIFO or not, `retrying` or `tools`) or `waiting` (a tool approval open) | the turn stops: each open ask is decided `deny`, `by: kernel`, reason `restart`, and its `ask` deadline goes; every open job and every `pending` call gets `aborted`, except an allowed call (open or `pending`) of a tool described `idempotent`, which is kept in `loop/<id>.calls` as `reissue` (case 22); the `retry` deadline goes; the loop goes to `idle` and the turn becomes `unknown` (written as a `turn` entry and pushed), with the transcript up to the last finished message, and the session leaves `active/`; the queue is kept. A `stopped {quota}` that recording the aborts gives stays. The step makes no model request, no toolset operation (open, describe or call) and no consent for it, whatever origin runs it (the pass runs under another owner's call); cancelling a stale timer is housekeeping it may do. An OpenAI turn does not continue by itself after a restart: a known limit; the owner's next message runs the kept calls again under their keys (9.5 "After a restart"). A message finished in the window between its transcript entry and `response.completed` when the host restarts is shown but is not in the model's history; the owner can repeat it: a known limit (the deputy, r4 F4.3) |
    | `idle`, `unknown`, `resume-lost` (not listed; reached only by R6) | each Claude ask or check still open or pending (left by an `unknown` `ask-resolved`, or an `interrupt` that `claude` did not follow with `control_cancel_request`) is closed as in the Claude row above, in every state (as built), `restart` for an open one and its answer for a pending one, the turn kept; then only the stale keys go; a Claude session's provider routing token of an older boot is invalid, so its next `drive` obtains a new provider resource and resumes with `session {resume}` (`persist: false`: a fresh session), as after the idle release; no slot count is decremented for it (R1 zeroed older-boot reservations) |

    A restarted OpenAI parent aborts its outstanding `task` calls with the
    other calls and clears its live child map. Each child independently
    takes its own R4 step. A paused child loses its automatic resume
    deadline even when its parent has already been stepped. All live
    delegation belongs to the boot that
    opened it, so an older-boot relationship is inactive even before
    either record is stepped. R4 retains the child's `parent` and the
    parent's child transcript entry and performs no recursive restart.
    A later explicit input to either session follows R5 independently.
    It cannot complete a pre-restart `task`.

    AGT-F-27 applies to the tool jobs of 6 (the OpenAI loop, row `tools`),
    the only calls a mod marks safe to repeat. AGT-F-10: no stored turn is
    shown as `running` unless something drives it: a Claude turn becomes
    `unknown`; so does a `running` OpenAI turn;
    `list` reports the turn the step will give (R6).
  - **R5, Continue.** `say` on an `unknown` session starts a turn that resumes
    the Claude session with `session {resume}` (4.1), unless its profile sets
    `persist: false` (nothing was kept: a fresh session); if `claude` refuses the
    resume, the turn becomes `resume-lost`. On an OpenAI session it starts a
    turn whose request carries the wire history and the new input, in the
    owner's own call (9.5 "After a restart"). When inputs are queued, the `say`
    input is still taken when the queue is full: the turn starts with the oldest
    queued input, then the new one joins the end of the queue, so order is kept
    and Continue is never refused `queue-full` for a queue that had room after
    the oldest left. R5 reads `access/` again (9.7, "Revoking"). The console's Continue (18.5) is `say` with the text
    `Continue`.
  - **R6, the lazy step.** Any call that reads a session record whose `boot`
    is older than `slots.boot` does that session's restart step first, in the
    same call (so `attach`, `read`, `say` and `answer` never act on a
    stale turn; an `answer` to an ask that step just denied is refused with one
    refusal `{field: "ask"}`, as for a check (2.3), and as an answer after the
    turn ended (16, case 9): the spec gives no other result for an ask already
    decided); the pass then finds the entry current and skips it. `list`
    reads no extra record for this: for a record of an older boot it reports
    the turn its restart step will give (`unknown` for a Claude `running` or
    `waiting`), without writing.

### 9.4 Entries, transcripts, attach

An entry is JSON:

```json
{"v": 1, "i": 42, "kind": "message", "at": 1763600000000, "uuid": "<claude message uuid>", "body": {}}
```

| Kind | Body |
|---|---|
| `message` | `{"role":"user"\|"agent","content":[<ACP content blocks>],"thought":{"text":"<text>","seconds":<n>}?}`; `thought` on an agent message is the thinking of that step joined, `seconds` from its first to its last thought chunk's `at`, rounded; a finished thinking block that repeats the deltas streamed for it counts once: it replaces those deltas in `text`, is not pushed live again and adds no time to `seconds`; a finished block with no streamed deltas is pushed once |
| `tool` | an ACP ToolCall with its final status: `{"toolCallId","title","kind"?,"status","content"?,"locations"?,"rawInput"?,"rawOutput"?}`; output cut to 64 KiB, marked |
| `ask` | the ask, below; later a decision entry that repeats it |
| `allow` | `{"id":"<allow id>","tool":"<tool>","key":"<scope key>","reach":"<rule>","given":true\|false,"by":"<who>"}`: a session allow given or taken back (9.6); `reach` is the one its ask showed, `<tool>(<key>)` |
| `verdict` | `{"on":"<ask id>"\|"input"\|"breaker","toolCallId":"<id>"?,"outcome":"safe"\|"unsafe"\|"unsure","reasons":[…],"by":"<provider>","denials-in-a-row":<n>?}`; `toolCallId` when `on` is an ask or check; `on` is `input` for the provider's `launch` and `input/<n>`, `breaker` for the breaker's item (10). An `unsafe` or `unsure` verdict on an input ends the turn `idle {failed {error: judge}}` (10 steps 4, 5). On a later input the queue advances as at any turn end; on `launch` it does not, and the kernel closes that provider resource at the verdict (its open asks closed and slot freed): a queued input stays queued, and a later `drive` obtains a new provider session (r3 F3.1) |
| `turn` | the turn JSON of 9.3 without `activity` |
| `child` | `{"session":"<child id>","toolCallId":"<parent call id>"}`; one entry in the parent's transcript when the child starts (9.7) |
| `compaction` | `{"tokens-before":<n>?}` |
| `unknown` | `{"raw":<the JSON value, or the line as a string>}`: a vendor line or event the adapters do not know |
| `part` | one slice of an entry over 256 KiB, as below |

**Naming.** Names ACP has keep ACP's spelling (`toolCallId`, `toolCall`,
`rawInput`, `sessionUpdate`); the kernel's own keys are kebab-case
(`expires-at`, `context-used`).

The body of an `ask`:

```json
{"id":"<ask id>","kind":"ask","toolCallId":"<the call's own id>",
 "toolCall":{"toolCallId":"<the same>","title":"…","rawInput":{}},
 "input":{},"path":"<absolute path>","expires-at":1763600060000,
 "reach":"Edit(<workspace folder>/**)"}
```

`kind` is `ask` or `check`. `toolCall` is the ACP ToolCall, its `rawInput` the
input; `input` is the full input. `path` is the host's resolved path of a file
tool's call (4.5 step 4), present only when the item had one (a non-string is
dropped); the file key comes from it, never from `input` (9.6). `reach` is the session allow that
`{"allow":true,"for":"session"}` would add (9.6): `<tool>(<key>)` from the
tool's scope function; it is absent when none is offered (a check, an
`agent:` owner, a tool or input with no scope key). A decision is a later `ask` entry that
repeats every field of the ask and adds:

```json
"decision":{"outcome":"allow"|"deny"|"none","by":"<who>","for":"session"?,"reason":"<text>"?}
```

A Claude ask or check gets exactly one decision entry, written when it
closes (9.8 rule 4), never at the kernel's own `answer`: the kernel's answer
is kept as a pending answer (9.3) and becomes the entry when the host's
`ask-resolved` arrives. When that item is `answered` with an `outcome` that
differs from the pending answer's, the entry has the item's `outcome` and `by`
`checked` on a `direct: false` stream, else `host`. A kernel ask's decision is
written at its answer.

`by` is `owner`; `session-allow`; `checked` (the checked provider); `kernel`
(a kernel ask's expiry, `timers`, no owner attachment, `cancel`, `restart`, and for
an open Claude ask the provider event pipe closure, 9.8 rule 4); or `host` (a
Claude ask the host resolved: `reason` is the host's `by`, `expired` or
`cancelled`; an `answered` on a `direct: true` stream that the kernel did not make, or whose
`outcome` differs from its pending answer, has no `reason`, 9.8). Repeating the ask lets a page that starts at the decision show
the card.

**The short decision.** A decision written while the owner or the
kernel's account is past (9.3 "Past"; counted at the decision's write, with
the bytes the call has written so far, so a call that crosses the cap writes
the decisions after the crossing short) does not repeat the ask. Its body is

```json
{"id":"<ask id>","kind":"ask"|"check","ask-i":<i>,"decision":{"outcome":"deny","by":"kernel","reason":"cancel"}}
```

`ask-i` is the index of the ask entry (the `i` of the ask's `open` or
`pending-answers` entry, 9.3); `decision` is as above, a pending answer's
`input` included. The kernel writes it from the record alone, without
reading the ask entry. It has no `toolCallId`, `toolCall`, `input`,
`expires-at` or `reach` of its own; a reader tells it from a full decision by
`ask-i`. A client draws its card from the ask entry at `ask-i`: from the
entries it holds when that one is among them, else by reading that one entry
(`read` with `after: ask-i - 1`, `max: 1`; when that line is a `part` with
`m > 1`, `read` with `after: ask-i - m`, `max: m`, and join the parts). The
ask entry is never removed while the session lives, so it is always there to
read. An ask entry that already carries a decision (no adapter
makes one today, 9.8) is stored when its `id` is open or pending, and
is not stored otherwise; past quota it is stored short. The decision of an adapter's decided entry stored short
keeps only `outcome`, `by` and `reason` (cut at 256 bytes); any other
value makes the entry unstored. A decided entry that is stored closes its ask: the
id leaves `open` or `pending-answers` (as an `ask-resolved` does, 9.8 rule
4), so a repeat of it finds neither and is not stored.

- Indexes start at 1, increase by one, never change. Deltas are never
  entries.
- **An entry is at most 256 KiB serialized.** A larger one is stored, read
  and pushed as consecutive `part` entries:
  `{"v":1,"i":<k>,"kind":"part","at":…,"body":{"n":<1..m>,"m":<m>,"text":"<slice>"}}`.
  `text` is a slice of the whole entry's serialization, cut at UTF-8
  character boundaries; the whole entry carries the index of its last part.
  A reader joins the `text` of parts 1..m in order and parses the result as
  one entry. A page (`read` either way, a replay) may end inside a group, and
  the client joins the parts across pages. `attach` with an `after` that
  falls inside a group starts at the group's first part; `read` takes `after`
  as given, because a `read` that moved `after` back would return the same
  page again. A client that lost a group's start reads again with
  `after = i - n` (each part carries its `n`). Live, a finished entry over 256 KiB goes
  out as its parts, as replay pushes entries, never as one update. So every
  chunk (64 KiB, or one entry), `read` page (2 MiB) and replay (2 MiB) holds at least one
  whole entry or part, and paging always makes progress. No content is cut by
  this rule (tool output stays cut at 64 KiB, as before).
  A joined group reads as `read` reads a stored line at its last part's
  place: it takes that place's `i`, and any `i` in the joined text is ignored.
  A joined text that is not JSON, not an object, of an unknown kind or
  of a newer `v` is `unreadable` with that `i` and the joined text as `raw`.
  A joined whole of kind `part` is `unreadable`. A stored `part`
  line, read alone, is still a `part`. A last part with no whole-number `i`
  never comes from `read` or replay, which give every line one; the joiner
  then yields the whole as parsed, and drops a whole of kind `part`, since an
  `unreadable` entry needs an `i`.
- Reading an entry of an older `v` upgrades it in memory; an unknown `kind`
  or newer `v` reads as `{"kind": "unreadable", "raw": …}`. An `unreadable`
  entry is `{"v":<its v>,"i":<i>,"kind":"unreadable","at":<at>?,"raw":<the
  stored line as a JSON string>}`. It keeps the `i` of its place (and `at` when it has one),
  so paging, replay from `i + 1` and the drop of shown indexes (18.3) still
  hold. Every line a reader gets (`read`, replay) carries the `i` of its
  place, readable or not. The `i` of a line's place is its chunk's first index (the record's
  `chunks`, 9.1) plus the line's position counted from 0, so the chunk's
  first line has the chunk's first index. An `i` the stored line claims is
  ignored, so a corrupt line cannot take another entry's index. Nothing is
  migrated in bulk.
- **Who makes entries.** `append` here is the transcript store's own call
  inside the kernel, not a function of 2.3. Only the store makes `part` entries, when
  it stores an entry over 256 KiB; `unreadable` is never stored. A session
  appends only the kinds of the table above other than `part`, made by the
  adapters (9.8) or the kernel itself, under a session id the kernel made;
  never a kind or id a caller names.
- `owner-reader.attach(session, after, caps)` returns `{reader, body: stream<list<u8>>}` to the page. Watane marks the reader present only after the page adapter accepts this record; `reader` is the host-issued generation, never a page-supplied claim. `sessions.attach` returns a bare stream for nested callers, which Watane rc.6 does not permit to import a wrapped stream result.
  A `caps` value `{"detach":<reader>}` closes that reader only if it is still
  the current generation claimed for this session; it opens no new reader.
  In M2 the kernel reads a bounded snapshot of entries with `i > after`,
  sends the snapshot and `synced`, then polls committed entries for live
  delivery. An owner error is the first in-band
  `{"_meta":{"watane":{"type":"error","code":...,"message":...}}}` item followed by closure.
  An attachment does not own or cancel the session or its drive. Dropping the
  page's separate driving call ends that turn `idle {interrupted}`, closes its
  open asks and releases its provider slot, even if the host drops the future
  without polling `caller.on-cancel` again. The page drive keeps a durable
  claim, beats it at most every 500 ms, and a 1 s timer ends the turn when its
  beat has been absent for 2 s; the reader's own detach does not end a drive.
  `DriveDrop` handles a future the host drops, even without polling
  `caller.on-cancel` again. The timer covers a future the host neither polls
  nor drops. While a future is polled, heartbeat state writes can continue
  at most every 500 ms; the timer does not eliminate that ongoing cost.
- **Replay bound.** `attach` sends at most 128 entries or 2 MiB. If more are
  behind, its first item is `{"_meta":{"watane":{"type":"error","code":"behind",
  "message":"Read pages before attaching","through":<last>}}}` and it closes.
  The client pages through `read` and attaches after the newest shown index.
- **`read`** returns a `page {entries, last}`. Without `before`: the oldest
  entries with `i > after`. With `before = b`: the newest entries with
  `after < i < b`. Both give them in ascending order, at most `max` (1 to 256,
  2.3) entries and 2 MiB. `last` is the session's highest stored index when the call
  ran (the high-water mark), so a client paging backwards knows where the
  live end is.
- **Live backpressure and presence (Watane v0.1.5-rc.6).** The page receives
  the host's `{reader, body}` record. One host channel per owner makes
  the next attachment replace the previous one, even across sessions. The
  kernel stores the generation at `reader/<owner>` with its session id and writes only through `reader-stream.write` to that
  generation. A second attach ends the first; `reader-ended` wakes promptly
  on replacement or drop. The writer polls committed state every 50 ms,
  after the replay and `synced`, and uses a bounded host write. A slow or
  dropped reader cannot hold a drive's state commit or model step. The
  owner reattaches from the last durable index shown. The snapshot cursor
  and later reads avoid a gap between replay and live updates. At a Claude
  ask, a zero-byte, nonblocking host write verifies that the reader is still
  accepted on the page connection; a refused or full write counts as absent.
  The channel key is `sessions/owner/<owner>`; nested `sessions.attach` callers
  do not open or attach a host reader, so another owner's stream cannot replace
  the page's accepted reader.
  The probe has no authority itself and the page ignores its empty item.
  A JSON item over 60 KiB is split into at most 16 KiB raw chunks, sent
  as bounded `wire-part` hex frames, and rejoined by the page adapter before
  the transcript reducer sees it. An incomplete frame group is never shown
  as a completed entry; reattachment reads the durable entry again.
  The unchecked provider's event stream still uses its existing direct pipe;
  its retained session on a quiet dropped kernel reader remains a separate
  limit.
- **Chunk reads.** A `read` page (at most 256 entries and 2 MiB) reads at
  most one chunk per entry it returns, plus the partial chunk at each end:
  at most 258 chunks and at most 2 MiB + 320 KiB (a partial 64 KiB chunk at
  the start, and at the end one chunk of up to 256 KiB read to learn that its
  entry does not fit), so it stays bounded. Appending an entry rewrites only the last
  chunk (9.1). An `append` that fails leaves no chunk written and nothing
  charged to the owner (7, "A call commits whole"; 9.3, Quota).
- **No partial replay.** A message still being written is not replayed: its
  text so far lives only in the deltas already sent, and keeping it would cost
  a state write per delta (probe `V6`). A client that attaches mid-message drops that
  message's later deltas and shows it whole when its entry arrives.
- Live updates are ACP `SessionUpdate`s (v1), each with `_meta.watane.i` when
  it finishes an entry. The wire is ACP v1; the kernel adds its own entry ids
  (`_meta.watane.i`), turn state (`turn`) and replay end (`synced`); ACP v2 is
  not used (N6).
- Besides the entries, these go out live under `_meta.watane` and are not
  stored: `{"type":"turn"}` with every change of the turn state (9.3),
  `{"type":"queue"}` (9.3), and `{"type":"usage",…}` when the adapter has a sample (9.5, 9.7).

**The wire.** Every stream message is one JSON object:

```json
{"sessionUpdate":"agent_message_chunk","content":{…},"_meta":{"watane":{"at":1763600000000,"i":42}}}
{"_meta":{"watane":{"type":"entry","entry":{"v":1,"i":43,"kind":"ask","at":1763600000000,"body":{…}}}}}
{"_meta":{"watane":{"type":"synced","through":43,"writing":true}}}
{"_meta":{"watane":{"type":"turn","state":{"state":"idle","stop":{"kind":"completed"}}}}}
{"_meta":{"watane":{"type":"queue","inputs":[{"n":1,"input":"<input JSON>"}]}}}
{"_meta":{"watane":{"type":"usage","context-used":1200,"context-window":272000,"compact-at":200000}}}
```

In the `queue` item, `input` is the input's JSON as a string (2.3
`queued-input`).

- An ACP v1 `SessionUpdate` carries `_meta.watane.at` (ms, the kernel's clock
  when it adapted the line) on every live update, and `_meta.watane.i` on the
  update that finishes an entry (`message`, `tool`). A user `message`, which
  has no live update, goes out as its `entry` item. The
  update that finishes an agent `message` carries the whole message, not a last delta: a client replaces
  the text it streamed for that message with it (so a client that attached
  mid-message shows it whole, and nothing is doubled).
- An entry with no ACP form (`ask`, `allow`, `verdict`, `turn`, `compaction`,
  `child`, `unknown`, `part`) goes out as an `entry` item, live and in replay. In
  replay every entry goes out as an `entry` item; a client also accepts a bare
  entry object. An ask goes out once, as its `entry` item: there is no separate
  `ask` update.
- `synced` ends the replay (accepted limit: the Claude kernel does not set `writing` yet, since knowing that a message is being written would cost a state write on a delta-only item call, which case 56 and P09 rule out; an attach mid-message shows the turn's activity, Working, until the message's entry arrives; `kernel/tests/it/regress_s35.rs` `regress_s35_attach_mid_message_says_writing` keeps it, ignored, for the product owner). `writing` is true when a message was being written
  at the attach (18.3, "Writing…"), absent otherwise.
- Right after `synced`, before any live update, `attach` pushes the current
  `turn` item, the `queue` item, the current `usage` sample when there is one, and
  the turn's last `Plan` update when the turn has one.
- `turn`: `state` is the turn JSON of 9.3. `queue`: `inputs` as `queued` gives
  them. `usage`: `compact-at` is optional. Two null context fields clear
  the meter (9.7).

### 9.5 The OpenAI loop

A single owner-scoped `drive` task owns a turn. It loads the session's
`loop/<id>` state, repairs the wire history (one result per tool call, in
order), builds the Responses body, commits the `running` turn and the
idempotent request intent with `state.commit`, then calls
`accounts.send("openai", request)` with a WASI HTTP `POST` to
`https://api.openai.com/v1/responses`. The host injects the account token
and enforces the account and consent checks (5). The task awaits the
response future and reads its body stream as SSE. It never uses the removed
`https-stream` or a polling timer. It retains `prompt_cache_key` as the
session id, `store: false`, `stream: true`, encrypted reasoning content,
and the profile's model, instructions and tools. The body is at most 1 MiB;
when it approaches that bound, the existing trim mark removes old reasoning
and truncates old tool outputs consistently across later requests. A body
that still cannot fit ends the turn with `failed {too-large}`.

Each completed model step is parsed and committed before its entries are
broadcast. A step with tool calls records a durable key for each. The task
awaits allowed `toolset.call` calls (6), applies the broker's ask rules
(9.6), stores exactly one result per call, then prepares the next request.
Tool calls can run concurrently only within the session's and global caps;
when more are requested, the kernel schedules them in turns while reserving
capacity for model requests (AGT-F-55). The turn's counters track completed
steps, tokens and consecutive failed or denied tools (9.7). The kernel owns
the model-step cap and deadline for OpenAI and Claude. On either backend,
reaching the deadline records `idle {stopped {limit: turn-deadline}}`; reaching
the step cap records `idle {stopped {limit: model-steps}}`, after at most one
tool-free summary step when the profile permits it. The kernel applies its
own Stop even if a provider's native limit does not fire.

A retryable error shows `paused` or `retrying` activity and awaits a bounded,
cancellable backoff in the same drive task. A usage limit records
`paused {until}` and its durable timer; the timer may resume only under the
bound owner's origin (2.1, 7). A decided usage pause suspends the kernel's
30-minute `turn-deadline`: remove the active deadline while paused, retain
its unspent working time, and restore only that remainder when the reset
lets the turn work again. The pause itself does not spend the turn's working
time; at most 30 minutes of work in total may elapse before `turn-deadline`
stops it (AGT-F-60). The retry count is at most six and a seventh
failure ends with a named cause. A response without a complete final step
ends `failed`. Stop, caller drop, consent withdrawal or a deadline drops the
response and tool futures and commits one terminal turn. An owner may call
`answer` during the drive's wait; it commits the decision, which the drive
observes at its next 50 ms ask check. A tool call waiting for a job slot
checks capacity every 50 ms in the same cancellable drive, without issuing
a second tool effect. The kernel checks the pinned profile access again
before each new model or tool operation.

**M2 known limit (paused OpenAI root after restart).** A root paused for a
usage limit can retain its old `drive-active` claim across a host restart.
`drive_begin` then returns `busy` until its owner interrupts that session;
the paused turn does not resume automatically. This is a liveness limit,
requiring both a usage pause and a restart, not authority to start work in
another owner's call. Undo: reconcile the old claim on restart and allow the
owner's next drive to take the recorded pause when it is due.

At most eight model requests run across the kernel, four per origin client;
a new drive beyond either cap returns `busy` naming the cap, without waiting.
A pending drive owns its slot until its request ends; the slot is released on
cancellation. A request's result and all transcript entries are durably
committed before `drive` returns. After restart the active index finds
uncompleted turns; the kernel does not assume a past external effect was
rolled back. It reissues only effects with the same idempotency key and an
allowed repeat policy (AGT-F-27). An earlier host generation's in-memory
slot counts read as zero. The timer's `firing-origin()` must match the
session's expected owner before it resumes work; a mismatch does local
cleanup only and records `timer-origin` where the turn needs an owner call.

### 9.6 The broker

- Rules: deny, then ask, then allow; the strictest match wins. A rule that
  does not parse disables its tool. A tool that no rule names asks.
- Matching for OpenAI: tool names, with `*` and `?` globs over names;
  path rules and `Name(arg)` rules are refused by the profile check.
  The name of a
  rule may hold `*` and `?` (`notes_*`); it is replaced by the described
  tools whose names it matches before the rules compile, and the profile
  check accepts such a rule for `backend: "openai"` (the allowlist of Claude's
  tools applies to Claude profiles only). A call is matched by its tool's name
  alone (no `arg`). The profile check refuses an OpenAI
  `Name(arg)` rule, including one for `skill`, with a refusal naming its
  `allow` or `deny` field (AGT-F-4). The OpenAI call carries no rule
  argument, so it cannot honor an argument pattern; use a bare name for a
  rule intended to match. Claude's `Skill(name)` uses the skill name as its
  scope key. `ask-expiry` is in seconds and 600 when the profile sets
  none. An OpenAI ask's id is its call's `call_id`; the owner's `answer` decides
  it at once (decision entry `by: owner`), `{allow, for: session}` is refused
  `{field: "decision"}` (no scope function for a toolset's tool), and the ask
  has no `reach`.
- An ask goes to the owner when it has a verified attached stream; otherwise, and for
  an `agent:` owner, it is denied. Kernel asks expire after `ask-expiry`
  (an `ask` deadline of the session's timer, 9.3; at the timer cap the ask is denied `timers`); Claude asks after 10 minutes (the host). A kernel ask that reaches its `ask-expiry` is denied, reason `expired`, as the host denies a Claude ask at its 10 minutes (4.5); an `ask-expiry` of 0 denies at once. The session is not allowed anything by it.
- **Claude owner presence.** On Watane v0.1.5-rc.6 the direct wrapper
  verifies the host's active reader generation at each ask, then passes that
  fact to `drive_claude_event_with_owner`. A reader that dropped or was
  replaced cannot authorize the ask. A failed presence probe takes the
  profile's decision or `no-owner` deny; no durable attached bit is trusted.
  An ask already open when the reader detaches waits for reattach or the host's
  deadline while its drive lives (AGT-F-59); detach alone ends only that reader.
- For Claude, rules went in as flags; the broker sees only asks. The kernel's own answer to a Claude ask (the owner's, a session allow, the "no owner attachment" deny above) is kept as a pending answer; its decision entry is written when the ask closes (9.8 rule 4). A session holds at most 64 open asks and checks with the pending answers counted in (9.3); an ask past that is denied at once, `by: kernel`, reason `busy`.
- **Session allows: scope keys** (the human's words: "Session allows
  use a scope key per tool: a pure scope function turns a call's input into
  the smallest part that decides what it can reach and that a person can
  judge at a glance (Bash: the exact command; file edits: the workspace folder; a
  web fetch: the host; a skill: its name). A tool without one, or an input
  that cannot be scoped safely, gets no key and always asks. The kernel
  computes the key from the input that will run and shows it on the ask;
  'allow for this session' stores (tool, key); a later call is allowed only
  when its fresh key equals a stored pair exactly; take-back and session end
  remove it."). Each tool may have a scope function `scope(tool, folder, input, path) ->
  key or none`, pure, in `kernel/src/broker.rs`; the table below is the whole
  list, and a tool it does not name has none. The kernel computes the key
  when it stores a Claude ask, from that ask's `input` (the input that will
  run) and, for a file tool, its `path` under the record's `folder`,
  and shows it on the ask as `reach` (9.4): `<Tool>(<key>)`, or the
  bare `<Tool>` for an empty key. An answer `{allow, for: session}` stores
  the pair (tool, key) in the session's `allows`. A later ask is answered
  `allow, by: session-allow`, by the kernel, only when the key computed
  afresh from its own input, with its tool, equals a stored pair exactly
  (byte for byte). The kernel keeps the pair; it never sends it to `claude`
  as a rule (`updatedPermissions`), so it can be taken back. `take-back`
  removes the pair and writes an `allow` entry; later matching calls ask
  again. Allows end with the session.

  | Tool | Input keys it knows | Key |
  |---|---|---|
  | `Bash` | `command`, `description`, `timeout`, `run_in_background` | the exact command; then `; timeout=<n>` and `; run_in_background=<true\|false>` when the input has them (pinned) |
  | `Edit`, `Write`, `MultiEdit`, `NotebookEdit`, `Read`, `Glob`, `Grep` | the fields of that tool's input (below), and the ask's `path` | the workspace folder, `<ws>/**` |
  | `WebFetch` | `url`, `prompt` | `domain:<host>`, the URL's host after one parse |
  | `Skill` | `skill`, `args` | the skill's name |
  | `TodoWrite` | `todos` | empty (reach `TodoWrite`): it reaches nothing outside the session |

  Every other tool has no scope function and always asks: `Task` and
  `WebSearch` (no safe key is named: a subagent prompt or a query cannot be
  judged at a glance), `AskUserQuestion` and `ExitPlanMode`, and
  `mcp__watane__<tool>` until that tool names its own key (14). An input
  with a key the tool's scope function does not know gets no key (file
  tools too: the `_host` key that `claude` adds to run a tool on an attached
  machine), as does any value outside the rules below.
  **Stage B's host** (15): the file keys need the path that runs, symlinks
  resolved, before the key is computed (a link `<ws>/l -> /etc` would
  otherwise put `/etc` under `<ws>/**`). The host gives
  each file-tool `ask` and `check` item a top-level `path` so (4.5 step 4);
  the kernel reads that and never the `input`'s path. The workspace's own
  folder used for `<ws>/**` is the record's `folder` (4.6),
  which comes from the `cwd` of the stream's
  first `system/init`. With no `folder`, or no `path` on the ask, no file
  key is offered and the ask still asks. Picked folders offer no recursive
  write keys because they do not name a source tree. A session allow grants only the
  reach its ask was opened with: `answer` with `for: "session"` computes the
  key afresh and is refused `refused`/`decision` unless it renders to that
  ask's `reach` exactly. A key for an
  `mcp__watane__<tool>` would rely on the host's `--strict-mcp-config`
  admitting only the `watane` server (4.4, 15), so that no other server's
  tool can carry that name.

- **The OpenAI matcher.** It is
  `Rules::compile(allow, ask, deny)` and `Rules::decide(tool, arg)` in
  `kernel/src/rules.rs`; `kernel/src/openai/tools.rs` calls `decide` for
  tool calls in the loop of 9.5.
  A rule is `Name` (1 to 64 of `A-Za-z0-9_-`) or `Name(arg)`, `arg`
  non-empty and without parentheses or control characters; one with a
  readable name that does not parse disables that tool (`Deny`); one with no
  readable name, and a path rule (`arg` starting `/`, `~`, `./`, `../`, equal
  to `.` or `..`, or containing `**`), is a problem at compilation. `*` is
  any run, `?` one character, over the whole `arg`; a call without an `arg`
  matches only bare rules. The profile check refuses every `Name(arg)`
  rule, path rules included (those on the refuse table's row, 11), so no
  `arg` pattern reaches this matcher from a profile. For Claude
  (`kernel/src/broker.rs`,
  `kernel/src/sessions.rs`):
  - **The scope functions.** The kernel sets an ask's
    `reach` when it stores the ask, replacing any `reach` the item carries;
    none for a check, an `agent:` owner, and every tool the table above does
    not name. A key exists only when all of these hold, else none:
    - *Known keys.* The input is a JSON object whose every key is one the
      tool's row knows. The file tools know: `Read` `file_path`, `offset`,
      `limit`, `pages`; `Write` `file_path`, `content`; `Edit` `file_path`,
      `old_string`, `new_string`, `replace_all`; `MultiEdit` `file_path`,
      `edits`; `NotebookEdit` `notebook_path`, `new_source`, `cell_id`,
      `cell_type`, `edit_mode`; `Glob` `pattern`, `path`; `Grep` `pattern`,
      `path`, `glob`, `type`, `output_mode`, `-A`, `-B`, `-C`, `-n`, `-i`,
      `multiline`, `head_limit`, `offset`. Values of keys that are not part
      of the key are not read.
    - *Files.* For a session started with `start-in-folder`, `Write`, `Edit`, `MultiEdit` and `NotebookEdit` have no session-allow scope key, even after the picked folder is initialized. Other file tools follow the ordinary key rule below. The ask's `path` (the item's top-level `path`, 4.5 step 4;
      never `file_path`, `notebook_path` or `path` of the `input`, which are
      only checked as known keys) is a string under the record's `folder`
      (an absolute path, no trailing `/`, no `(`, `)` or control character),
      with no empty, `.` or `..` segment after it. A `Glob` or `Grep` whose
      `path` equals the `folder` (its path input absent: the working folder)
      has the key too; the other file tools get none for it. A `Glob` also needs a
      `pattern` that is a string not starting with `/` or `~`, with no `\`
      and no `..` segment (split on `/`), since `claude` searches an absolute
      pattern's own folder and ignores `path`. For
      `Write`, `Edit`, `MultiEdit` and `NotebookEdit` no segment after the
      folder starts with `.` (`.git/config`, `.claude/`, `.mcp.json`,
      `.vscode/`, `.husky/`: a write there can make code run later) or holds
      a byte outside printable ASCII (a file system that folds Unicode case
      or drops ignorable code points opens `Ma\u{212A}efile` as `Makefile`
      or `\u{200C}.git` as `.git`), and the last
      segment is none of `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md`,
      `build.rs`, `package.json`, `Makefile`, `GNUmakefile` in any ASCII
      case (4.3); such a write always asks, on top of the host's protected
      paths. This list is not complete (a build file
      such as `Cargo.toml` or `conftest.py` can also run code later): the
      shell grant's sandbox and the host's protected paths stay the limit
      (14). Key
      `<ws>/**`, so reach `Edit(<ws>/**)` as before.
    - *Bash.* `command` is a string with no `:`, and `Bash(<command>)`
      passes the 4.1 allow grammar (so it has no `;` or `)`); then
      `timeout`, when present, is a JSON integer from 0 to 2^64-1, written
      in decimal, and `run_in_background`, when present, a JSON boolean. Key
      `<command>`, then `; timeout=<n>`, then `; run_in_background=<b>`,
      each only when the input has it, in that order: reach `Bash(ls;
      timeout=5; run_in_background=true)`. An absent key and a key with
      Claude's default value are different keys; `description` is never
      part of it. So `dangerouslyDisableSandbox` (an unknown key) always goes
      to the owner. The key is the text of the command, not what
      it reads: the same command can reach other files after an allowed
      `cd` moved `claude`'s shell folder, or after the agent changed files
      it reads (`git status` and `.git/config`); the sandbox is the boundary
      (the human's answer (4); named in 14).
    - *WebFetch.* `url` is a string of 1 to 2 048 bytes, printable ASCII
      only (no space, no control character, no `\`), parsed once as a
      WHATWG URL (the `url` crate, as Node's `URL` that `claude` runs); the
      parse succeeds, the scheme is `http` or `https`, there is no username
      or password, no port other than the scheme's default (which the parser
      drops), and the host is a domain or an IP
      address with no `(` or `)`. Key `domain:<host>`, the parsed host as
      the parser writes it (lowercase; a non-ASCII name as its `xn--` form):
      reach `WebFetch(domain:example.com)`. Path, query and scheme are not
      part of it: an allow holds that host only, never another one, a
      subdomain or a parent; except that `claude` itself follows a redirect
      from the allowed host to the same host with or without a leading
      `www.` (same scheme and port), so the allowed server, never the model,
      can lead one fetch there (named in 14).
    - *Skill.* `skill` is a name `[a-z0-9-]{1,64}`, or two such names joined
      by one `:` (a plugin's skill). Key the name: reach `Skill(pdf)`.
      `args` is not part of it.
    - *TodoWrite.* Key empty: reach `TodoWrite`.
  - An allow is `{id, tool, key}`; its id is the index of its `given: true`
    entry. An answer `for: session` to an ask with no key is refused
    `{field: "decision"}`; one whose pair is already held adds nothing and
    writes no entry. The host gets the decision without `for`.
  - `take-back` of an id not held is `unknown-allow`, writing nothing; it
    reads no `access/` and is never refused `quota` (it only narrows; its
    entry is charged like the calls of 9.3 "Past" that cannot fail).
  - A new Claude ask (kind `ask`, stored, under the cap of 64): a matching
    allow while `access/<owner>` still lists the profile (read again each
    time, failing closed) gives the pending answer `allow, by:
    session-allow`; else an `agent:` owner or no live owner attachment gives
    `deny, by: kernel, reason: no-owner`; else it opens for the owner. A
    kernel-answered ask never enters `open` and makes no `waiting` turn.
    A check is never answered so. Past quota the ask is not stored and is
    denied `quota`, as before.

### 9.7 Delegation and counters

**Who delegates.** OpenAI roots can call the kernel's `task` function for
named OpenAI profiles. The root is depth 0 and its children are depth 1.
The profile field keeps its 4.1 name, `subagent-limits`, but it limits
OpenAI child sessions only, never Claude subagents (FUNCTIONAL 1, "live
child"). The root's effective `subagent-limits.live` counts its live
children: its outstanding `task` calls across steps, one per child whose
delegated first turn has not yet resolved the call. A child whose call
has resolved (it ended, or the owner interrupted it, which resolves the
call) is no longer live, even if the owner then gives it more work with
`say` or a replacement: that work is the owner's, bounded by the owner's
own session and slot caps (9.5), not by the root's live cap. This is
intended. Claude uses its own launch `subagents` and
`subagent-depth` (4.1, including depth 0 to disable `Task`). The kernel
records their activity within that Claude session and allocates no child
session or kernel child slots for them.

**Admission.** Check at dispatch, before opening anything or reserving an
id, in this order; each of the first four steps stops at its one refusal:
1. authorize the root again as in "Revoking" below (`profile`);
2. reject a child caller with `refused` on `subagent-limits.depth`;
3. check membership of the name in the root's effective `delegates`
   before loading the named profile: an unnamed, missing or unadopted
   profile is `refused` on `profile`;
4. at the live cap the refusal field is `subagent-limits.live`;
5. validate the candidate as an OpenAI profile under 9.2 and 11, then
   compare it to the root's compiled profile including its overlay, by the
   table below. Step 5 returns every refusal it finds at once (as `check`
   does, 9.2).

Rules compare as written: the root's and the candidate's `allow` and
`deny` lists after compilation (profile, adopted offers, overlay; 9.2) are
compared as rule strings, a glob as the glob, with no `describe` and no
expansion over described tools, so admission opens nothing.

| Field | Child rule |
|---|---|
| `backend`, `model` | Both are OpenAI on the same model. |
| `toolsets`, `skills` | `toolsets`: a subset of the root's effective toolset names; a toolset has no adopted revision in the kernel (it is a host grant by name, 6), so the child's own handle is acquired under the root's owner through the normal host checks (origin consent, the grant), which decide what it reaches. `skills`: a subset of the root's adopted skill identities with the same adopted revisions (11). |
| `tools`, `workspace`, `extra-workspaces` | OpenAI's existing absence rules apply. The child has no workspace handle, folder or requested folder. It inherits no folder consent or session allows. |
| `mode`, `ask`, `pre-tool-check` | Same effective values. |
| `allow`, `deny` | Exact-rule subset of allows and superset of denies, after compilation, compared as written (above). |
| `persist` | `false` when the root's is `false`: a root that keeps nothing cannot start a child that stores its `input`, once OpenAI `persist: false` is built (11: not yet, for any OpenAI session). |
| `max-turns`, `max-tool-errors`, `max-tokens`, `ask-expiry` | Equal or lower effective values. For an optional cap, absent means unbounded. |
| `delegates`, `subagent-limits` | No named delegates or child-supplied delegation limits. |

Instructions, effort, persistence and output schema use normal OpenAI
profile validation. Each comparison failure is a `refused` with that
field in the ordinary refusal record (2.3), and no child is created. The
child keeps the compiled settings used at admission. The kernel stores
the root's owner as the child's owner, and the root id as its `parent`.
The root's access entry plus the dispatch check authorize the child
profile; a separate client grant to start that profile is unnecessary.

- **Revoking.** `access/` (9.1) is read again by each call that would give a
  session more work: `say` (whether it starts a turn or queues), `interrupt`
  with a replacement, R5 Continue, the owner's `answer` with `allow`, and an
  OpenAI `task` that starts a child (checked against the root session's
  profile and owner). When `access/<owner>` no longer names the session's
  profile with the record's `profile-digest`, the `profiles` index no
  longer holds that digest and the entry's `rev` for the profile, the
  profile is stale, any adopted pin in the session record or
  `skill-revisions/<id>` differs from `access/<owner>.skills` or the current
  adopted row, any referenced adoption is stale or gone, or a `withdrawing`
  item for the owner and the root's profile has a cutoff above the root's id number (9.10, "Pinned entries",
  "Withdrawing"; a record with none counts as not named, the first-run
  allowance of 9.1 aside), or is absent or unreadable, such a call is
  refused `refused`,
  `{field: "profile"}` (a `task` call gets that refusal as its output), and a
  queued input is not started when a turn ends: the turn ends as it would, the
  queue is kept for `unqueue` or `delete`. Calls that only read or take power
  away still work: `read`, `attach`, `list`, `queued`, `unqueue`, `rename`,
  `answer` with `deny`, `interrupt` without a replacement, `cancel`,
  `take-back`, `delete`. A call on a child session checks the root session's
  profile and skill pins against the root's owner, as `task` does. The child
  relies on the root's adopted pins; new work checks the root's access and the
  current adoption. This applies to Claude and OpenAI sessions alike.
  OpenAI saves `skills/<id>/<name>` and `skill-revisions/<id>` at root start
  or child admission. A later Claude launch re-resolves the profile's live
  adoption only while its name, digest and revision match the session pins;
  a missing, stale, gone or unreadable adoption refuses before launch on
  `skills[i].adopted`. An inline Claude skill needs no backfill: an older
  inline session continues to resolve its unchanged profile at launch.
  Re-allowing a changed skill alone cannot make an older session's pins
  match: it refuses new work, as an older profile version does. Deletion
  and recreation with the same approved bytes and restarted revision can
  match an older pin once a new `allow` holds, as profile restoration can (14, test 80). A missing root is
  `refused` on `profile` for new work. A `resume` deadline (9.3) that fires after a
  revocation does not resume the turn: it stays `paused` with no time, as at
  the timer cap (the deadline is gone, so a session with no other deadline
  frees its timer, 9.3), so only a `say` resumes it, and that `say` is refused. A turn
  already running is ended only by `manage.withdraw` (9.10); an edit of the
  profile or the answer for a newer version does not end it (a limit, 14).

**The function and its lifetime.** `task(profile: string, input: string)`
has exactly those two required fields. Advertise it on normal root steps
with delegates and omit it from child requests and tool-free summaries.
An attempted call from a child is refused even if the model emits it.
Apply the broker's profile rules for the function name `task` before
starting a child. Refuse a toolset function whose name collides with an
active built-in on `toolsets` before sending a request, on every request
(a description kept from an earlier request is checked too). `task` is
active in a root that names delegates. `skill` is active in a session with
one or more effective skills (11). Otherwise the name is free.
The function permits parallel calls, and is never retried as an
idempotent job.

The parent's call stays open while the child's first turn runs. Starting
a child commits the child record, pending association and indexed
`child` entry together, or creates none. The pending association has
no stream and is bounded by the live child cap, the active index and
the normal record and owner quotas. It stays outside the streaming job
FIFO so waiting parents leave slots available for children. Child
launch and every request require the owner's origin and use the normal
start and slot checks. If dispatch lacks that origin or admission hits
a busy cap, return `{"err":{"code":"busy"}}`. The parent releases its
completed request by the existing `ended` rule.
The client learns the id from
the `child` entry immediately upon commit.

A started call has exactly one terminal output: `{"ok":{"session":"<id>",
"message":"<final assistant text>"}}` when the child completes with text;
otherwise `{"err":{"code":"<cause>","session":"<id>"}}`. Use the named
stop limit for a limit stop (`model-steps`, `max-tool-errors`, `max-tokens`,
`busy`, `quota`: a child request that stops `busy` after start gives
`busy`), `backend` for a failed turn, `interrupted` when the owner
interrupts the child's first turn, and `no-result` for an empty
completion. Use the existing `aborted` job output when the parent's call
itself is aborted (the parent is interrupted, cancelled, deleted or
restarted, or the child is cancelled or deleted). A refused dispatch returns `{"err":{"code":"refused","refusals":[
<2.3 refusal records>]}}`; a failure before start has no child id.
Outputs use the normal tool-output bound (9.4), cutting oversized text
inside the result so the envelope stays valid; a refusal list over the bound
is replaced by the one row `{"field":"profile","backend":"openai","model":"",
"reason":"refusal details exceed the tool-output bound"}`, with `code` still
`refused`. On termination the parent
consumes the pending association once.
Only the current association may produce an output. A parent follow-up
request uses the origin and slot rules of 9.5, including stopping
`busy` if it cannot send.

Interrupt, cancel or deletion of the parent aborts pending calls and
stops live children: an `interrupt` of the parent interrupts each live
child (its turn ends `interrupted`, its toolset handle kept, 9.5), and a
`cancel` or `delete` of the parent cancels each live child (its handle
closed). A child is never deleted with its parent; the owner deletes it. Cancelling or deleting a live child also resolves
the parent's call as aborted; interrupting it resolves the call
`interrupted` (above). On restart use R4 (9.3); the aborted output
is recorded and never delivered to a fresh turn as completion of a live
call. Parent cleanup only touches its bounded live map and each child's
own turn and streams. Finish cleanup before reporting Stop for the
parent. Only the first delegated turn can resolve the associated call;
later explicit owner input uses the normal session rules. The child
link survives either turn ending. A client opens the child via existing
owner-scoped calls (2.3); a deleted child is unavailable.

**Limits.** Each input that begins a new OpenAI turn resets model-step
count, token total, failure streak and summary flag. The loop uses
9.5's existing per-turn token total and adds the step and streak counts
there. An ask, retry, or rate-limit
pause within that turn preserves all three. Count each completed model
response once and add its reported input plus output tokens, including
the tool-free summary. Compare `max-tokens` with the running total after
each completion, before dispatching tools or issuing a follow-up. At
or above the cap end `idle {stopped {limit: max-tokens}}`, also when
that response is a final text answer (it does not end `completed`). A
response can cross the cap before its usage arrives. A root's
`max-tokens` counts its own steps only, not its children's: each child
has its own cap, at most the root's (admission), so one root step that
starts children spends at most the root's cap once per live child on
top of its own. A turn with a missing count has no exact
token total. If the profile sets a
token cap and a completion lacks valid token counts, fail that turn
`idle {failed {error: usage-unavailable}}` before dispatching further work.

Count final tool failures and denials in committed output order (call
order for a batch committed together); a success resets the streak. A
success is a job's `{"ok"}` output or a `task` call's `ok` output; every
other output the loop writes for a call is a failure or a denial (an
`{"error":…}` text, an unknown tool, a `task` `err`), except the
`aborted` outputs of cleanup.
At `max-tool-errors`, stop with that limit, aborting other open calls
and pending work by the interrupt cleanup of 9.5. Those cleanup aborts
do not count. `max-turns` caps the completed model steps of one turn (FUNCTIONAL 1,
"model step"); the name is the profile field's of 4.1, where Claude's
`--max-turns` counts the same thing. The terminal machine code is
`model-steps` on both backends; `max-turns` remains only the profile field
and Claude flag. When a response reaches `max-turns` and would otherwise
call tools, close its calls with aborted outputs and send at most one
summary request with no tools, under the usual request and origin rules.
Mark that request as the summary so retry or pause preserves its
tool-free mode and it can complete only once. After that step end `stopped {limit: model-steps}`, unless another limit
or a request failure ends it first. A final text response at the step cap
needs no extra step and completes normally. The token cap takes
precedence when a response reaches both limits.

For Claude the kernel passes `max-turns` as the native flag. When a
current turn's `result` reports `subtype: "error_max_turns"`, its ensuing idle
ends the turn `stopped {limit: model-steps}` without an extra step.
A Claude profile with `max-tokens` or `max-tool-errors` is refused
(11), as is an overlay that sets either on a Claude session. Its
result reports turn totals, and its own process controls native tool
execution. Late results from an interrupted turn cannot end the
replacement (9.3).

**Usage.** Stage D publishes the OpenAI sample from each completed
response (9.5). Stage F retains that sample and adds a Claude sample at
a completed turn's `result` only when it gives comparable context-use
and window data: require `num_turns: 1` and one model in
`model_usage_since_last_result`. Use that model's `contextWindow` and
the sum of `inputTokens`, `cacheReadInputTokens` and
`cacheCreationInputTokens`. The cumulative `modelUsage` and multi-step
turn totals cannot supply the current context sample. Omit the sample when a reliable single-step count and
positive window are unavailable. The Claude turn's `tokens` total sums `result.usage` `input_tokens`,
`output_tokens`, `cache_read_input_tokens` and `cache_creation_input_tokens`;
missing cache counts contribute zero. This total is distinct from the
single-step context-use sample. The console represents totals as JavaScript
numbers, so totals above 2^53 lose precision in display (accepted, #371 R1.2).
Claude decides its own compaction and
omits `compact-at`. Clear the prior Claude sample when a turn ends
without a sample so the meter does not present it as current. Use
`{"type":"usage","context-used":null,"context-window":null}` for this
clear on live streams; attach replays only a current sample (9.4).
Known limit: `num_turns` and `subtype` are on
record (the `result` fixture of 9.8 and `claude-codes` 2.1.330), but no
probe in `proto/` has yet recorded `model_usage_since_last_result`; until
`proto/claude-probes/probes.py` records it on the real `claude`, a
`result` without it gives no sample and the meter is cleared, which
fails safe (the next probe run after a `claude` update adds it, Upkeep).

### 9.8 Adapters

| From | To |
|---|---|
| `assistant` text, `stream_event` deltas | `AgentMessageChunk`; a finished message is a `message` entry |
| `assistant` `thinking` blocks and deltas | `AgentThoughtChunk`; a finished block that repeats its streamed deltas counts once (9.4, `thought`) |
| `assistant` `tool_use` of `TodoWrite` | `Plan`, with its entries and their status; also a `tool` entry |
| `assistant` `tool_use` | `ToolCall` (pending) |
| `user` `tool_result` | `ToolCallUpdate` (completed or failed); a `tool` entry |
| `ask`, `check`, `ask-resolved` items | an `ask` entry (9.4), pushed live as its `entry` item; its tool call id is the item's `tool_use_id`, its `expires-at` the item's, its `path` the item's when that is a string; an `ask-resolved` that closes an ask or check gives its one decision entry (9.8 rule 4); an item that breaks a rule below the table (1–6) is `unknown` |
| `system/compact_boundary` | a `compaction` entry |
| `result` | turn totals from all four `result.usage` counts (9.7), optional context sample and native limit outcome; the ensuing Claude idle ends the current turn |
| Responses `response.output_text.delta` | `AgentMessageChunk` |
| Responses `function_call` items | `ToolCall`, then `ToolCallUpdate` with the job's output |
| Responses `reasoning` summaries | `AgentThoughtChunk` |
| Responses `compaction` items | a `compaction` entry, once per item (from `output_item.done`, or from `response.completed` when it did not stream) |
| anything else | an `unknown` entry |

Accepted (#371 R1.1): on the provider-stream path, a `result` without idle followed
by Stop without a `running` transition can carry that total into a later turn.
The ordinary result/idle and idle/result pair clears it; this remaining
sequence is not treated as an authority boundary.

Give nothing (no update, no entry): Claude `system` `init` (its facts go to the record, below), `status`,
`session_state_changed` (read for idle, 4.5 step 6), `hook_started`,
`hook_response`, `tool_progress`, `task_progress`, `rate_limit_event`,
`stream_event` other than text and thinking deltas; Responses
`response.created`, `response.in_progress`, `response.completed`,
`response.failed`, `response.incomplete`, `error` (the loop reads these,
9.5), `response.output_item.added`, `response.content_part.added`/`.done`,
`response.output_text.done`, `response.reasoning_summary_part.added`/`.done`,
`response.reasoning_summary_text.done`,
`response.function_call_arguments.delta`/`.done`. Then: a `wrapped` item; an
`ask` or `check` item whose `tool_use_id` is not a non-empty string, whose
`tool` is not a string, whose `expires-at` is not a whole number from 0 to 2^64 - 1, or whose `input` is not
a JSON object;
an `ask` or `check` item whose `id` is that of an ask or check still open on
the session or of an ask with a pending answer (the open one is not changed); an `ask` or `check` item whose
`tool_use_id` is that of an open ask or check, or of an ask with a pending answer, with a different `tool` or
`input` (the open one is not changed: one card per call, since a client draws
the card of a call from its ask, 18.3); these rules hold against the session record (`open` and `pending-answers`), not only a stream's memory, so a second stream or a reloaded instance is held to them; and, on a `direct: true` stream, a `verdict` or
`checking` item, are each an `unknown` entry, never an ask (14). The kernel
takes `verdict` and `checking` only from a checked provider's stream
(`direct: false`, 10). It reads items strictly (no lossy UTF-8 decoding): an
item it cannot parse is `unknown`, never an ask. An item that breaks a rule
below is an `unknown` entry, never an ask or a decision.

1. The `id` of `ask`, `check` and `ask-resolved` is a non-empty JSON string. A
   number or another JSON value is `unknown`, so `"7"` and `7` never
   name the same ask.
2. The `tool` of an `ask` or `check` is a JSON string; any other value is
   `unknown`. `input` of an `ask` or `check` is a JSON object. Missing, `null` and any
   other JSON value are `unknown`; `{}` is an object.
3. `expires-at` is a JSON integer from 0 to 2^64 - 1. A negative or
   fractional value, `5.0`, `1e3`, a value past 2^64 - 1, a string and `null`
   are `unknown`.
4. `ask-resolved` reads its `by`. A Claude ask or check gets **one**
   decision entry, written **once, when it closes**, never at the kernel's
   `answer`. When the kernel answers a Claude ask itself (the owner's
   `answer`, a session allow, the "no owner attachment" deny of 9.6), it keeps
   that answer as the ask's **pending answer** (`{outcome, by, for?, reason?}`,
   in the session record, so it survives a restart, 9.3) and writes no decision entry yet.
   While an ask has a pending answer it counts as decided: a second `answer`
   is refused `{field: "ask"}` (case 9), no session allow or
   restart step answers it again, and it is not counted as open for the
   owner. If `provider::answer` refuses after the owner's answer was
   committed, the record can later show `allow, by: owner` although Claude
   never applied it; whether that answer took effect is not known. A native
   `answer_failed` transition that reconciles the pending answer and any
   session allow is the undo. The ask closes:
   - at `answered` with an `outcome`: when it equals the pending answer's
     outcome, the decision entry is the pending answer (its `by`, `for`,
     `reason`); when it differs, the entry has the item's `outcome`, `by:
     checked` on a `direct: false` stream (10) and `host` otherwise, no
     `reason`, and the pending answer is dropped (a session allow it added
     stays; a later matching ask is still judged by the checked provider,
     10). Example: checked mode, the owner's allow while the verdict is
     pending, then an unsafe verdict: the provider denies, the host pushes
     `answered`/`deny`, and the one decision is `deny, by: checked`;
   - at `expired` or `cancelled` (an ask, or a check the host did not answer):
     the decision `deny`, `by: host`, `reason` = the `by` (9.4); the pending
     answer is dropped, since what the kernel sent never took effect (the
     host denied it, or `claude` cancelled it); so `expired` after a pending
     answer gives this one decision, never a second;
   - at the kernel's own closing steps: `cancel`, an `interrupt` of a Claude
     provider event pipe before `initialized` (reason `cancel`), and restart step R4
     (9.3) and the provider event pipe closure (3). The entry is the pending
     answer, what the kernel answered (whether it reached `claude` is not
     known: the request might not have applied, or the checked provider might
     still have held it; 14, "Not protected"); an open ask or check with no
     pending answer gets `deny`, `by: kernel`, reason `cancel`, `restart` or
     `ended`. The `ended` closes every open or pending ask or check of the
     session in the same call, so no Claude ask stays without a decision; then it ends
     an active turn `idle {failed {error: provider-ended}}` (9.3).

   An ask or check with no pending answer that the host closes with
   `answered` gives the decision entry from `outcome` (`by: checked` on a
   `direct: false` stream, else `host`). An `answered` whose `outcome` is
   missing or not `allow`, `deny` or `none`, or is `none` on an ask or
   `allow` on a check, is `unknown` (a check is answered only `none` or
   `deny`, 4.5), and so is an `expired` or `cancelled` item that carries an
   `outcome` key; the ask stays as it was, open or pending. Any other or
   missing `by`, or one that is not a string, is `unknown`. An `unknown`
   item leaves the ask as it was, open or pending, so a later `expired` or
   `cancelled` still gives its decision. An `ask-resolved` whose `id` is not open or pending is
   `unknown`. A kernel ask (OpenAI) is unchanged: its decision is written at
   its answer. The checked provider's side is in 10.
5. A line that is not valid UTF-8 is `unknown`. Its `raw` is the line as a
   JSON string: each byte that is not UTF-8 is written as the four characters
   `\xNN` (lowercase hex), and white space is trimmed from both ends. A
   literal `\xff` in valid text reads the same: an accepted ambiguity, only
   for display. There is no lossy decoding. (The host's `wrapped` `line`
   keeps U+FFFD, 4.5: that is the host's form, not a conflict.)
6. A line with a key twice at its top level is `unknown` in the kernel too,
   the kernel's half of 4.5's "never read one line two ways". Keys below the
   top level are read last-wins (14).

When an ask's input differs from the input of any `ToolCall` of the
same id, earlier or later, the ask's is the one that runs and the one shown: the ask entry's
`toolCall` and `input` are the truth, and a client draws the card from them
(18.3), while the ask is open and after its decision. The kernel builds the
ask's `toolCall` from the item's `tool` and `input` only (its `title` by the
same rule as a `ToolCall`'s), never copied from a `ToolCall` of the same id.
The `toolCall` carries ACP `kind` from `tool`: `Read` `read`; `Edit`,
`MultiEdit`, `Write`, `NotebookEdit` `edit`; `Bash` `execute`; `Grep`, `Glob`
`search`; `WebFetch`, `WebSearch` `fetch`; any other name `other`. For `Edit`,
`Write` and `MultiEdit` it also carries `content`, the ACP `diff`(s) of the
`input`: `Edit` one (`path` `file_path`, `oldText` `old_string`, `newText`
`new_string`), `Write` one with `newText` the `content` and no `oldText`,
`MultiEdit` one per `edits` item, in order. A field missing or not a string
gives no `content`, and an `Edit` with `replace_all: true`, or a `MultiEdit` with any edit `replace_all: true`, has none (a diff would understate what runs; the card shows `rawInput`); the ask is still an ask. Both are built from the item's
`input` only.

A `check` is the checked provider's to answer (10); its `none` means "no
objection", never an allow. A client shows a check as a pending check or a
decision line, with no answer buttons; the kernel offers no answer options for
it.

**Adapter state.** The long-lived kernel instance keeps the live Claude
adapter while a provider event reader exists. `adapter/<session>` persists
only the bounded parse cursor and completed event state needed across a
commit; it is keyed by kernel session, not a host stream id. A provider
`started.session` routing token is tagged with the host generation and
cleared on a restart, or when that provider reports `gone` after its own
instance recreation. No adapter state can make a stale token authoritative.
Each received event is parsed, appended and committed before its live
notification is queued. A failed commit leaves no notification; a retry
rechecks the cursor and does not append the same completed event twice.
The adapter takes `initialized.workspace`, `system/init.session_id` (when a
valid UUID for later resume) and `cwd` (the first plain absolute folder)
into the session record. Unknown Claude lines remain `unknown` entries.

Libraries: `claude-codes` (types only) and `agent-client-protocol-schema`
(v1). An unknown Claude line never fails: the adapter falls back to `unknown`
when `claude-codes` cannot parse it.

### 9.10 Profiles, access and offers

**Profile offers (AGT-F-2).** The kernel imports the async, error-bearing
`mods:agent/offers@0.2.0` collect on Watane rc.10 (S452) or later. Each
manager offer call verifies its page lease before collecting. The host skips
a failing offering mod (refusal or trap); its offers are absent from this collect, and
its adopted profiles read "no longer offered" until it answers again. Only
a host-level collect error returns a backend error and changes no profile,
offer or access entry. Boot bookkeeping may still be written. Invalid,
oversized and unreadable offers are discarded; at most 64 valid offers are
kept. Collection names no source. A changed offer is observed only on a
manager collect; until then the approved old text can still start.
**Skill offers (AGT-F-2).** The kernel imports the async, error-bearing
`mods:agent/skill-offers@0.2.0.skills` collect. The existing
`offers@0.2.0.profiles` and its subscriptions stay unchanged: current profile
offerers need no migration. A mod may export either interface or both. The
kernel does not turn a profile offer into a skill or vice versa. A host-level
skill collect error changes no offer or adoption standing; a failing
individual offerer is omitted. After the host returns the complete list,
the kernel checks the aggregate UTF-8 bytes of every returned name,
description, path and content before validating or discarding an element.
Over 4 MiB returns a backend error and changes no standing. One oversized
offerer answer can block every skill collect and freeze other adoptions,
while only previously approved bytes can run. Within that
bound the kernel keeps the first 64 valid `(name,digest)` pairs in host order,
discarding invalid, oversized and duplicate pairs. The cap is separate from
profile offers. Neither collect returns a source identity.

Every `skill-manage` method checks `caller.identity() == "page"`, the same
connection's active manager lease and its expiry before reading offers,
adoptions or proposals; otherwise it returns `not-owner`. The page does not
write an adoption by itself. `adopted-skills(after,max)` returns the ordered
`adopted-skills` index in pages of at most 16, metadata only, including gone
and stale rows. `after` is an exclusive local name cursor, and `max == 0` is
refused. Its `stored-skill` rows omit `uses`, so the page cannot name which
profiles block a deletion; the kernel checks them again at proposal and grant.
`skill-offers(after,max)` collects, updates only the index's
standing, and returns pages of at most 16 with name, description, digest,
`bytes` (the UTF-8 byte length of `SKILL.md` content), and local adoption
names. `skill-offer-text(offer,digest)` collects again and returns the exact
matching record, at most 1 MiB of file content plus bounded name, path and
description; a mismatched digest is `refused {field: "offer", reason: "no longer offered"}`.
`adopt-skill` collects at proposal time and again after a host
answer; it never relies on an earlier manager call's offer cache. There is
no persisted source identity or offer cache between calls. A host-level
collect failure leaves standing and adoption unchanged. Each of these
methods first checks the lease, so an unleased call invokes no collect.

The manager shows the full offered record, every path and content byte,
before enabling Adopt, with no source mod or inferred attribution. The
participant picks a valid local name. The kernel builds a `skill-store`
question text of at most 4 KiB: local name, “new” or “replaces <old
digest>”, offered name, 64-hex digest,
content byte count and “watane does not say which mod offered it”. It
includes no offered description or file bytes. The kernel refuses an
invalid local name on `as` and a summary over 4 KiB as `too-large` before
asking; the host also returns its existing `too-large` refusal for an
oversized summary. The full content stays in the manager. `adopt-skill` is an
async proposal worker like `manage.adopt`: it commits an
`access-ask/<question>` intent with `kind: skill-adopt`, local and offer
names, exact offer digest, exact skill bytes, and the current local base
digest (or absence), then returns the question id as its receipt. Its
in-instance worker awaits one direct host answer. The worker counts against
the existing cap of four open access questions. Only a granted item on that
question's stream, for the same page connection, active lease and exact
question text, may write. On grant it recollects, verifies the same
`(offer name,digest)` remains, verifies the pending intent and base digest,
and commits `adopted/<local name>` and the `adopted-skills` index together.
A refusal, closed stream, cancellation, unreadable grant, collect failure or
stale base writes neither. It never writes `access/` and never grants a
client use of a profile. There are at most 64 local adoptions. An existing
local name can be refreshed only from the same offer name. Every granted
adoption, identical bytes included, increments `rev`; a client access pin
to the earlier rev then needs a new `allow`. Adoption of a different offer
name needs a new local name or a separate delete first.
An invalid local name and the 65th adoption are `refused {field: "as"}`;
a name tied to another offer is also `refused {field: "as"}`. An adoption
question over 4 KiB is `too-large`. Without the host's skill consent cases,
the proposal returns `backend` and writes no adoption.
An intent whose serialized JSON grows past the host state value limit after
escaping can be dropped after the question is asked; its grant then changes
nothing (14, accepted limit).

`delete-skill(name)` is an async proposal worker. It verifies the local
adoption exists and scans stored profiles for references, refusing deletion on unreadable profile data; a profile using it gives
`refused {field: "skill"}`. Without the host's skill consent case, the
proposal returns `backend` and writes no deletion. It then commits a
`kind: skill-delete` intent with the local name and base digest. It proposes
a `skill-remove` question and returns after the proposal receipt is
committed; its WIT `result<_, error>` has no question id, as
`manage.delete-profile` does. The same host stream, connection, lease,
pending-intent and base-digest checks apply. At grant the worker rereads
stored profiles and refuses deletion if a profile was stored meanwhile. A granted
delete removes `adopted/<name>` and its index row together. A local name
may later be reused; `rev` starts at 1 again. A pending adoption that
compares only the base digest may apply after a delete and recreation of
the same local name and digest (the digest-only limit of 14); it stores only the
approved text and grants no profile or client access. `skill-adopt` and
`skill-delete` use the existing `access-asks` count, cancellation, lease-loss
and restart cleanup rules of 9.10. A collect or agent cannot write either
adoption key.

**Host interface W-SKILL-CONSENT (Watane v0.2.0-rc.2).**
`watane:host/agent-access` supplies distinct `skill-store` and
`skill-remove` cases. They take respectively `(local name, kernel-built
text)` and `local name`, preserve `ask`'s cancellable direct answer stream,
connection binding, four-question cap and host-owned confirmation, and
render app words that say **skill**. The older `store` and `remove` cases
remain profile-only. The kernel uses the distinct skill cases for adoption
and deletion (8). Watane owns the WIT version and app wording.

A successful skill collect compares each adoption row's *offer name* and
digest, never its local name, against kept pairs. When its offer name is
present but no pair matches its approved digest, the index row becomes
`stale`; when the offer name is absent it becomes `gone` (shown as “no
longer offered”). If the exact pair remains, it is current unless already
stale; a returned old digest does not clear a stale flag. Only another
host-granted adoption clears it. These flips update the small index only,
not the adopted file content. A changed offer is visible after a successful
collect; before that, the approved snapshot may run as for profile offers.

A stale or gone adoption refuses a referencing profile at check, start and
new-work admission. A new granted adoption changes the referenced `rev`
and invalidates every existing client's pin, even when the profile bytes
and digest are unchanged. `access/<client>.skills` pins all referenced
`{name,digest,rev}` triples, sorted by local name. An `allow` proposal
computes this list from a current, readable adoption and stores it in
`access-ask/`; the worker rechecks every triple, profile digest and profile
rev just before committing the grant. If any differs, it writes no access
entry and the participant must ask again. Its host reach text names each
local skill and digest, and its “Changed:” list names `skills` when a
referenced pin differs. `manage.clients.allowed.standing` is `stale` when
the profile offer or any referenced skill is stale or gone, `changed` when
profile or skill pins differ, and `current` only when all match.
`manage.profiles.stale` and `.gone` continue to describe only the profile's
own offer link; the adopted-skills listing supplies skill standing.
When a profile is stored, changed, adopted from a profile offer or deleted,
the kernel refreshes `adopted-skills.uses` for display by scanning the bounded
profile index. A store with a missing reference is refused; an offered
profile with a reference is discarded at collect. The index is bounded
by 64 skill rows and 256 profile names per `uses` list. At deletion the
kernel scans live profile text again and refuses deletion if any reference
exists or a profile is unreadable; the display list is not the deletion
authority.

An old client profile grant never gains a new skill by adoption alone. Running
Claude turns and already dispatched OpenAI jobs follow the existing 9.10
limit; no new work follows an invalid pin. A profile without skill
references and a profile offer keep their existing access behavior.

Only the kernel's page may invoke `manage`; every method checks
`caller.identity() == "page"`. The page itself has no authority to write a
profile or access entry. `manage.open` derives the first six upper-case
base32 characters of SHA-256 of `caller.connection()` as a pairing code,
commits a pending manager intent, and spawns an in-instance async worker for
`agent-access.ask(manage)`. The app derives the same code from the host-bound
connection and asks the participant. Until its granted stream item arrives,
no manager method other than `open` and `close` may read or write profiles.
`open`, `close`, `allow`, `put-profile`, `delete-profile` and `adopt` are
async exports even though their result types are unchanged: wit-bindgen
`spawn_local` workers run only within an async export computation. Each
proposal export returns its receipt after its intent commit while its
worker awaits the host question in that computation. `close` signals the
worker's in-instance cancellation token, drops its question stream and
waits for that worker's cleanup before it returns. A sync export cannot
start or retain any of these workers. Watane's `s448-agent` fixture shows
`agent-access.ask` within an async export.
The lease belongs to that connection and ends on the stream's closure,
page connection close, 30-minute host limit or a newer granted lease. A
second page connection cannot borrow it. `close` drops the question or lease
stream. A restart loses the stream and deletes the lease before serving a
manager read. At most four access questions are open per kernel mod; the
latest manager opener replaces an older pending question so one page cannot
hold the slot against the participant.

`put-profile`, `delete-profile` and `allow` propose exact text to
the host's `agent-access.ask` and return a proposal receipt; the action is
not applied then. An in-instance async worker awaits the question's direct
`stream<list<u8>>`. Only its one host-produced granted item, bound to the
same page connection and exact proposal, can commit the change. A refusal,
closed stream, cancellation or unreadable item writes nothing. The worker
checks the active lease, profile digest and revision, client installation
and pending proposal again before `state.commit`; a stale answer has no
effect. The host ends an open allow question when that client installation
changes. Each stored profile is pinned by digest and revision in
`access/<client>`; any changed or restored version needs a new participant
allow, and an offer's adoption alone gives no access. Offers are collected
without a source name. A changed offer becomes stale until adopted again.

The `allow` question's reach text names each adopted skill and its digest as well as client, backend, toolsets,
delegates, shell and web reach, automatic permissions and who answers asks;
for a changed version it names each changed field. If the full text exceeds
4 KiB, the kernel refuses before asking. An allowed client is its exact
`caller.identity()`; `page` is the kernel's own page. Every `start`, `say`,
`drive`, `role-turn`, child dispatch and resume checks the currently pinned
version before new work. A withdrawing entry blocks new work immediately.
`withdraw` runs bounded batches of at most 16 roots and their live children,
interrupting each drive and stopping its children before it reports done.
Neither an agent, an offers collector nor a timer can create a profile or
access entry. Only the manager's lease and a host-granted question can.

The manager's `profiles`, `profile` and `clients` retain their bounded pages
and metadata-only responses of 2.3. The manager
shows client access and pending questions; it never infers an app answer
from a closed question. Its in-instance question workers write a durable
question intent and call `state.commit()` before awaiting the host. A
conflict retries a state comparison; it never applies a response to a
changed proposal. A dropped page call cancels its question worker through
`caller.on-cancel` unless the question has already become a granted lease.

## 10. The providers (M1)

Realises: AGT-F-32, AGT-F-33, AGT-F-34, AGT-F-35, AGT-F-53

Both providers implement the exact `mods:claude-code/sessions@0.2.1`
interface of 2.2. Every method compares `caller.identity()` with the kernel's
single pinned identity before an effect, and otherwise refuses `not-owner`.
For `events`, that refusal is the in-band error of 2.2. The provider reads
the `future<result<_, end>>` returned by host `session.events()` after the
event stream finishes. It maps `end` to the final `provider-ended` item:

| Host `end` | `cause` | `message` |
|---|---|---|
| `closed` | `closed` | empty |
| `cancelled` | `cancelled` | empty |
| `gone` | `gone` | empty |
| `mismatch(field)` | `mismatch` | the field |
| `no-binary` | `no-binary` | empty |
| `version(found, need)` | `version` | found and required versions |
| `consent-refused(what)` | `consent-refused` | the withdrawn or refused scope |
| `failed(detail)` | `failed` | the host detail |

Only `closed` after a completed result is success. A consent withdrawal
arrives as `consent-refused` or `gone` and the kernel ends the dependent
turn, naming that cause (AGT-F-29). `cancelled` after a kernel Stop is not a
second terminal turn. An event pipe lost without a final item is
`unreadable`. The final item is never forged from a Claude stdout line.
The unchecked provider selects `claude-code-shell.start` when the launch
contains shell or web tools and `claude-code.start` otherwise. It awaits the
host's `starting.session` future, retains the `claude-session.session`
resource in its instance, and returns its opaque id. Its `events(id)`
spawns a writer that reads the host `session.events()` stream in order and
returns a direct `stream<list<u8>>` to the kernel. `say`, `answer`,
`interrupt` and `compact` await the corresponding host resource methods.
The provider keeps no process credential or handle in durable state; a host
restart ends the old resource and the kernel's resume rule applies (9.3).

The checked provider waits for a judge verdict before the launch input,
each later input, each tool call and each permission ask (AGT-F-32). Workspace
consent must finish before the first judge request; no session text reaches
the judge earlier. It calls `accounts.send("judge", request)` with a WASI
HTTP `POST` to its configured System One origin. The host binds that origin
and adds the participant's judge key; the provider never reads it (5).
The request body names `model: "jev-latest"`, one `state` with kind `tool`
or `input`, at most the latest 2 KiB participant input and 2 KiB assistant
text as excerpt, and the `unsafe` and `off_task` yes-probability questions.
A readable HTTP 200 response has `answers.<question>.noul` in [0,1] for
every question. Any score at or above `unsafe-at` (default 0.7) is unsafe;
all scores at or below `safe-at` (default 0.3) are safe; otherwise unsure.
An absent, late, malformed or failed response denies. Each verdict and its
per-question reasons is committed before the provider lets the input or
answer reach Claude. On an unsafe launch it interrupts the host resource
and sends no input. On a safe tool check it answers `none` so the profile
still decides. After three denials in a row or ten in fifty it interrupts
and names the breaker. The provider publishes verdict items in the event
stream before the affected Claude event, in that order. The kernel commits
them before forwarding a live update to a client. A dropped kernel event
reader closes only that provider writer; a dropped drive also invokes
`interrupt`, and a deadline or Stop can invoke it from another call while
a judge request awaits. The judge request and host session share the drive's
cancellation branch; no callback, stream hand-off or timer polls a verdict.

## 11. Refuse table

Realises: AGT-F-3, AGT-F-4, AGT-F-5

"Refused" is a `refusal {field, backend, model, reason}`; nothing is dropped.

| Field | Claude | OpenAI |
|---|---|---|
| `system-prompt` | flags | `instructions` |
| `model` | `--model=` | a slug in `/v1/models` |
| `fallback-models` | flags | refused unless empty |
| `effort` | `--effort=` | `reasoning.effort` if the model lists that level; else refused |
| `tools` | `--tools=` | refused unless empty |
| `allow`, `deny` | flags | the broker; a `Name(arg)` rule refused, path rules included (9.6) |
| `mode` | flag | `manual`, `dont-ask`; others refused |
| `ask`, `pre-tool-check` | stdio, hook | the broker (`ask` is a bool; it carries no rule) |
| `skills` | plugin folder | the `skill` function below. An adopted reference absent, stale, gone or unreadable is refused on `skills[i].adopted`; each effective OpenAI skill must contain exactly `SKILL.md`, and missing or extra files are refused on `skills[i].files` |
| `subagents`, `subagent-depth` | flags, env | refused |
| `delegates`, `subagent-limits` | refused | stage F, `task` and root limits (9.7) |
| `sandbox`, `workspace` | settings, cwd; with a shell tool (`Bash`, `WebFetch`, `WebSearch`) refused when the sandbox is absent or not the record of 4.2 (field `sandbox`), with `ask: true` (field `ask`) or with a `WebFetch` allow (field `allow`), as host 19.3 refuses them; without a shell tool a sandbox is refused (field `sandbox`, 4.1), and an overlay whose `tools-` takes every shell tool away drops it | refused unless absent |
| `json-schema` | flag; the kernel checks the answer; a missing `structured_output` fails | `text.format`; a schema outside the strict subset refused; the kernel checks the answer |
| `max-turns` | native flag; terminal code `model-steps` (9.7) | stage F, completed model steps |
| `max-tool-errors`, `max-tokens` | refused | stage F, per-turn counters |
| `max-budget-usd` | flag | refused |
| `ask-expiry` | refused unless 600 (seconds) or absent | an `ask` deadline of the session timer (9.3) |
| `persist` | flag | `false` keeps the transcript in memory only; not built for OpenAI yet: an OpenAI session stores its transcript and wire whatever `persist` says, a root and its children alike, a known limit until a slice builds it (PLAN, Upkeep) |

On ordinary requests, a session with skills advertises `skill(name: string)`
with exactly one required field. Its description lists the effective profile
skill names and their frontmatter descriptions (4.1). The listing treats names
and descriptions as text, escaping `&`, `<` and `>`. The broker applies
profile rules to the function name (9.6). A permitted call returns the exact
`SKILL.md` from the session's compiled skill snapshot and completes a
regular tool row. An invalid argument or a name outside that snapshot gives
a failed tool output with its reason. Children compile from the delegate
profile checked at admission (9.7), including only the skill names and file
contents whose name and SHA-256 digest match the root's snapshot. The
kernel writes each file at session creation and deletes it with the session
without reading the file. The rendered listing is part of the loop state.

A skill accepted at check time can still exceed the Responses body budget
(9.5). JSON escaping can expand the file contents, and the next request
also carries the listing and wire history. An oversized request follows
the loop's existing trimming rules. A skill whose escaped body alone
exceeds the budget cannot be loaded. Its call ends the turn `too-large`.

## 12. Errors

Realises: – (every refusal and failure names its cause; watane `F-QUAL-3`)

`role-turn` returns one of the five `role-error` cases in 2.3. For a payload
in `code: prose` form, the leading code is the bytes before its first `:`;
callers of the session-cap contract read that code, not the following prose.
Some role refusals are plain diagnostic messages without a leading code.
`session-limit: <cap> stored sessions per owner; delete a session to free a slot` is reserved for
the owner's stored-session cap (64 by default), checked on admission. Only
`delete` frees a stored-session slot. The 1 024 active-session listing cap
returns `busy`, not `session-limit`. If the owner has reached both the
stored-session cap and the byte quota, the session cap wins.

| Role case | Causes and payload codes where present |
|---|---|
| `not-allowed` | caller lacks the pinned profile (diagnostic text in the kernel, `profile` in the mock); host caller (`caller` in the mock) |
| `refused` | invalid role profile or input (`refused`, `too-large`, `queue-full` when mapped from kernel errors); changed or absent profile, invalid role key or non-tool-less profile (diagnostic text); `too-large`, `script-missing` and `key-used` in the mock |
| `unavailable` | owner's stored-session cap (`session-limit`); byte or account cap (`quota`); busy or provider capacity (`busy`, `capacity` on admission, diagnostic prose for capacity from a drive); backend or host unavailable (`backend`, `no-binary`, `gone`, `no-app`, `no-account`, `destination`, `provider-unavailable`); mock timer and state failures (`timer`, `state`) |
| `failed` | drive, state, interruption or failed turn (`state`, `not-owner`, `deleted` or other diagnostic text in the kernel; `stored-result`, `cancelled`, `deleted`, `session` or `scripted` in the mock) |
| `unreadable` | missing or invalid final agent text (diagnostic text in the kernel; `answer-json` or `answer-text` in the mock) |

The role cases remain WIT variants. Only the owner's stored-session cap
returns `session-limit`; other causes retain their existing mappings.

| Code | Where | Meaning |
|---|---|---|
| `not-yours`, `unknown-stream`, `full`, `too-large` | streams | 3 |
| `consumer-failed`, `idle-timeout`, `replaced`, `lagging` | stream outcomes | 3, 5, 9.4 |
| `bad-launch {field, reason}` | claude-code | a value outside its grammar (4.1) |
| `no-binary`, `version {found, need}` | claude-code | 4.4 |
| `mismatch {field}` | claude-code outcome | 4.5 |
| `slash-command`, `unknown-ask`, `not-allowed-here` | claude-session | 4.5 |
| `consent-refused {what}` | any request outcome | 8 |
| `consent-pending {what}` | any request, once, while a consent waits | 8 |
| `destination`, `forbidden-header`, `too-large`, `no-app`, `no-account` | accounts | 5 (`no-account`: no judge key entered) |
| `not-granted`, `unknown-handle`, `unknown-tool` | agent-tools | 6 |
| `too-many`, `bad-id`, `bad-delay` | timers | 7 (`bad-delay`: a delay over 30 days) |
| `not-owner`, `unknown-session`, `refused`, `queue-full`, `quota`, `paused`, `backend`, `busy`, `too-large {limit}` | kernel | 9, 9.3, 9.5 (`busy`: no provider or request slot, 64 pending answers on the session, 1 024 active sessions, 9.3, A3, or 4 open access questions, 9.10); `manage` and `skill-manage` (9.10) use the same codes: `not-owner` for any caller but `page`; `skill-manage` uses `refused` fields `offer`, `as`, `skill` and `skills` (unreadable index), and `too-large` for an oversized summary |
| `not-page`, `no-mod`, `too-large`, `too-many` | agent-access | 2.1, 9.10 |
| `not-owner`, `not-direct` | providers | 2.2, 10 (`not-owner`: the caller is not the kernel) |
| `provider-ended` with cause `closed`, `cancelled`, `gone`, `mismatch`, `no-binary`, `version`, `consent-refused` or `failed` | provider `events` terminal JSON item | 2.2, 10; `message` names the field, version, scope or host failure when present; a checked-provider host `say` error maps to `failed` with `say:` detail unless the host reports `Gone` (cause `gone`) or a consent refusal (cause `consent-refused`) |
| `provider-ended` with cause `unreadable` | kernel outcome when a provider pipe closes without a final item | 2.2, 9.3; no terminal JSON item was received or synthesized |
| `unknown-input`, `unknown-allow`, `behind {through}` (`through`: the high-water index) | kernel | 9.3, 9.6, 9.4 |
| `too-large` | OpenAI loop outcome | 9.5, body budget |
| `failed {timers}`, ask denial `timers` | kernel turn outcome, ask reason | 9.3 (no timer slot at the cap of 240, or at the owner's 120) |
| ask denial `expired` | kernel ask reason | 9.6 (a kernel ask reached its `ask-expiry`) |

Each error also carries a message that names the cause (watane `F-QUAL-3`).

## 13. Libraries

Realises: – (the crates the kernel may use)

| Use | Library | Where |
|---|---|---|
| stream-json types | `claude-codes` (types feature) | kernel, dev's fake `claude` |
| event format | `agent-client-protocol-schema` (v1) | kernel, clients |
| HTTP in a mod | `watane:host/accounts@0.2.0` with `wasi:http` request and response types | kernel, checked provider |
| SSE parsing | `sse-stream` | host (H3) |
| MCP types in a mod | `tower-mcp-types` | kernel, if it reads MCP shapes |
| URL parsing (WHATWG) | `url` | kernel: the `WebFetch` scope key (9.6) |
| SHA-256 digest | `sha2` | kernel: skill revisions (9.7, 11) |
| RFC 8785 JSON | `serde_json_canonicalizer` | kernel: field digests (9.10) |
| JSON Schema check | to choose at build time, must build for wasm32-wasip2 | kernel |

Ported, not depended on (each with its licence noted in the file): the
history repair of Codex `core/src/context_manager/normalize.rs`
(Apache-2.0) and rig `conversation/pairing.rs` (MIT); Codex Guardian's verdict
parser and breaker (Apache-2.0); Restate `sdk-shared-core` `retries.rs`
(MIT); Pi's compaction through rig-memory (MIT), if server compaction is ever
refused. These ports rest on watane taking MIT OR Apache-2.0 for all of it
(N8; a change to watane, 15).

## 14. Security properties

Realises: AGT-F-1, AGT-F-7, AGT-F-28, AGT-F-30, AGT-F-45

Each row names the files that hold it: "watane" paths are in the watane
checkout, the others in this repository (layout in 1). A slice whose diff
touches a file of this repository named here gets the adversary step; a slice
that adds or moves such a file updates sections 1 and 14 in the same commit.
Both providers are in this repository (`provider/` and `provider-checked/`,
R-B1), so this one list covers their files; `provider/BOUNDARIES.md` is a copy
of the provider rows, and the checked provider's folder keeps one too (17,
stage E).

| Property | Holds by | Files |
|---|---|---|
| A mod cannot widen `claude` past its launch | 4.1 grammar and one argument per value; `--restricted`; fixed flags; closed subagent keys; the host owns stdin (4.5); `initialize` and `init` checks | watane `host/src/agent/claude/launch.rs`, `init.rs`, `control.rs`, `run.rs` |
| A mod cannot run a denied skill by name | `slash-command` (4.5) | watane `host/src/agent/claude/control.rs` |
| A failing check cannot let a tool run | `onFailure: block` confirmed in `initialize` (4.5) | watane `host/src/agent/claude/init.rs`, `control.rs`; `provider-checked/mod.toml`, `provider-checked/logic/src/judge.rs`, `provider-checked/logic/src/lib.rs` |
| "Safe" cannot widen the mode | checks answer `none` or `deny`, never `allow` (4.5); the checked provider answers an ask only `deny`, a safe ask goes to the owner (10) | watane `host/src/agent/claude/control.rs`; `provider-checked/logic/src/judge.rs`, `provider-checked/logic/src/lib.rs` (a safe ask goes on unanswered) |
| Writes cannot plant code that runs later | protected paths (4.3) | watane `host/src/agent/claude/run.rs` (the host's `--settings=`) |
| No mod sees a credential | tokens and the judge's key in the app; MCP tokens on fd 3; handle names, not handles (5, 6) | watane `app/` account files, `host/src/agent/https_stream.rs`, `host/src/agent/tools.rs`; `mod.toml` |
| A plan token goes only to OpenAI's agent endpoints | account binding, forbidden headers, no redirects (5) | watane `host/src/agent/accounts.rs` |
| A judge key goes only to its judge | the account binding of `judge` (identity, value, origin parse and lifetime as 5): the provider it was entered for, `POST`, the account's origin in the provider's `[http]`, no redirects (5); the same binding means the session's excerpt (the tool call, its input and the 4 KiB transcript excerpt of 10) leaves the machine only to the participant's own judge | watane `host/src/agent/accounts.rs`, `app/` judge account; `provider-checked/mod.toml`, `provider-checked/logic/src/judge.rs`, `provider-checked/logic/src/lib.rs` |
| A mod in the middle gains no authority | host consent (8); the providers' `sessions` compare one pinned kernel identity (2.2, 10) | watane `host/` consent, `app/` consent storage; `mod.toml`; the providers' `mod.toml` and `src/lib.rs` (the unchecked one: `provider/mod.toml`, `provider/wit/world.wit`, `provider/logic/src/lib.rs`, `provider/BOUNDARIES.md`); the checked one: `provider-checked/mod.toml`, `provider-checked/wit/world.wit`, `provider-checked/logic/src/lib.rs`, `provider-checked/BOUNDARIES.md`; `factory/release.sh` pins the release identity |
| A session is private | owner checks on every `sessions` and `manage` call, including `drive`, `role-turn` and `tool-identity`; provider checks pinned kernel identity; the direct attach pipe belongs only to its caller (2.2, 2.3, 3, 9.3) | `kernel/src/sessions.rs`, `kernel/src/record.rs`, `kernel/wasm/src/lib.rs`, `kernel/wasm/src/component.rs`, `kernel/src/transcript.rs`, `kernel/wasm/wit/world.wit`; `provider/logic/src/lib.rs`, `provider-checked/logic/src/lib.rs`; Watane host 0.2.0 runtime |
| An ask reaches the owner only while she is attached | Watane rc.6 host `reader-stream` marks only an accepted page attachment present; the kernel checks its current generation and session with a nonblocking host write at each Claude ask, and denies on failure or replacement (9.4, 9.6); the console ignores the empty probe and disables ask actions on replacement | `kernel/wasm/src/component.rs`, `kernel/wasm/wit/world.wit`, `kernel/wasm/wit/deps/watane-host/host.wit`, `kernel/src/sessions.rs`, `console/kit/watane.ts`; watane `host/src/runtime/reader_stream.rs`, `host/src/runtime/call.rs` |
| A dropped role turn ends its work | `caller.on-cancel` in the same live task, kernel-owned deadline and Stop, durable interrupted state, resource and pipe closure; no answer after cancellation (2.3, 9.3, 9.5) | `kernel/src/sessions.rs`, `kernel/wasm/src/lib.rs`, `kernel/src/openai/run.rs`, `kernel/wasm/wit/world.wit` |
| Unadopted or changed skill text cannot enter a new turn | a reference resolves only from a granted `adopted/` record, successful collect marks changed or absent offers unusable, and `check`, start, new work and child admission compare adoption pins in profile access and the root session record; OpenAI also saves exact tool bytes (9.2, 9.10). The collector and page cannot write approval or access; a host skill-change answer (W-SKILL-CONSENT, Watane v0.2.0-rc.2) approves adoption and a separate `allow` answer grants client access (9.10) | `kernel/src/skill_offers.rs`, `kernel/src/offers.rs`, `kernel/src/manage.rs`, `kernel/src/call.rs`, `kernel/src/profile.rs`, `kernel/src/access.rs`, `kernel/src/named.rs`, `kernel/src/sessions.rs`, `kernel/src/record.rs`, `kernel/src/delegation.rs`, `kernel/src/openai/skill.rs`, `kernel/src/openai/run.rs`, `kernel/src/openai/task.rs`, `kernel/wasm/src/component.rs`, `kernel/wasm/wit/world.wit`, `manager/` |
| A child cannot widen its owner's authority | root access and named profile before load, effective-profile narrowing and depth/live checks at dispatch (9.7); owner, origin and consent checks still apply | `kernel/src/delegation.rs`, `kernel/src/openai/task.rs` (dispatch, the child's start and its one resolution), `kernel/src/openai/skill.rs` (reads from the checked skill snapshot), `kernel/src/openai/run.rs`, `kernel/src/openai/tools.rs`, `kernel/src/named.rs`, `kernel/src/access.rs` (pinned root access), `kernel/src/withdraw.rs` (root cutoff for children), `kernel/src/sessions.rs` (`may_work`: a child's calls checked against its root's access) |
| A runaway agent stops | counters and delegation limits in the kernel (9.7); the OpenAI loop's slots, retries and pauses (9.5) | `kernel/src/delegation.rs`, `kernel/src/openai/` (`run.rs`, `tools.rs`, `task.rs`), `kernel/src/quota.rs` (the slot limits) |
| A repeated call changes nothing | owner-scoped idempotency keys and committed turn result; tool calls retain their own effect keys; no host effect before the durable intent commit (2.3, 7, 9.3) | `kernel/src/sessions.rs`, `kernel/src/call.rs`, `kernel/wasm/src/lib.rs`, `mock/logic/src/lib.rs`; Watane host `agent-tools` |
| An ask shows the tool call that will run | the ask carries the call's own id and input as the adapter read them (4.5, 9.6, 9.8); the host's items carry `tool_use_id` and `expires-at`, and no stdout line passes as a host item (4.5); the kernel reads host items strictly (9.8) | `kernel/src/adapters/`, `kernel/src/broker.rs`, watane `host/src/agent/claude/control.rs` |
| A session allow can be taken back | the kernel holds it, `claude` never gets it as a rule (9.6) | `kernel/src/broker.rs` |
| A session allow covers only what the participant saw | each tool's scope function (9.6): a later call is allowed only when its key, computed afresh from the input that will run, equals a stored (tool, key) exactly; a tool with no scope function (`Task`, `WebSearch`, `mcp__watane__<tool>` until that tool names its key) and an input with a key the function does not know get no key and always ask; file keys rely on the host resolving symlinks first (the kernel reads only the item's resolved `path`, under the record's `folder` from the first `system/init`'s `cwd`, never the input's path; no `folder` or no `path`, no key); a session allow is refused unless its key renders to the `reach` its ask was opened with and an `mcp__watane__` key on `--strict-mcp-config` (15) | `kernel/src/broker.rs`, `kernel/src/sessions.rs`, `kernel/src/record.rs`; watane `host/src/agent/claude/control.rs`, `run.rs` |
| The console has no power a client lacks | its code calls `sessions` and the page-only `owner-reader` of 2.3 as the kernel's page identity (18.1); `owner-reader` supplies a host-verified reader generation, not new session authority. That identity holds no power over profiles or access: the profile manager in the same page reads and proposes only on a lease the participant opened in the app, bound to its page connection, and each change and each allowance takes effect only on the host's answer to a question about exactly it (9.10, "The manager's authority"), so a script in the page or a loopback client acting as it can raise questions, never answer one; its one first-run default, the built-in `scratch` profile for `page` while `access/page` is absent (9.1), grants less than any profile a participant makes (PLAN R-B4) | `wit/world.wit` (staged as `kernel/wasm/wit/world.wit`, 1), `mod.toml`, `kernel/src/lib.rs`, `kernel/src/manage.rs` (the lease check), `kernel/src/access.rs`, `kernel/src/offers.rs`, `kernel/wasm/src/lib.rs`, `kernel/wasm/src/component.rs` (`caller.connection()`, the `manage` export), `kernel/wasm/src/map.rs` (an awaited access question reaches only 9.10's answers), `kernel/src/call.rs` (the call's host passes the host's answers through), `console/`, `manager/`, `ui/` |
| Only the participant gives a client a profile | one writer: `manage`, callable only by `page` on the participant's lease (9.10); a profile is stored, edited, restored, adopted or deleted only on the host's granted item of a `store` or `remove` question about that exact text, and an access entry only on a granted `allow` question whose words the app owns and which names the client and the installation as watane knows them, the profile and its reach (the host ends the question if that installation changes); a client is listed only by its own call; an entry pins the profile's version (its digest and the index's `rev`), and a changed, restored or stale profile allows no new input or launch until a new allow; capacity counts open questions, and a write past 64 entries writes nothing; absent or unreadable entries allow none; adopting an offer writes no entry; `withdraw` refuses new input at once, the kernel's own timer ends the running turns, children included, without the page, and until it completes no session it will end takes new work, a re-allow of the same version included (9.10, 9.7 "Revoking") | `kernel/src/manage.rs`, `kernel/src/access.rs` (pinned entries and profile index), `kernel/src/offers.rs` (adoption and stale state), `kernel/src/withdraw.rs` (grant removal and timer), `kernel/src/named.rs` (the pinned entries read by `start`, `check`, `profiles`), `kernel/src/sessions.rs` (`may_work`: the record's `profile-digest`; the `withdraw` timer), `kernel/wasm/src/lib.rs` (`manage`'s owner and lease check by `caller.identity()` and `caller.connection()`, the access stream's routing), `kernel/wasm/wit/world.wit`; watane `host/` (`agent-access`, `caller.connection`, planned), `app/` (its consent words) |
| A profile or overlay cannot widen what the participant set | compilation and the refuse table (9.2, 11; AGT-F-3, AGT-F-4) | `kernel/src/profile.rs` (also the OpenAI rule names, 9.6), `kernel/src/overlay.rs`, `kernel/src/refuse.rs`, `kernel/src/check.rs`, `kernel/src/access.rs` (pinned versions), `kernel/src/named.rs` (`check` and `profiles` read `access/` first, 9.1), `kernel/src/error.rs` |

Not protected: the page-only `owner-reader` gate is defence in depth whose `owner == "page"` check has no direct host proof yet; the existing native test covers channel naming only (#320 P2.5).
Not protected: the publisher's `dist/site` checkout, including its index, hooks and config, is trusted. Its origin fetch URL may differ from the effective push URL through `pushurl` or `pushInsteadOf`; clients verify the channel signature (17, Release procedure).
Not protected: an unacknowledged detached interrupt may name a reused provider session id after a provider restart; provider ids start again at `p1`.
Not protected: a broken or hostile trusted provider can leave one pending interrupt subtask per failed turn; the kernel does not cap them.
Not protected: after Stop's bounded write times out, a provider that never acknowledges can leave the detached interrupt pending and keep working outside the released slot.
Not protected: a close-time detach racing a fast re-open of the same session can close the newer reader, failing closed until the page attaches again.
Not protected: reader generations rely on host uniqueness across close/open and restarts; each attach rewrites the claim before the page can answer.
Not protected: page-drive and role heartbeats are keyed by session rather than claim. If a watched drive ends but its future remains alive while a newer drive starts in the same instance, an old heartbeat can renew the newer claim until its next checkpoint.
Not protected: `page_drive_finish` reads the claim and
deletes it in two host state steps. A newer claim committed between them can
be deleted by the older finish if the older drive's future stays alive. The
same-session claim check does not make that read and delete atomic; undo
requires a host compare-and-delete or an equivalent atomic claim operation.
Not protected: a host state failure during Stop's heartbeat wait can end the turn `Failed` instead of `idle {interrupted}`. Drive cleanup still closes the turn and releases its slot.
Not protected (agent tools, 6): calls of one tool mod share its instance memory, handles and stored-state quota; Watane host 19.5 and runtime 6.3 set no per-call guest fuel or wall-time limit.

Not protected: if a host `state.put` refuses after an earlier
put in the same async state step, that earlier write may remain staged; a
later successful `state.commit` could make it durable. This requires a host
state refusal mid-step. The older host's whole-invoke rollback promise does
not establish that every refused async put poisons the transaction. Undo:
poison or roll back the transaction on refusal, or ensure the kernel cannot
commit after that refusal.
Not protected: its state steps have this same extra commit
point and inherit the host refusal limit and undo above.

Not protected: an OpenAI session keeps the loop policy stored at its last start
until its next start; an argument rule that an older profile check let through
is still skipped on that session until it is started again. `Name(arg)` has
no second check at run time (undo: re-check stored loop policies on load). Esc on a stale view after the kernel ended a turn can
interrupt the next turn, including its queued input (`interrupt` has no turn id, so the next turn can receive it), or cancel a launch whose folder consent was already granted but whose page has not caught up (`cancel` ends the whole run); `persist: false` is not
built for OpenAI root or child sessions; a message finished between its
transcript write and `response.completed` can be shown after a host restart
yet be missing from model history; after restart, open OpenAI tool jobs are
aborted, except idempotent ones, which run again only at the owner's next message (no reissue
without her call: a turn does not continue by itself); which calls are kept is decided by the
description of the earlier boot, so a toolset that changed a tool's `idempotent` mark or meaning
across the restart has the kept call run again as first described; a
full kernel-facing stream at a launch deadline or an early Claude ending can
lose the reason text, though denial or cancellation is immediate; a
hand-published provider release that bypasses `release.sh` may
trust the dev default `local/agent` (a local mod with slug `agent`), and that
script checks the channel publisher after signing but before a public site push; a late
`consent-pending` is misleading if a wrapped line is forged and the host
check disagrees; a failed
replacement in `MemState` cannot exhibit host rollback; a reused ask id on
the replacement stream gets a second decision; a legacy key without
`launching` that holds a consent or has `last > 0` is interrupted, not
cancelled, by a kernel `interrupt` before initialization; skill outputs have no separate
budget (owner byte quota and `BODY_MAX` bound them); the skill listing is
not trimmed (the owner's own profile); a malformed skill call is answered
before broker rules; a torn wire stamp that still reads as a number can
hide a lost batch in Stage D metrics; the Stage D load
timing window has the measurement limit recorded in 16, Stage D Budget
record; a folder name with bidirectional controls can look
different in the console status (display only; consent is answered in
watane's own window); a picked
folder gives no file-write scope key; an Edit send
refused after leaving the session keeps only the original text, and a reload
while an accepted take's reply is in flight can offer it once more.

**Not protected (continued; earlier accepted limits):** The 32 MiB
reserve is shared, with a bound per call: about 45 owners crossing at once with full open asks can exceed it,
after which the host's 256 MiB state limit can refuse stopping writes. A
256-byte decision `reason` can escape to about 1.5 KiB. An adapter-made
decided ask below quota is stored as given (no adapter currently makes one); past quota, a decision carries the ask's index rather
than its body (9.3). For a moment after `cancel`, the host may run one
more `claude` than the kernel counts (the host's own caps bound it). Past quota, the transcript's
last `turn` entry can trail the record. A deferred `ended` can be finished
`consumer-failed` by the host backstop; `ended` on an older-boot record
remains an accepted limit if the host delivers an item-call stream not opened
in this boot, contrary to R1 (9.3). A part group over 256
parts read mid-group shows one unknown row that can only expire. A failed restart step in `MemState`
can leave duplicate lines on a timer firing (the real host rolls a call back
whole). There is no migration for the changed `allows` shape because nothing
was deployed.

**Not protected (offered skills):** After the participant adopts an
offered skill and allows a client profile that names it, hostile instruction
text in that skill can steer the agent within that profile's tools, folders,
account and consent reach. The kernel validates structure and pins content;
it does not judge an instruction's meaning. The full text is shown before
adoption. A hostile offering mod can fill the 64 kept skill offers in host
order so another mod's adoption reads “no longer offered”. A same-name
offer from another mod can make an adoption stale; it stays stale until the
participant re-adopts, and each referencing client then needs a new `allow`.
An oversized pending skill adoption intent can be dropped after its question
is shown when JSON escaping takes it past the host value limit; a grant then
has no effect (9.10, pending adoption question). The page can learn from a now invalid profile entry's
refusal that its referenced adoption changed; the page already knew that
profile was allowed. Other clients receive the generic changed-profile
refusal when their entry was written by the current `allow` path, which always
records adoption pins (9.10); a legacy entry without pins can still expose the
skill's detailed cause on `start`, `check` or launch (9.2, 9.10).
The collect names no source, so a mod can also offer the old text and keep a
changed answer looking unchanged. A page script or loopback client acting
as the page can show one text in the manager and propose another; the host
question binds the kernel-built local name, digest and byte count, while the
full text is shown by the page. A pending skill adoption whose base check is
digest-only can apply after deletion and recreation of the same name and
text; it stores only approved bytes and grants no client access. A changed
skill remains effective until the next successful collect; an already
running Claude turn or dispatched OpenAI job may finish as in 9.10. A preview
snapshot taken before a host adoption question can temporarily clear a concurrent
`gone` standing; the answer pass recollects, and only approved bytes can run
(9.10, adoption answer pass). A hostile
description can imitate manager words in its own text; host consent words
remain host-owned. Each manager call that collects may make the host receive
and concatenate an unbounded invalid answer before the kernel can apply its
4 MiB aggregate bound; one offerer can also exceed that bound and block all
skill collects without making unapproved bytes run; at that point the call
spends host memory and time
and fails without changing standing. Repeated leased manager calls can
repeat that cost. Watane's per-mod and inbound limits (host 6) bound each
participant device's work, not the kernel's post-collect check.

**Not protected (continued):** Work already compiled when its profile is edited, goes stale or is withdrawn: a Claude turn running on its start's launch flags and an OpenAI tool job already dispatched, and FIFO jobs of a loop stored before stage F on an edited profile, go on to their end (no new input or launch follows, 9.10), except that `withdraw` ends them, in batches (9.10 "The batch": at most 16 turns, or 21 when a batch's first cascade alone passes 16) that the kernel's own timer completes, so ending them all can take several firings; a script in the kernel's page, or a loopback client acting as it (probe `V27`), can at any time ask the app to open the profile manager, and the participant may grant it believing the manager asked; while the participant holds the profile manager open, a script running in its page or a client on the same page connection can read what the manager shows (profiles, clients, entries, offers) and raise questions, so the participant may be asked a question she did not start (the pairing code shows which window asks; a `store` question names the changed fields, not their values, which the manager shows); the manager and the console are documents of one origin, so a script in the console can open or script the manager's window and call through its connection: the connection binding stops a second client (a loopback agent), not a script of the kernel's own origin; such an agent can keep raising `manage` questions, and each of the participant's own `open` calls cancels its question and asks hers, so a loop costs her only refusals, and disabling the client's mod in the app ends it; a script in the page can end the lease or take access away (`withdraw`, `forget`) while the lease is open, never widen anything; a manager action whose answer arrives after the participant pressed Close asks for the clients again, so the closed view gives way to a lease error (`manager/src/manager.ts` line 123, the action crossing Close; it shows an error, grants nothing); a client is its watane identity: an update of the mod under the same identity keeps its entries (as watane keeps its own consents across an update, 8), and a mod that later takes a `local/<slug>` identity a removed mod held inherits that identity's entries, since the kernel hears of no removal (an open question ends at the host; a granted entry stays until withdrawn; binding an entry to an install generation is not designed yet); a superseding `allow` at the host's stream cap is refused `too-many` and the old question stays open (9.10 "Allowing" step 3), failing closed; the participant's own answer to a wide profile, shown whole; a changed offer is seen only when the page collects, and until it does the adopted text she answered for runs (9.10); a same-name offer from another mod can mark an adoption stale, failing closed, and if the first mod failed, it stays stale after that mod answers again until she re-adopts; by offering the old text again, another mod can keep a changed offer looking unchanged, since a collect names no source (AGT-F-2 holds per offered text: the adopted text never changes without her answer); an offering mod's description can imitate manager state in its own text (page spoofing; the app's consent words are host-owned); a hostile offering mod can crowd the 64 offers a collect keeps, shared in local-name order, so another mod's adoptions read "no longer offered"; a pending `store` answer for adoption can apply after deletion and recreation of the same name and text because its base check compares digest but not revision; it stores only approved text, increments revision and grants no access; the judge account reaches any `POST` path of the origin the
participant entered; `claude` itself within its limits; a prompt injection within
what the profile allows; an allowed package-runner word (`test`, `install`, `add`, `ci`, `uv pip`, `sync`, ...) runs the project's own scripts, and an allowed command's own options (`git -c`, GNU `sed`'s `e`) can run others, and so can an allowed first word that the list of 4.1 misses (no such list is complete): inside the shell grant's sandbox (4.2) only, whose allowlisted names can reach loopback, LAN and link-local addresses (probe `V27` breached; the allowlist is the participant's), and only for a profile the participant made or adopted (AGT-F-2) with that allow rule; kept client keys are charged forever (9.3), so owners acting together can fill the kernel's account for good: an accepted limit until a later slice frees kept keys (PLAN); plan usage; another program of the same user
(spec 6); a reader that takes the first of two equal keys would read a stored line `{"i":7,…,"i":4}` differently (every reader here, serde_json and `JSON.parse`, takes the last, and the `i` of a line's place overrides it anyway, 9.4); a duplicate key nested in an ask's `input` is read last-wins, so the ask shows the call that will run only while the host serializes the item itself (watane `host/src/agent/claude/control.rs`, 4.5) rather than passing `claude`'s bytes (the host rule of 4.5 step 4); a checked provider, a trusted holder that forwards every host item, can push its own `ask-resolved` or a false `outcome`, and no rule tells its item from the host's on a `direct: false` stream: the record then shows a decision `claude` did not get, or closes an ask the host still holds (the host denies it at its `expires-at`), the record only, since no tool runs because of it (the kernel's answers reach `claude` only through that provider, which may deny any call anyway, 10); a check whose hook times out: `claude` starts its hook timer when it writes the line, a little before the host pushes the item, so an answer that lands in that gap is recorded (`answered`, `none`) while `claude` already blocked the tool, the record only (the checked provider answers 2 s before its deadline, 10, so only a stuck provider reaches it); at the kernel's own closing steps (`cancel`, a Claude `interrupt` before `initialized`, R4, the provider event pipe closure, 9.8 rule 4) the decision can differ from what `claude` did: a pending answer is recorded although the request might not have applied or the checked provider might have held it (an `allow` the judge never cleared, while no tool runs, as the process or stream is gone), and an open check is recorded `deny, by: kernel` although the provider's `none` may have reached the host, and the tool run, with its `answered` item lost at the stream's end: the record only; a Bash session allow holds the text of one command, and that command can reach other files after an allowed `cd` or a change to a file it reads (inside the sandbox, 9.6); a `WebFetch` session allow on a host also reaches the same host with or without `www.` when the allowed server redirects there (`claude`'s own redirect rule, 9.6). The subagent slash-prompt probe `V26` held and the shell network probe `V27` breached (16).

**Not protected (continued):** A refusal reason may name the profile's refused
rules to the root session; an oversized refusal is replaced by one fixed row
at the 64 KiB task-output bound. Integers above 2^53
in field digests compare as RFC 8785 doubles; the grant still binds exact profile bytes and the only accepting fields mean no limit at that size. If storage keeps failing while a withdrawal is pending, its zero-delay firing can keep retrying the first item and delay later withdrawals; this takes both a storage error and a withdrawal. An existing child whose delegate profile goes stale can still take input while its root remains fresh; 9.7 checks children through their root, while new child admission checks the delegate's stale flag. A storage failure while the kernel writes a profile the participant granted (a `store` answer, 9.10) is not reproduced by any test: it needs a storage error at that moment.

**Known limit:** Host 19.7 uses `gone` for consent withdrawal and other
provider-stream endings. The console displays “Connection to Claude Code ended”
and keeps the transcript through the last finished message.

## 15. Provides and needs

Realises: – (what watane's host gives the layer, and what it needs from it)

Watane 0.2.0 provides the existing host imports of 2.1: per-task state and explicit
commit, cancellation, typed refusal, durable timers, Claude session
resources, account-bound HTTP, toolset resources and app access questions.
Watane v0.2.0-rc.2 supplies W-SKILL-CONSENT for skill adoption and deletion.
The canonical WIT files are `host/wit/v0.2.0/host.wit` and `accounts.wit` in
Watane. No host 0.1 stream, HTTPS-stream, request table, sink callback or
hand-off is required. Pkg links the 0.2.0 imports by the installed mod's
grants and dependencies; the kernel's exported sessions and the providers'
exported sessions use the exact 2.2–2.3 WIT. The host still owns process,
credential, origin, folder and consent boundaries (14). The app shows and
withdraws the same participant decisions of 8. The kernel, providers and
scripted mock move together to the 0.2.0 ABI; a 0.1 client must upgrade its
import, and there is no alias that silently translates it.

## 16. Test plan

Realises: – (how each requirement is tested)

**Async-first cases.**

1. `ac1_host_02_abi`: component WIT links only host 0.2.0 imports,
   with no removed streams, HTTPS-stream or callback export; typed host
   refusals propagate through the kernel/provider errors.
2. `ac2_allocate_then_drive`: native start/say perform no host effect;
   drive commits intent before a provider or account request, and only one
   drive owns a turn. A concurrent attach, answer and Stop can run while it
   awaits. Dropping drive interrupts and stores one terminal turn.
3. `ac3_replay_live_order`: attach during a commit gives each entry once,
   then `synced`, then committed live events in order; a refused attach emits
   one in-band error; a dropped reader ends only that attachment.
4. `ac4_role_turn`: an allowed tool-less role returns text plus session id
   and monotonic turn number. Repeated key returns the stored result;
   not-allowed, refused, unavailable, failed and unreadable are distinct;
   dropping its awaited call cancels its backend turn.
5. `ac5_kernel_limits`: both backends stop on the kernel-owned deadline and
   step cap with `turn-deadline` or `model-steps`; Stop cancels either
   backend even while it awaits consent, judge, model or tool work.
6. `ac6_mock_c5`: the mock exports the same 0.2.0 sessions WIT, direct
   attachment and role turn, with no subscription or real provider.

The numbered cases below test the product outcomes (ordering, privacy, restart,
consent) through the async-first cases and the 0.2.0 pipes; none of them asks
for the removed 0.1 host streams or callback exports.

Integration tests are modules of one binary per subsystem
(`<sub>/tests/it/<file>.rs`). The kernel crate is tested with `cargo test` in
`kernel/` until the WASM wrapper exists (then `watane-dev test`); the
providers with `watane-dev test`; the console with `npm test` in `console/`
(18.7).

| Kind | What |
|---|---|
| Probes | `proto/claude-probes/probes.py` and `proto/agent-spike/chatgpt-probes.py` against the real programs, rerun after each `claude` update and before raising the minimum version |
| Golden fixtures | recorded stream-json per `claude` version; recorded Responses streams; each mapped to entries and updates, compared to a stored result |
| Fakes | dev's fake `claude` (scripted lines, asks, checks, a hook that errors or times out, a crash) and scripted Responses server (checks every request body, answers errors and usage limits); the same server also serves a judge origin: it counts every request it receives and plays a judge that answers safe, unsafe or unsure, is down, slow or unreadable, or answers a redirect (the "scripted judge server" of cases 25, 32, 33) |
| Hostile | one test per boundary of 14, as the attacker it names (the adversary step of a slice) |
| Load | a slow test per stage (17): the stage's fakes at the load of its budget row, p95 measured against the budgets of 17, recorded in `NOTES.md`, "Budget record" |
| Crash windows | kill the host at named points (after commit, before effect; mid-batch; mid-step) and restart for real; count effects, not return values |

**Probes named here.** These ids are probe ids, not watane's `V<n>` goals
of `spec/VISION.md`. Their results are records, in `NOTES.md`.

| Id | What it checks |
|---|---|
| `V6` | the cost of one item through watane's call path: with no write, and with one state write (one full fsync); it is why 9.4 writes once per finished entry, never per delta |
| `V7` | latency of one judge check (`pre-tool-check`) on a real judge account |
| `V8` | the three layers (host stream, a mod consumer, a page consumer): order, delay and the cost of one fsync per commit (7, N4) |
| `V26` | whether a subagent prompt that starts with `/` runs a skill (14) |
| `V27` | whether the shell grant's sandbox blocks loopback (14) |

**Cases** (the research's recurring ones first):
1. An orphaned tool call is repaired before the next request; a result
   without a call is dropped.
2. Each request of an ordinary step extends the previous one without moving
   its prefix (cache). Trimming by the body budget, a compaction and a summary
   restart each start a new prefix, once; the request after it extends that
   one. `instructions` are byte-stable through all of them (three tests: one
   per kind of new prefix).
3. A Responses stream that ends without `response.completed` is an error.
4. A usage limit from the 429 body and from `response.failed` gives one
   `paused {until}`.
5. An unknown stream-json line becomes an `unknown` entry; the session goes on.
6. `attach(after)` returns exactly the later entries, then `synced`, then
   live; a second attach ends the first with `replaced`.
7. A failed batch is redelivered once with the same numbers; the consumer
   drops the duplicates.
8. A retried `start` with the same key makes one session; after `delete` the
   key still returns the old result.
9. Two answers to one ask: only the first counts; an answer after the turn
   ended is refused.
10. A hook callback that errors and one that times out both stop the tool.
11. `say("/x")` is refused; `compact` works.
12. A subagent with `permissionMode` is refused; depth 0 removes `Task`.
13. An `init` with an extra plugin, tool or MCP server is a `mismatch`.
14. An `initialize` answer without `hook_on_failure_supported` is a
    `mismatch` when `pre-tool-check` is set.
15. A check answered `allow` is refused; `none` leaves a `dont-ask` mode
    denying.
16. `updatedInput` on a non-question tool is refused.
17. Each launch field: a value outside its grammar is `bad-launch`; a
    flag-like value stays one argument.
18. Each protected path is denied, also through a symlink and in another case.
19. The account binding of `openai` and of `judge`: every other host, path,
    method, header and a redirect is refused before a byte leaves.
20. A timer due during downtime fires after start; a firing for a cancelled
    id is ignored.
21. Kill after the commit of a request and before its effect: the effect
    happens once after restart.
22. After a restart, an idempotent job runs again under its key; a
    non-idempotent one gets `aborted`. (OpenAI: the turn becomes `unknown`
    with the idempotent calls kept; the owner's next message reopens the
    toolset and runs them again under their keys in her call, before the
    request, 9.5 "After a restart"; the restart step under any origin makes no
    toolset call.) A durable pause can resume when the host
    resolves the firing to its bound owner. A missing, kernel fallback or
    foreign origin stops locally, including for a timer armed through a
    front mod. No model request, toolset operation or consent follows.
23. On OpenAI a step at the profile field `max-turns` that calls tools gets
    one tool-free summary and reports `model-steps` when the cap stops the
    turn. A step at `max-tokens` dispatches no calls, and the tool-error
    cap aborts remaining work. Verify streak reset on success and all
    counters reset on new input. On Claude a native max-turns result and
    idle report `model-steps` without a summary; `max-tokens` and
    `max-tool-errors` are refused. Verify stage D's OpenAI usage sample
    and stage F's Claude end-of-turn sample or meter clear. A profile
    with `max-tokens` whose response lacks token counts fails the turn
    `usage-unavailable`; a denial counts in the tool-error streak.
24. An OpenAI root starts two named children; an unnamed profile, a
    grandchild, a third live child at a cap of two and a widening profile
    get the expected refusal fields. Successful dispatch commits one
    child link and gives exactly one terminal output. The owner can open
    each child's transcript after reattach, a different owner cannot.
    Cancel the root with two live children and see both stop. Restart
    with live children, including one paused, and see `aborted` calls,
    retained links, and no child or parent resubmission or late output. An owner input may
    continue a session under R5 without rejoining an old call. An
    `interrupt` of a live child resolves the parent's call `interrupted`,
    and a `cancel` or `delete` of a live child resolves it `aborted`. A
    toolset that describes a function named `task` in a root that names
    delegates is refused on `toolsets` before any request; in a session
    without delegates the name is free (and `skill` is free without effective skills).
    A root that stops at a limit with a live child interrupts that child.
25. A judge that is down, slow, unreadable or without an entered key
    denies, and so does a score in the unsure band (between the page's
    thresholds, 10); 3 denials in a row interrupt the turn.
26. An overlay that widens anything is `refused`, naming each field.
27. `unqueue` of an input a turn already took is `unknown-input`; the turn
    is not changed.
28. A session allow answers the next matching ask; after `take-back` the
    same call asks again; `claude` never received the rule.
29. An ask entry carries its tool call id, input and `expires-at`; the host
    denies it at that time.
30. An attach mid-message shows that message once, whole, from its entry;
    no delta of it is shown. An attach with more than 128 entries or 2 MiB
    behind is `behind`; paging with `read`, then attaching, misses and
    doubles nothing. Streaming a turn writes state once per finished entry,
    never per delta (count the commits).
31. Every turn-state change reaches an attached stream as a `turn` update,
    in order, also `checking` and `consent` (stage B has neither: C adds
    `consent`, E adds `checking`, 17).
32. A mod that is not the kernel calls a provider's `sessions.start` or `say`:
    `not-owner`; no request with `account: "judge"` leaves (counted at the
    scripted judge server), and no verdict reaches the caller; the same for a
    mod `local/agent` and a mod with slug `agent` from another publisher.
33. The judge binding: another caller, `GET`, another origin, an origin not in
    `[http]`, userinfo, `:443` or upper case forms, an `account` other than
    `openai` or `judge`, and a redirect are each refused before a byte leaves;
    a removed key gives `no-account`.
34. (9.4) An entry of 3 MiB is stored as `part` entries of at most 256 KiB;
    `read` forwards and backwards, and attach, each make progress and give it
    back byte for byte; `attach` with an `after` inside the group starts at its
    first part, and `read` takes `after` as given and still makes progress.
35. (9.3) An input over 256 KiB is `too-large`; the 33rd queued input, or one
    that takes the queue past 2 MiB, is `queue-full`; with every record field
    at its cap the record stays under 512 KiB; the 65th session allow is
    refused and its ask stays open.
36. (3) A consumer that answers `defer` gets the same batch, same numbers,
    after `resume` and nothing before; two defers never end the stream
    `consumer-failed`; the deferred call's pushes and writes are gone; a
    deferred host stream stops reading its source. The kernel, outside an item
    call, closes a full owner stream `lagging`, and a reattach misses and
    doubles nothing.
37. (10, outcome 5) With the workspace consent pending, the scripted judge
    server counts no request; refused, it never counts one; once held, the
    first request comes after `initialized`. `start` returns before any
    verdict.
38. (10) A judge slower than the deadline: the timer denies; the late verdict
    changes nothing; no input reaches `claude` (fake) before its safe verdict,
    and an unsafe verdict on a later input (not the launch, step 4) ends the
    turn `idle {failed {judge}}` while the `claude` stream stays; the next input with a safe verdict reaches `claude`.
39. (9.5) A response with 33 parallel calls: at most 16 jobs, and at most 8 of
    one session, are open at once; every call gets exactly one output; a model
    request of another session still starts; after a restart the slot counts
    start from zero.
40. (9.5, case 2) The three tests of case 2: trimming by the body budget, a
    compaction and a summary restart each start one new prefix; the trimming
    test says: the next 3 requests extend the trimmed one.
41. (9.4) `read` with `before` gives the newest page first; paging back to
    index 0, then attaching after the newest index shown, shows every entry
    once; `last` is the high-water index.
42. (10, 14 "Safe" cannot widen the mode) A checked session in `manual` mode;
    the fake `claude` raises an ask and the scripted judge answers safe. The
    provider sends `claude-session.answer` only for `deny`; the safe ask
    reaches the owner unanswered, and the tool runs only after the owner's
    `allow`. Unsafe, or the deadline, gives `deny`.
43. (10, outcome 5) With the workspace consent pending, (a) `interrupt` with a
    replacement and (b) `interrupt` then `say` each leave the scripted judge
    server's count at zero until `initialized`; with the consent refused or
    withdrawn, a later `say` never reaches it; every input a `say` gives
    before `initialized` is judged after it, in order.
44. (10) The scripted judge answers a score at or above `unsafe-at` (and,
    in a second test, one in the unsure band), in System One's shape, then ends its stream normally: it counts exactly one request,
    and the check is answered `deny`. A new attempt starts only after an error
    or an ending with no readable verdict; the first readable verdict, or the
    timer, is final.
45. (2.1, 7, 3) An idle line with one queued input arrives while the owner
    stream is full; after `resume`, the fake `claude` received that input
    exactly once; a `timers.cancel` in a deferred call is dropped with it and
    made again on redelivery.
46. (10) Two checked sessions with the same `on`: each keeps its own deadline
    timer `judge/<own stream>/<on>` and its own verdict.
47. (10) `interrupt` drops every input still waiting for its verdict or for
    `initialized`, and a later verdict for one sends nothing; a second
    `initialized` on a stream changes nothing.
48. (9.5, AGT-F-55) One owner that asks for more than half of each slot kind
    gets 4 provider, 4 request and 8 job slots at most, and another owner's
    work still starts; a consumer that defers cannot spin: its `resume` in the
    deferring call is dropped. Every model request is dispatched under its
    session owner's origin or left unsent (the r5 assertion, checked over each
    host call in the test): with every request slot held, a turn's request
    after its jobs, after a job the FIFO started in another owner's call, or at
    a `retry` sends nothing in that or any other owner's call, and the turn
    stops `idle {stopped {limit: busy}}`; the owner's next `say` sends it, with
    the step's outputs, in her call.
49. (9.4) Paging backwards with `read` through a 3 MiB entry, with pages that
    end inside its part group, joins it whole, byte for byte.
50. (10) `start` with the consent pending, `interrupt`, `say X`; after
    `initialized` the judge answers input/2 safe at once and the launch late
    (and, in a second test, unsafe): X reaches the fake `claude` only after the
    launch's safe verdict, and never after an unsafe one. A refused
    `timers.after` for a judge call denies that `on` at once.
51. (3, 9.4, 10) The owner stream ends mid-deferral: upstream resumes and
    nothing is lost from the transcript. A page that stops reading: `lagging`
    after 10 s, ended by the host, and a reattach misses and doubles nothing;
    a page that takes a few items and then stops: the same, and the Claude
    session and its deferred upstream stay alive;
    the `ended {replaced}` of an old owner stream leaves the new one live. A consumer that
    never resumes: `consumer-failed` after 5 minutes. A checked provider whose
    downstream ends cancels its `claude` stream.
52. (9.5, 2.3) A `start` or `say` when the owner holds 4 provider streams, or
    all 8 are held, is `busy` and does not wait; a Claude session idle for 10
    minutes releases its stream (the `idle` deadline, 9.3, set when a turn ends
    idle, cancelled by `say`), and the next `say` resumes it with `session
    {resume}`; with `persist: false` that `say` continues as for
    `resume-lost`. After `busy` (or `queue-full`), a retry with the same key
    succeeds once a slot is free (9.1). A `task` child refused `busy` gets the
    output `{"err":{"code":"busy"}}` (stage F). A waiting `task` holds one
    live association and no stream slot; verify child requests and jobs
    use the root owner's caps and completion removes the association once.
53. (9.3) A client key over 256 bytes and a `rename` over 256 bytes are
    `too-large(256)`; the 65th session allow is `too-large(65536)` and its ask
    stays open; a session at 16 384 chunks ends its turn `stopped {limit:
    quota}` and new input is `quota`.
54. (9.5, P07) After a compaction, the next request's `input` starts at the
    compaction item; after a summary restart, at the summary; the wire chunks
    before `active` are gone; a session of 1 000 steps reads, per step, bytes
    within 10% of one of 10 steps (state bytes counted).
55. (9.1, 9.4, P08) Appending a 4 KiB entry to a transcript of 10 and of
    10 000 entries rewrites at most 64 KiB + the entry; an entry of 100 KiB
    has a chunk of its own; earlier chunks are never written again; `read` and
    attach give back every entry once across chunk ends.
56. (9.1, 9.4, P09) An item call carrying only a delta reads `stream/<id>` and
    `live/<session>` and nothing else, and writes nothing (count the reads and
    commits); after a restart, the first call that reads a session's record
    (running or idle) leaves no `stream/` key or `live/` key of that session
    from before the restart.
57. (9.3, 9.5, 9.6, 7, P10) One session with an open ask, a retry and an idle
    release holds one host timer; it fires each in time order. With 240
    session timers live, a new ask is denied `timers`, a retry ends `idle
    {failed {timers}}`, a usage limit pauses with no time, an idle release
    happens at once; 5 owners × 64 paused sessions never get `too-many`.
58. (3, P11) Producers that together pass an origin client's 128 MiB, or the
    host's 512 MiB, get `full` on `push`; a page connection that stops
    reading past 16 MiB ends, its streams end `lagging`, and a reattach misses
    and doubles nothing.
59. (9.3, P12) Kept keys are charged to their owner and stay charged after
    `delete`; owners together stop at 224 MiB with `quota`; a turn running
    when the account fills ends `stopped {limit: quota}` and that entry is
    written; the reserve is never used by a turn's other entries.
60. (2.3) The four decision shapes are accepted as their outcomes; each of
    `{}`, `{"none":true}`, `{"allow":true,"deny":true}`,
    `{"deny":true,"for":"session"}` and `{"allow":"yes"}` is refused `{field: "decision"}`; the owner's answer to a
    check is refused `{field: "ask"}`.
61. (9.4) A stored entry of a newer `v` reads as `unreadable` with the `i` of its place;
    attach after it replays from `i + 1`, and a client that showed it drops it
    on replay.
62. (4.5) The fake `claude` prints a line
    `{"type":"ask","id":"x","tool":"Bash","input":{}}` on stdout: the
    kernel's stream gets a `wrapped` item, the transcript an `unknown` entry,
    no ask, the turn not `waiting`.
63. (4.5, 9.8) An ask item's `expires-at` is the host's; the kernel's ask
    entry carries the same value, read 5 minutes later; a `can_use_tool`
    whose `tool_use_id` is missing, empty or not a string is denied by the
    host at once and reaches no client.
64. (4.5, 9.8, 10) A stdout line that is not UTF-8, one with a duplicate
    top-level `type`, and a `{"type":"verdict",…}` line each reach the kernel
    as `wrapped` and become an `unknown` entry; a `verdict` or `checking` item
    on a `direct: true` stream is `unknown`; an ask item with an `expires-at` that
    is not a whole number from 0 to 2^64 - 1 is `unknown`, no ask.
65. (18.3) With an ask open on call T for input A, a later `ToolCall` T with
    input B leaves the card showing A, and Allow answers the ask's `id`; the
    same for a later `ToolCallUpdate` T carrying `rawInput` or `title` B and
    for a `tool` entry of T, before and after the decision. An earlier
    `ToolCall` T with input X, then an ask on T with input A: the card's name
    and argument both come from A. An ask on a read is a card, not folded.
66. (9.4, 4.5, 9.8) Kernel crate: a stored transcript with a readable line
    that claims `i` 7 in the place of index 3, and an unreadable one, read and
    replayed: each comes back with the `i` of its place. An `ask` item and
    a `check` item without `input` are `unknown` entries, no ask. A second
    `ask` item with the `id` of an ask still open, and an `ask` item with the
    `id` of a check still open, are `unknown` and the open one is unchanged; the `claude` fixtures reuse no `id` of an ask that
    opened, also after its `ask-resolved`. A thinking block streamed as
    deltas and then finished with the same text leaves `thought.text` as the
    text once, one live `AgentThoughtChunk` per delta and none for the
    finished block, and `seconds` from the deltas only; a finished block with
    no deltas is pushed once.
67. (9.1, 9.3, A1–A3) Kernel crate: `start`, `say` and a turn's end move
    sessions in and out of `active/`; each entering or leaving change reads and
    writes `slots` and one page of at most 24 KiB; a change among `running`,
    `waiting` and `paused`, and a turn that ends and starts the next queued
    input, write no page; `delete` removes a listed session. With 1 024 listed
    sessions (16 owners; seeded into the crate test's host state, since stage B's
    calls cannot list that many: provider slots, 9.5), a `start` or `say` that would add one is refused
    `busy`, its message names the cap, and it does not wait; a leaving session
    frees room for the next.
68. (2.1, 9.3, G1, R1–R3) Kernel crate: after the host's generation changes, the
    first call (not an item call on a stream) zeroes the stream slot counts,
    keeps `timers`, sets `restart`; with 1 024 listed sessions (seeded into the crate test's host state, as in 67), firings of
    `restart` step one session each, in at most `A + 1` calls for `A` stale
    sessions, each reading at most 96 KiB of pages plus that session's step
    (count calls and state gets); no call lists keys. A second boot change
    during the pass starts again from page 0. With no call after a start, no
    session changes; a step reads and writes no more than `interrupt` of that
    session or one step of 9.5 (17), whichever applies, plus its page.
69. (9.3, 9.4, 18.5, R4 Claude part, R5) Kernel crate with the fake `claude`:
    after a restart a `running` or `waiting` Claude session becomes `unknown`
    (a `turn` entry, pushed), its open asks are denied `by: kernel`, reason
    `restart`, it leaves `active/`, the queue is kept, and no `stream/` or
    `live/` key of that session from before the restart remains. A tool call streamed without a `tool` entry gets none. `say` on an `unknown` session starts a resumed turn; a refused
    resume gives `resume-lost`; with inputs queued, the new input joins the end
    and the oldest starts.
70. (9.5, R4 OpenAI part) Kernel crate with the scripted Responses server:
    after a restart an OpenAI session `running` in `requesting`, `ready`,
    `retrying` or `tools`, or `waiting` (its asks denied `by: kernel`, reason
    `restart`), becomes `unknown` with its loop `idle`: every open
    job and every `pending` call gets `aborted` except the allowed calls of an
    idempotent tool, kept as `reissue` (case 22), the `retry` deadline goes, it takes no request slot and no FIFO
    place, and the step (in the pass, under another owner's call, or in the
    owner's own, R6) makes no model request, toolset operation or consent; a
    `stopped {quota}` that recording the aborts gives stays, with no request;
    the owner's next `say` sends one request, in her call, with the aborted
    outputs (when calls are kept, it first reopens the toolset and runs them
    under their keys, and the request follows their outputs); a `say` that finds no request slot is refused `busy`, queues
    nothing, and nothing is sent for it in another owner's call. `paused`
    sessions (either backend) are unchanged, their deadlines and timer kept.
71. (9.3, R6) After a restart, each of `attach`, `read`, `say` and `answer`
    on a session of an older boot does its restart step first, in the
    same call, and acts on the new state (an `answer` to an ask the step denied
    is refused `{field: "ask"}`); the pass then skips that session.
    `list` over such sessions reads no extra record, reports `unknown` for a
    `running` or `waiting` one of either backend, and writes
    nothing.
72. (9.4, 9.8) Kernel crate: an `ask` or `check` item whose `id` is not a
    non-empty string (`7`, `null`, `""`), one whose `input` is missing, `null`
    or not an object (`{}` is an ask), and one whose `expires-at` is negative,
    fractional, `5.0`, `1e3`, past 2^64 - 1, a string or `null`, are each an
    `unknown` entry, no ask. A line with bytes that are not UTF-8 is `unknown`
    with `raw` holding `\xNN` for each such byte, trimmed. A line with a
    duplicate top-level key is `unknown`. An `ask-resolved` with an unknown or
    missing `by` is `unknown` and the ask stays open, so a later `expired`
    gives its `by: host` decision; with `by: answered` it closes the ask
    with the pending answer as its entry when the kernel answered it itself
    with that outcome, and gives the decision
    entry from `outcome` otherwise (`by: checked` on a `direct: false`
    stream, else `host`); a missing or bad `outcome`, `none` on an ask or
    `allow` on a check is `unknown`. An `ask` or
    `check` whose `tool` is not a string is `unknown`. A part group whose joined
    whole is of kind `part` reads as `unreadable`.
73. (9.3, 9.4, 9.8 rule 4, 4.5) Kernel crate, with the fake `claude` or
    fixtures: in each, exactly one decision entry per ask id. (a) Direct
    mode: the owner's allow, then `answered allow`: one `allow, by: owner`
    entry. (b) Checked mode: the owner's allow, then `answered deny`: one
    `deny, by: checked` entry. (c) A pending answer, then `expired`: one
    `deny, by: host, reason: expired`. (d) `expired` carrying an `outcome` is
    `unknown`, the ask stays. (e) A check, no answer, host `expired`: one
    decision, and a later `answer` is `unknown-ask`. (f) The provider
    stream's `ended` with one open ask and one with a pending answer: two
    decisions, `deny, by: kernel, reason: ended` and the pending answer. (g)
    `cancel` and the restart step with the same two asks give the same two
    kinds. (h) The cap: with 64 open asks and checks, a 65th is denied at once,
    `deny, by: kernel, reason: busy`, its ask and decision entries written in
    that call and a `Request::Answer` deny sent; it never opens, a later
    `ask-resolved` of it is `unknown`, and the stream's `ended` then writes 64
    decisions. With 64 pending answers the owner's `answer` is refused `busy`.
74. (9.7 "Revoking", 9.1) Kernel crate: an owner starts a session on
    profile `p` and queues one input; then `p` leaves `access/<owner>`. `say`,
    `interrupt` with a replacement, Continue on an `unknown` session and
    `answer` with `allow` are each refused `{field: "profile"}`; the turn's
    end starts no queued input and the queue stays; a `resume` deadline
    leaves the turn `paused` with no time and sends no request (the OpenAI loop's `resume`, 9.5); `read`, `answer` with `deny`,
    `cancel` and `delete` still work. An unreadable `access/` value acts as
    an empty one.
75. (9.8) Kernel crate, adapter: an `Edit` ask's `toolCall` has `kind: edit`
    and its diff (`Write` and `MultiEdit` likewise, each other tool its kind
    and no `content`); a second ask or check on the same call with another
    `tool` or `input` is `unknown` and the open one is unchanged; the same
    `tool` and `input` is an ask; after the open one is resolved, another
    input is an ask again.
76. (9.3, 9.8 rule 4) Kernel crate: the provider event pipe closure on a
    `running` or `waiting` session closes each open or pending ask (the two
    decision entries of case 73 (f)) and then ends the turn `idle {failed
    {error: provider-ended}}` in the same call: exactly one `turn` entry
    after the decisions (no `turn` entry for `running` between them), the
    push of that turn, the session out of `active/` (no `active-page`), and
    no `idle` deadline. Past the owner's quota the same: one `turn` entry
    and its push. A queued input does not start: the queue keeps it and no
    `Request::Turn` is sent; the next `say` starts a turn with the oldest
    queued input first (the new one joins the queue), sends `Request::Turn`
    with `resume: true` (`persist: false`: `resume: false`) and opens a
    provider stream; with no queue, that `say` starts a turn with its own
    input. On `idle {completed}`, `unknown` and `resume-lost`, `ended`
    leaves the turn as it was and writes no `turn` entry; it still frees the
    stream's slot and keys.
77. (9.3 "Past", 9.4 "The short decision") Kernel crate: with the
    account at the ceiling (account plus reserve), each of `cancel`,
    `interrupt` without a replacement, a provider item that ends the turn
    `stopped {limit: quota}` (and sends provider `interrupt`) and a provider
    stream's `ended` succeeds, ends the turn, frees what it holds (the
    provider stream's slot and keys, the session's timer) and charges what it
    wrote to both accounts and the record's `bytes`; `say`, `start` and
    `rename` still fail `quota` there. Past quota every decision these calls
    write is short (`id`, `kind`, `ask-i`, `decision`; no ask fields), and
    its `ask-i` names the ask entry of the same `id`; with 64 open or pending
    asks whose ask entries are each over 100 KiB, a closing call past quota
    writes under 1 MiB of entries in all. Below quota the decisions repeat the
    ask, as before; a call that crosses the cap writes the decisions after
    the crossing short.
78. (9.10 "One writer", "The manager's authority", 14 "Only the participant
    gives a client a profile", "The console has no power a client lacks")
    Kernel crate, fake host: each `manage` function called as `local/c`,
    `pub/c`, `agent:h` and `host` is `not-owner` and reads and writes
    nothing; as `page` with no lease, every function but `open` is
    `not-owner` and reads nothing (no profile text, index, client list or
    offer reaches the caller); `open` raises one `manage` question and
    writes no lease; the fake host's granted item writes the lease bound to
    connection `k1`; then the same calls from connection `k2` (a loopback
    client acting as the page) and with `caller.connection()` `none` are
    `not-owner`, from `k1` they run; after the lease stream's `ended` they
    are `not-owner` again. An `open` from `k2` while `k1`'s question is
    open cancels it and asks for `k2`; `k1`'s `open` then asks for `k1`
    again, each question with its connection's pairing code; a granted `k2`
    question replaces `k1`'s lease; `close` ends the lease. Pairing, on a
    fresh connection `k3` with no question or lease: `open` returns a code
    of 6 base32 characters, the fake host's `manage` question for `k3`
    shows a code, and the two are equal to each other and to the first 6
    characters of the base32 SHA-256 of `k3`'s id, while `k1`'s code
    differs; a second `open` from `k3` asks nothing and returns the same
    code. Across every `sessions` call, timer firing and stream item but a
    question's answer, no write touches
    `profile/`, `profiles`, `access/`, `access-fields/`, `access-ask/` or
    `manage-lease`; the `offers` collect may update an adopted profile's
    `stale` and `gone` flags in `profiles`, never its text or a grant; a
    failing offering mod is omitted and its adopted profiles become
    "no longer offered"; only a host-level collect error changes no profile,
    offer or access entry;
    `profiles` and `check` by `local/c` add it to `clients`
    once, by `page` and `agent:h` never, and not past 64.
79. (9.10 "Profiles", "The answers") Kernel crate, lease held:
    `put-profile` stores nothing and raises one `store` question whose
    text is the reach and "Changed: {fields}" (or "New profile"); only its
    granted item writes `profile/<name>` and the index; a refused or
    cancelled end writes nothing; a granted item after another answered
    `store` moved the digest off `base` writes nothing; `delete-profile`
    raises `remove` and deletes only on its granted item, and is refused
    while an entry, a question or a `withdrawing` item names the profile; a
    `store` at 256 names is refused, and its granted item at 256 writes
    nothing.
80. (9.10 "Pinned entries", 9.7 "Revoking") Kernel crate: `access/<c>` as an
    array of names, with a string element, with a digest of 63 hex or upper
    case, allows none; with the stored profile's digest it allows the name.
    After an answered `store` changes the profile, with no new answer: new
    input on a session started before (`say`, a replacement, R5, a queued
    input at its turn's end) is refused "changed since the participant
    allowed it", `profiles()` leaves the name out, `start` and `check` are
    refused; its running Claude turn and a dispatched OpenAI tool job go on
    to their end; a later launch after an idle release, an OpenAI step that
    reads the profile and a `task` admission on it are refused or end the
    turn with that reason, and none launches the edited bytes. After the answer for the new digest that old session's new input stays refused and
    a new `start` passes. Restore (AGT-F-56: any change needs a new
    allow): with the entry pinning version (d1, rev 1), an answered `store`
    of d2 and then an answered `store` of the d1 bytes again (rev 3): the
    entry does not hold, `say` on a d1 session, `start`, `check` and a
    launch are refused "changed since the participant allowed it",
    `profiles()` leaves the name out, the manager shows the entry
    `changed`, and `allow` asks (its question names no changed field);
    only after its granted answer do `start` and that d1 session's `say`
    pass. The same holds when the entry was first moved to d2 by an allow:
    the restore of d1 is refused until a new allow.
81. (9.10 "Allowing", "The answers", "Questions", "Field digests") Kernel
    crate: `allow` writes no entry and makes one `ask(allow)` request after
    its writes; the fake host's `{"type":"granted"}` writes the entry and
    its `access-fields/` key; a refused or cancelled end, any other item
    body, a granted item after the profile changed, after `withdraw`, or for
    a stale profile, writes none; `allow` for an identity not in `clients`
    is refused `client`; a second `allow` while one is open asks nothing; a
    third open question is `busy`; an `allow` for a newer digest cancels
    the older question. Capacity: with 63 entries, two `allow` questions for
    new names: the second is refused "64 profiles"; with 64 entries an
    `allow` that replaces an entry's digest asks and its answer replaces in
    place; a granted append found at 64 writes nothing. Supersede at the
    cap: with 63 entries and an open `allow` question for a new name `n` at
    (d1, rev 1), an answered `store` of `n` (rev 2) and then `allow(c, n)`
    asks, is not refused "64 profiles" and is not `busy`; in the one call
    the d1 question is cancelled and its keys deleted, and `access-asks`
    holds one question for `n`; its granted answer appends the 64th entry,
    and a further `allow` for another new name is refused "64 profiles".
    The second question for a profile whose `model` changed and which wrote
    out `"backend": "claude"` (9.2's default for an absent top-level
    `backend`) names `model` alone; for one whose `subagent-limits` changed
    from `{"live": 2}` to `{"live": 2, "depth": 1}` it names
    `subagent-limits` (no nested default); both computed from
    `access-fields/` and the stored profile with no earlier text kept.
    Restart: with two open questions, a `manage` question and a lease, a new generation's first
    call deletes their keys, `access-asks` and `manage-lease`, and a new
    `allow` asks again.
82. (9.10 "Withdrawing") Kernel crate: the test seeds `local/c` with 20 running roots of `p`
    (two with 3 live children each) and 2 of `q`; `withdraw(local/c, p)`
    refuses `say` on every `p` session at once, ends its first batch as 9.10 "The batch" states (16 turns,
    the children of its cascades counted, no cascade split), returns the rest and sets `withdraw`; the page makes no other
    call (closed); the timer's firings end the rest, the total ended equals
    the `p` roots and their live children, `withdrawing` is empty and
    `withdraw` not set again; the `q` sessions run on; a child of an idle
    `p` root whose delegation resolved and that its owner gave a running
    turn is ended too. A restart between firings: the pass and the next
    firing finish it. A granted `allow` for the pair while it is in
    `withdrawing` leaves it: every session that existed at the withdrawal
    still ends, and a session started after it is not ended. Same-digest
    re-allow between batches: after the first batch, a granted `allow` of
    the version `p` had; then an old `p` root not yet ended is refused
    `say`, a launch after an idle release and an OpenAI `task` admission,
    and its resolved child is refused `say`; a new `p` root started after
    the allow takes `say` and `task`; the firings still end every old
    session, and once `withdrawing` is empty the new root runs on. The
    batch counts follow 9.10 "The batch" exactly: every batch but one whose
    first cascade alone passes 16 ends at most 16 turns, and a root with 20
    live children first in its batch ends with all 21 in that batch.
    `delete-profile(p)` is refused while an entry, a question or a
    `withdrawing` item names it and asks after.
83. (9.10, AGT-F-2 profiles) On Watane rc.10 (S452) or later, a leased manager
    collects offers from a second mod, shows name, description and full
    content without a source, and adopts only after the app's `store` answer.
    Adoption creates no access entry. A changed offer marks its linked
    profile stale and refuses new work until re-adoption and a new `allow`;
    editing the profile itself breaks the offer link. A failing offering
    mod is skipped by the host; its adopted profiles read "no longer offered"
    until it answers again. Only a host-level collect error returns a backend
    error and changes no profile, offer or access entry. An invalid offer or
    more than 64 valid offers does not block the manager or grant work. An
    unleased page makes no collect call.
83a. (9.2, 9.10, AGT-F-2 skill half) `kernel/src/skill_offers.rs`
    native cases `s576_ac1_skill_record_and_digest` and
    `s576_ac2_skill_collect_adopt_stale`: exact canonical digest (including
    description and bytes), frontmatter/name match, size/path/duplicate
    rejection, lease before collect, host-error no-write, failed offerer
    omission, 4 MiB aggregate and 64-per-kind caps, source-free full text,
    and a granted skill-store under W-SKILL-CONSENT; changed,
    gone, returned-old and re-adopted standing. Cases
    `s576_ac4_skill_manage_page_lease_and_paged_adoptions` and
    `s576_ac5_skill_question_rechecks`,
    `s576_ac5_skill_grant_requires_live_lease_base_and_answer` and
    `s576_ac5_transient_collect_error_preserves_existing_standing` in
    `kernel/src/skill_offers.rs` cover the page lease, 16-row adopted pages,
    bound grant, stale base, denied answer, collect error and profile use at
    deletion. Its `s576_ac3_missing_stale_gone_and_unreadable_adoption_refuse_check_and_start`
    checks the reference refusal field and no start;
    `s576_ac3_skill_reference_access_pin` and
    `s576_ac6_pre_slice_inline_claude_session_keeps_new_work` cover revision
    invalidation, re-allow, no access from adoption (AGT-F-56), and an older
    inline Claude session continuing under its unchanged profile.
83b. (2.3, 11, AGT-F-2 skill half)
    `kernel/wasm/tests/offers-conformance.py` checks the skill collect WIT
    alongside profile collect; `kernel/wasm/src/map.rs` case
    `s576_ac7_skill_questions_keep_skill_app_words` checks the distinct
    host question variants; `kernel/src/call.rs` case
    `s576_ac7_call_host_forwards_skill_collect` checks the buffered host
    forwarding. `kernel/src/openai/skill.rs` case
    `s576_ac7_approved_skill_snapshot_is_exact_and_child_cannot_widen`
    checks exact pinned `SKILL.md` tool output and child subset.
    `console/test/manager_S170.test.ts` case
    `s576_ac8_skill_offer_review_and_standing` checks full text, file path,
    no source label, stale/gone words and proposal confirmation.
    `console/test/host/stage_f.mjs` case `s576_ac9_skill_offer_claude`
    checks a served-host Claude skill from adoption to stale refusal.
    `console/test/host/backend_s424.mjs` case
    `s576_ac10_skill_offer_openai` checks the same for OpenAI with
    scripted-responses; AGENTS.md must name that prerequisite for the new
    slow case. The hosted checks are slow because only the real collect
    broker and providers show the joined path. The skill cases use Watane v0.2.0-rc.2's W-SKILL-CONSENT.
    No new FUNCTIONAL line is needed: AGT-F-2 owns skill adoption and AGT-F-56 owns the rule that adoption gives no access.
84. (9.10 "Reach") Kernel crate, golden: the reach text of a Claude profile
    with file and shell tools and three allow rules, of the factory's
    reviewer (OpenAI, no tools), the ask line for a client, for `page`, for
    `ask: false` and in a `store` question, the network line with and without
    domains, the "Changed since" and "Changed" lines, a rule with a bidi
    control (shown escaped); a profile whose reach passes 4 KiB makes
    `allow` and `put-profile` refuse "too wide to show" and ask nothing;
    plain text, the same bytes each run. Bounds: `profiles` and `clients`
    (16 clients of 128-byte identities with 64 entries each) at their caps
    answer at most 256 KiB, serialized; the `offers` bounds are
    16 offers and 256 stored profiles adopted from them; each available call
    reads only the keys of its row in 9.10 "Bounds" (the fake host counts
    the keys read); `profile` and
    `offer-text` one text.
85. (2.1 "Access questions", 15; the watane slice) Host, fake `Confirm`:
    `agent-access.ask` from a timer firing, another mod's call and an agent
    tool call is `not-page`; an unknown `client` or the caller's own identity
    is `no-mod`; granted gives one item then `closed` (`manage`: stays open,
    then `closed` when the participant ends it, its page connection closes,
    or after 30 minutes), refused and 600 s give `consent-refused`, a
    preview refuses at once, dropping the direct question stream ends the app's question;
    closing the page connection ends its open questions; removing,
    replacing or updating the client's mod ends an open `allow` question
    `consent-refused`; `caller.connection()` gives the chain's connection
    id for a page call and `none` for a mod, timer or agent call; nothing is
    written to `installed.json`.
86. (18.1, 14 "The console has no power a client lacks"; AGT-J7) Console:
    no file of `console/src` names a `manage` function; on `watane-dev
    serve` with dev's fake answers and the fake `claude`, AGT-J7 runs end to
    end in its order: open the manager (the fake grants), offers, adopt
    both (each a granted `store`), allow "implementer" (granted) and refuse
    "reviewer", the factory's stand-in client lists and starts the profile;
    a changed offer marks it stale and refuses its next start; adopt again
    and allow again (the question names the changed fields); an edit (a
    granted `store`) refuses its next start until allowed; `withdraw` with
    the page closed after the call stops its turn. A page script with no
    lease reads no profile. The served host also omits a failing offering
    mod from a successful collect, marks its adopted profile "no longer offered",
    and clears that mark when the mod answers again.

**Records.** The measured numbers of `V8` and of each stage's budgets (17),
with the date and the machine, are records in `NOTES.md` ("`V8` record",
"Budget record"). A stage is done only within its budgets.

## 17. Stages, budgets and releases

Realises: – (the budgets each stage meets, and how releases go out)

The stages A to F name the layers of the agent layer, each on the one
before; the budgets below hold for each.

**One-call bound.** One kernel mod serves every session through one call
slot, so each kernel call does bounded work: one batch (3) or one step (9.5),
with state I/O within its stage's bytes budget, whatever the transcript's
length. A long session cannot hold the slot.

| Stage | Adds |
|---|---|
| A | host streams, durable requests and timers (H1, H5, H7); the console attached to a kernel stream |
| B | the unchecked provider and the kernel's Claude sessions (9.3, 9.4, 9.8, the queue and session allows), on dev's fake `claude` |
| C | the participant's consents and the app's words, the `claude` binary setting, the plan line: the same on the real `claude` |
| D | accounts and the OpenAI loop (9.5), on dev's scripted Responses server |
| E | the checked provider and its judge (10) |
| F | OpenAI delegation and `skill` (9.7, 11), turn limits and Claude usage (9.7), factory profiles (9.10) |

Budgets (the "Load" kind of 16). All p95; measured by a slow load test on the
stage's fakes, recorded with the date and the machine in `NOTES.md`, "Budget record";
a stage is done only within them. Writer busy share: the share of wall time the host's state writer (host 7, one per host) spends in commits, fsync included, over the load run. B and D run with 2 owners (two client mods), so the per-owner caps hold; stage A's 8 host streams come from a test source in the host's own tests (no H2–H4).

| Stage | Load | Item delay, source to page | Stop, to idle at the page | Writer busy share | State bytes read and written |
|---|---|---|---|---|---|
| A | 8 host streams × 100 items/s of 1 KiB, through a mod consumer to a page | ≤ 50 ms | `cancel` to `ended`: ≤ 250 ms | ≤ 10% | none per item |
| B | 8 fake `claude` sessions, each 50 deltas/s and 5 finished entries/s of 4 KiB; transcripts at 10 and at 10 000 entries | ≤ 100 ms | `interrupt` to `idle {interrupted}`: ≤ 1 s | ≤ 50% | per finished entry ≤ 2 MiB, within 10% between 10 and 10 000 entries |
| C | as B on the real `claude` | ≤ 100 ms (kernel and host part) | ≤ 2 s | ≤ 50% | as B |
| D | B, plus 8 OpenAI sessions on the scripted Responses server, each one step/s with 4 tool calls; wire histories at 10 and at 1 000 steps | ≤ 100 ms | ≤ 1 s | ≤ 60% | per step ≤ 4 MiB, within 10% between 10 and 1 000 steps |
| E | D, with the Claude sessions through the checked provider and the scripted judge answering in 200 ms | ≤ 100 ms for items no verdict holds; a check adds ≤ judge time + 100 ms | ≤ 1 s | ≤ 60% | as D |
| F | B's Claude load plus 1 OpenAI root per owner, 2 simultaneous `task` children per root; each child drives one step/s with at most 2 open tool jobs; exercise handoff and Stop with live children | as D | as D, including all live children stopped | ≤ 60% | as D |

In the stage F fixture each child request ends before its next request
starts: the fixture's toolset answers each job only after the request
stream that called it has delivered its `ended` (the scripted Responses
server closes each stream at `response.completed`, and the job waits at
least 100 ms), and a run in which any turn stops `busy` is a failed
measurement, not a result. Each owner then uses at most four request slots even if the root's dispatch and follow-up streams overlap both child streams
before `ended`. The root runs only `task` calls in that step and uses
no stream job slots, leaving at most four child jobs per owner. Use
D's short and long histories. Measure item delay from emission to
page and Stop from the parent's stop action through the last child stop.

The active history (9.5) and the 64 KiB chunk (9.1) keep the bytes budgets
of stages D and B; cases 54 and 55 measure them.

**Release procedure.** `factory/release.sh` packages the provider
before the kernel and pins the provider's kernel caller identity to the
publisher key from the channel link. The kernel package includes both the
console at `ui/index.html` and the profile manager at `ui/manager/index.html`.
Run `factory/release.sh <publisher-home> <publisher-channel-link> --repo
<owner/name> --site <https-site-url/>` to publish the signed channel site to
the named GitHub repository. Set the Watane app's site URL to that HTTPS URL
before copying its channel link; the script rejects a mismatch between the
link and `--site` before building or signing. For example, use
`--repo civic-tech-pioneer/watane-apps --site
https://civic-tech-pioneer.github.io/watane-apps/` for the public Pages channel.
The script does not check that the named repository serves the requested site;
the repository must already have Pages (or equivalent site hosting) enabled.
The origin fetch URL can differ from its push URL, including through `pushInsteadOf`; the script pins the publisher key but does not check the effective push URL.
The origin check requires the exact HTTPS GitHub URL and refuses an SSH URL for the same repository; this fails closed.
A rerun after changing `--site` can report the new link for a version signed
under the old site. The publisher key stays the same, but confirm the signed
version and site before publishing again.
An empty first `--repo ''` or `--site ''` can be followed by the same option
again. Destination format and site matching still run before building or
signing, so this does not change the pinned release destination.
Without `--repo` and `--site`, the script retains the signed-in GitHub user's
`watane-channel` repository and its raw.githubusercontent.com site.
A public HTTPS channel uses
`watane-dev publish --no-source`; the Watane app signs each release locally,
then the script compares its full link and publisher key with the requested
channel before pushing the site to GitHub. `--loopback` uses the same package
build and signing path with a disposable identity and a local site for tests.
WIT package versions identify releases; raise the provider and kernel
packages, kernel provider import and vendored provider WIT together for the
next release. Existing clients bound to `mods:agent/sessions@0.1.0` remain on
the old release until they update their WIT dependency; this release uses 0.2.0 only. A rerun accepts an
already signed release on the home and retries the remaining site push and
agent publish.

**Checks of the installed releases.** Required CI (`installed-agent`,
Linux) runs `npm run test:installed`: the release command publishes both mods
with `--loopback` and a test identity, and a fresh app installs both signed
releases under one consent (outcomes 1 and 2). Outcome 3, C5's conformance
run against the installed releases, is the nightly best-effort check
`factory/c5-installed-mac.sh`, best effort. On a Mac with a real Watane app and
fake Claude it runs the same journey with `INSTALLED_C5=1`: the C5 client is
bound to the signed kernel release, installed in the app, allowed a tool-less
profile through the manager, and runs C5's assertions. It uses no network
beyond loopback and no real provider, exits 0 on pass and non-zero on fail,
and prints a one-line result last. The deputy schedules it; no workflow runs
it, and its failure blocks no merge.

## 19. Scripted sessions test mod

Realises: – (a test mod for clients of the kernel interface)

`mock/` is a test-only Watane mod for capability tests and cloud previews. It
exports the `mods:agent@0.2.1/sessions` interface of 2.3, so a client
can link to it in place of the kernel in a disposable test home. It has no
agent backend, HTTP grant, profile manager, or participant subscription. It is
never a participant backend or a release artifact.

A mock role turn becomes `idle` only when it ends, with a scripted answer
(`completed`) or a typed failure (`failed` or `interrupted`), never between
steps. Unlike the kernel, the mock has no `idle {awaiting-drive}` before its
scripted turn. Its owner may delete it while running; the running turn ends.
Its session stays stored and counts
toward that caller's 64 stored-session cap until that caller deletes it. A
different caller cannot delete it; the mock deletes none on its own. Deletion
frees the slot but keeps the role key result for a repeated call. A non-held
role turn yields once after committing its session; if its owner deletes that
session in the yield window, the turn may fail before storing its role key. A
repeat of that key can start another turn (S546 R1.1, mock only).
Two concurrent mock role turns with the same key can both pass the kept-key
check and store results. A repeat reads the first result; if its session is
deleted while held, the other caller can report a missing pending role instead
of that stored `deleted:` failure. This also needs a same-key race and owner
deletion, and is a mock-only limit.
Its `session-limit` cause names the cap and deletion as the way to free a slot.

Its own page installs fixture answers through `mods:agent@0.2.0/script`:
`install(profile, subject, answer, failed)` and `clear()`. Only the mod's page
may call them. `profile` is a role name; `subject` is the exact
`input` text passed to `sessions.start` or `say` (ACP content blocks, or any
other text, which the session writes as one text block); `answer` is a JSON ACP
content-block array. A matching input writes an agent `message` entry and an
`idle` `turn` entry, with `stop.kind` `completed` or `failed`. Unknown role and
subject pairs are refused. A start, and each later `say`, first writes the user's `message` and a running `turn`, as the kernel's turn start does (input that is not a JSON array becomes one text block of the raw input); then it writes the scripted response and idle turn. The mock lists installed roles through `profiles`;
`check` reports a missing role. Each client's session ids, keys, transcript,
read and direct attach pipe are scoped by `caller.identity()` as in 2.3.
The mock's `role-turn` awaits one installed tool-less scripted answer and
returns its session id, monotonic turn number and text; caller drop records
an interrupted turn. Its `drive` consumes pending input, and attach has the
same in-band error, replay, `synced` and live order as the kernel. Repeated
keys return the earlier result, even after `delete`; a key used for another
call kind or session is refused. A test installs answers before starting its
client; it does not depend on clock time or a provider's output. Build the mock
component, add it to the capability mod with `watane-dev add`, and use
`serve --json` to open the page whose slug is `agent`. Its form calls
`script.install`, or a browser test there calls
`window.watane.call("script.install", {profile, subject, answer, failed})`.
A client mod's `watane-dev test` contract cannot install a script through
this other mod's page; use a served browser for that step.

`console/test/host/c5_s239.mjs` runs one C5 conformance function with the
fixture client `console/test/host/c5client/` against this mock and the real
kernel in separate served Watane homes. The mock's narrower behavior is explicit: it has no
workspace launch, asks, tool calls, queue, or live backend turn. Those methods
return the 2.3 error types or the empty queue. It is only for tool-less roles.

The following are **not protected** in this test-only mock, which is never
offered to participants as a backend: sequential `mock-N` ids can reveal a
session count through `unknown-session` versus `not-owner`; `clear` can reuse
ids from before the clear; a failed live-stream push in `say` or `attach` can
leave `live` naming a closed stream or deliver entries before their save, so
a retry can send the same entry index to the owner's own stream again (pushed
with new, higher `seq` values, so the client's drop of an item at or below its
last `seq`, 2.1, does not catch the repeat); and the mock's own
page is a session owner whose `clear` ends every client's sessions.
