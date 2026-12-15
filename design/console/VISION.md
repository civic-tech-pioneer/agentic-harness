# agentic-harness console: vision

console is the one place that lets the participant start, watch and steer agent sessions
directly, with no client mod in between.

## Why

The layer is first a backend for other mods, and the console is its frontend: the human sees each
part working as it is built, whoever debugs a session has a place to watch it, and building it shows
whether the interface the kernel gives every client is enough. It uses only that interface, so it
changes apart from the rest of the layer: it is the kernel's page.

## Role

Interfacer between the participant and the kernel; it holds none of the session state the kernel
keeps, only the participant's unsent work and place.

## Goals served

| Goal | How console serves it |
|---|---|
| V3 Cheap making | A maker watches what a session does: its transcript, its asks and its turn, live and after a reload. |
| V5 Safe by default | The participant answers each ask with its whole call in view, sees what a session can reach before it starts, and sees every session allow until it is taken back. |

## Responsibilities

- does starting a session with a profile the page may use, after showing every refusal and what the session can reach;
- does showing a session's transcript, nothing missing or doubled, live and after a reload;
- does showing the current turn's state, time and the key that acts on it, only as the kernel reports them;
- does presenting each ask in its call and passing on the participant's answer;
- does taking input during a turn: the queue, taking an input back, Stop;
- knows the participant's place in a transcript, and the drafts and queue items they have not sent;
- does ordering the page's sessions by whether they need the participant, are running, or are recent;
- does sending the participant to the app to allow, change or withdraw a profile.

## Secrets

How a transcript is drawn, folded and kept fast on a long session; how drafts and taken-back
inputs survive a reload; how the view follows new output.

## Never

- **VB11** Never calls the kernel in a way a client mod cannot: the project's non-goal VB9 forbids it.
- **VB12** Never shows a state, a time or a plan the kernel did not report: the project's non-goal VB10 forbids it.
- **VB13** Never shows the sessions of other clients: each client mod does, for its own sessions.
- **VB14** Never writes a profile or an access entry: the kernel does, on the participant's answer in the app.

## Collaborators

Relies on the kernel for sessions, transcripts, asks and profiles, and on the app for every
answer that grants. Relied on by the participant and by the human who watches the layer at work.

## Success

- The participant starts a session, answers an ask inside its call, queues a second message, and
  after a reload sees the same transcript and the turn's state as the kernel reports it.
- Every journey of the layer can be watched in the console on the real programs.
- With the keyboard alone and with a screen reader, the participant can do all of the above.
