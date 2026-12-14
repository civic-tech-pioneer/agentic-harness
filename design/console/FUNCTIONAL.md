# agentic-harness console: functional specification

The console is the kernel's own page: a chat in which the participant starts, watches and steers
the sessions the page owns. It offers nothing to the other parts of the agent layer; it uses only
what every client of the kernel has. Requirement ids are the unit's (`AGT-F-<n>`), cited as in the
index [`../FUNCTIONAL.md`](../FUNCTIONAL.md).

## Terms

None beyond the index's.

## Requirements

### 3.11 The console (serves V3, V5, V7)

The console's first target is the design canvas row "Revision 2" of "watane agent frontend". Each
requirement here is met by what the backend requirements it traces give, and
by nothing else.

- **AGT-F-45** The kernel's page must hold the console. The console must reach the kernel only through the calls every client has, and must show and change only the sessions it owns, including children of its own roots. Traces: AGT-F-7, watane `F-AGENT-6`. It must never show the sessions of other clients (N11, decided).
- **AGT-F-46** When the participant starts a session in the console, the console must offer the profiles the console may use and both backends, and let them narrow the profile for that session. Before anything starts, it must show every refusal of AGT-F-4 for that backend and keep Start off while one holds. It must show what the session can reach: what is already allowed and what will be asked. Traces: AGT-F-3, AGT-F-4, AGT-F-5, AGT-F-28.
- **AGT-F-47** The console must show a session's transcript from its stored entries and live updates: inputs, thinking, tool calls, asks, verdicts, decisions with who made them, and the end of each turn with its time, tools and tokens. An OpenAI delegation that starts a child must show a link to its transcript. Reads and searches in a row must fold into one line. Edits, program runs, asks and failures must show in full, and a failed call must show open. After a reload or a restart of watane, the same transcript must show again, nothing missing or doubled. Traces: AGT-F-8, AGT-F-9, AGT-F-34, AGT-F-37, AGT-F-38.
- **AGT-F-48** The console must show one status line for the current turn: a word, a shape for each state that does not rely on colour, the time running or, for an ask, the time left, and the key that acts on it. It must show no state, time or plan that the kernel did not report. Traces: AGT-F-10, AGT-F-42.
- **AGT-F-49** When an ask waits, the console must show it inside its tool call, with every argument and, for an edit, the change. It must keep a "Needs you" pointer until the ask is answered, and offer: allow once; allow for the session, with its reach named; and deny with a reason the agent receives. A session allow must stay shown until the session ends or the participant takes it back. Traces: AGT-F-14, AGT-F-15, AGT-F-42, AGT-F-43.
- **AGT-F-50** The console must accept input during a turn and show the queue: the participant must take a queued input back to edit it, remove it with an undo, and interrupt the turn to send one now. When the queue is full, sending must be off and the console must say why. Stop must show "Stopping…" until the kernel reports the turn ended. Traces: AGT-F-11, AGT-F-41.
- **AGT-F-51** The console must list its sessions grouped by need (needs you, running, then recent) and must not move a row while the pointer is over the list. It must show how full the context is when reported and use the reported compaction threshold for any advance warning. Traces: AGT-F-10, AGT-F-44.
- **AGT-F-52** The console must work with the keyboard alone and with a screen reader, must honour the participant's setting for reduced motion, and must never carry a state by colour alone. It must keep the reader's place: it follows new output only while the reader is at the end. Traces: watane `F-QUAL-3`.

## Later

The console items of the index `FUNCTIONAL.md` section 5.
