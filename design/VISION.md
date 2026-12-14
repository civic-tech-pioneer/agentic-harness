# agentic-harness: vision

For the mods that need agents and the participants who run them: the agent layer lets a mod run
agent sessions on the participant's own subscriptions, Claude and ChatGPT, with no API key, no
watane account and no operator. Almost all of it is mods: a small host part owns the boundaries,
and the rest can be downloaded, replaced and built on like any other mod, unlike an agent product
that sits outside watane and holds the participant's keys.

## Why

Agents bring the cost of software close to zero. Today they stay outside watane: a maker's coding
agent writes a mod, and the mod itself cannot ask an agent for anything. The factory, the set of
mods that steers coding agents and changes itself, cannot run inside the host until mods can start
agents, talk to them, give them tools and stop them.

Agents are also the strongest authority a mod could ask for. An agent acts with the participant's
rights, reads text an attacker may have written, and spends the participant's plan. So the layer
must keep watane's promise that a stranger's mod is safe to run (V5): every boundary stays with
the host, every reach is shown and can be withdrawn, and whatever the host cannot check fails
closed.

The layer is first a backend for other mods. It also gets its own frontend, the console: a chat in
the kernel's page. It is there for three reasons:
- the human sees each part working as it is built;
- whoever debugs a session has a place to watch it;
- building it teaches what a harness interface needs, and shows whether the interface the kernel
  gives every client is enough.

## Goals

- **V1 Own environment.** The participant decides which agents a mod may run, in which folders,
  with which tools, and which profiles exist. A mod can make agents part of the person's own tool.
- **V2 Stigmergy.** The kernel, the providers, profiles and skills are mods and offers that others
  can find, run and derive from.
- **V3 Cheap making.** A mod gets agent sessions through one interface, for both vendors, without
  writing a client, a tool loop or a permission system. The console shows a maker what a session
  does.
- **V4 No center.** Sessions run on the participant's own Claude and ChatGPT plans. No watane
  service, key or account sits between.
- **V5 Safe by default.** The participant can run a stranger's mod that runs agents under
  fine-grained permissions that the host enforces: each reach is explicit, minimal and shown, and
  the participant can withdraw it. Where a safer route exists, the layer shows it and steers toward
  it. The host owns the agent's process, the credentials, the folders and the consent. A session is
  private to the client that started it. Limits are enforced, not requested. A failing check
  denies.
- **V6 Chosen trust.** The participant picks the provider: Claude Code unchecked, or a provider that
  asks a judge they chose before each step.
- **V7 The factory.** The factory's roles run as sessions of mods in the host: sessions,
  delegation, tools, limits and resume are what it needs.

## Non-goals

- **VB1** Never a model client in the host. The host starts the agent, sends requests and keeps
  time. It never builds prompts, runs a tool loop or reads a model's answer for meaning. That is
  the kernel's work, in the sandbox.
- **VB2** Never a holder of the Claude login. Claude Code keeps its own login. The host passes the
  participant's token through and never reads it.
- **VB3** Never a credential in a mod. Plan tokens and tool tokens stay in the app and the host; a
  mod sees ids and handles.
- **VB4** Never a second way around consent. Folders, accounts and toolsets are consented per
  origin client. A mod in the middle gains nothing.
- **VB5** Never an agent that approves. No agent installs a mod, approves a grant or signs a
  statement: the confirmation floor holds.
- **VB6** Never a modified or impersonated vendor client. Claude runs as the unmodified program;
  ChatGPT through watane's own registered client. No subscription token goes anywhere its vendor
  does not allow.
- **VB7** Never a judge as a boundary. A checking provider lowers risk. The boundaries are the
  host's checks, the agent's sandbox and the consent.
- **VB8** Never one vendor's protocol as the client's. Clients see one event format for every
  backend.
- **VB9** Never a console with powers a client lacks. The console reaches the kernel only through
  the interface every client mod uses. What it needs, the kernel adds to that interface, for every
  client.
- **VB10** Never a console ahead of its backend. The console shows what the kernel reports and
  guesses nothing: no countdown without an expiry time, no plan without a plan event. A view whose
  backend is missing waits for it.

## Trade-offs

- V1, V4, V5 and V6 beat V3 when what other mods rely on and what a maker watches compete for time
  or for a choice.

## Priorities

1. **The backend and its quality** (V1, V4, V5, V6). The capabilities other mods rely on (sessions,
   asks, consent, limits, resume, both backends) and their quality come before anything else. That
   quality means: the boundaries hold; nothing is lost or doubled across a restart; every refusal
   names its cause; each behaviour is tested at the lowest level that shows it.
2. **The console, built alongside** (V3). Each backend capability comes with the console's view of
   it, so the human can see it working. The console's first target is a polished chat, not a rich
   product: that target is the whole ambition for now, and anything past it waits until the
   backend under it is done.
3. **The factory builds it** (V7). The pipeline that builds watane builds this mod. This is the
   first mod built this way, so friction found here improves the pipeline for every later mod.

## Success

- A client mod starts a session with one profile on Claude and on ChatGPT, gets the same event
  format from both, answers an ask, and resumes after a restart of watane.
- A hostile mod cannot widen a session past its profile, its consents and its grant: every known way to
  widen a session's reach is refused on the real programs, and each breach found later becomes a
  regression test.
- With the checked provider, a tool call that the judge calls unsafe does not run, and a judge that
  is slow or down denies.
- The participant sees, in the app, every folder, account and toolset a mod's agents can reach, and
  withdraws each one.
- The factory's roles (product owner, foreman, validator) run as sessions of mods in the host; the
  implementer is a Claude session with shell and web.
- The participant starts, watches and steers a session in the console. In it the human has watched every journey on the real programs.
