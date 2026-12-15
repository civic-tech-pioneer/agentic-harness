# agentic-harness console: technical specification

How the console realises its `FUNCTIONAL.md`: the kernel's own page, a client of the kernel
interface (2.3) like any other, and the profile manager view beside it. It holds section 18 of the
unit's numbering; everything else is in the index [`../TECHNICAL.md`](../TECHNICAL.md).

## 18. The console (C1)

Realises: AGT-F-45, AGT-F-46, AGT-F-47, AGT-F-48, AGT-F-49, AGT-F-50, AGT-F-51, AGT-F-52, AGT-F-57

The kernel's own page. Its first target is the canvas row "Revision 2" of
["watane agent frontend"](https://claude.ai/artifact/8jz2aHuaPo2REtKQyMt89e)
(the console's design target). The records `FRONTEND.md` and `FRONTEND-2.md` say why it looks
so; this section states the rules. Where a frame and this section disagree,
this section holds, and the frame is the reference for anything it does not
say (layout, spacing, words).

### 18.1 A client like any other

- The page calls its own mod, which serves it the kernel interface of 2.3;
  `caller.identity()` is the kernel's `page`, and that identity owns the
  console's sessions. The page has no other way in: no export, state key or
  stream that a client mod lacks.
- It lists and opens only its own sessions (`list`, AGT-F-7). It never shows
  the sessions of other clients; watane `F-AGENT-6` stands (N11).
- The profiles it offers are those `access/page` names (9.1), with the
  version the participant allowed (9.10).
- The profile manager (9.10, AGT-F-57) is a view of the same page, not part
  of the console: `manager/`, built into `ui/manager/`, its own document
  (so its own page connection), plain, with no canvas frame (the
  console-style profile pages are later, `FUNCTIONAL.md` section 5). It
  calls only `manage`; the console links to it and calls no `manage`
  function (a console test reads `console/src` for any). What the bundles
  call is not the boundary: the page identity itself holds no power over
  profiles, and the manager works only on the lease the participant opens
  in the app, for its own connection, each change answered there (9.10,
  "The manager's authority").
- The manager awaits the `manage` async exports. It can create and edit
  stored profiles, pin client access and show dynamically collected offers.
  A failing offering mod is omitted from the collect; its adopted profiles
  read "no longer offered" until it answers again. A host-level collect error
  shows its cause and writes nothing; the manager stays usable. It never
  presents a failed offer as adopted or starts a session from it.
- A manager Refresh that started before a Save or Adopt refusal can finish
  after it and clear the fresh refusal from the page. The proposed text remains
  in the editor; no profile or access is granted by this display race
  (S546 R1.2, `manager/src/manager.ts`).

### 18.2 Stack

- React and assistant-ui, bundled. The
  source is in `console/`; the build writes `ui/`, which the host serves as
  any mod's page (host 8.3): same-origin script files, no inline script, no
  `eval`, no WebAssembly, no frames, no outside site.
- The kernel: served by watane (the page has `window.watane`, host 8.5), the
  console calls its own mod through `watane.call` and reads the direct `stream<list<u8>>` returned by `attach`
  through Watane 0.2.0 page pipe support (`console/kit/watane.ts`). It keeps
  the last committed entry index shown, drops duplicates by index, and
  consumes an in-band attach error before `synced` as a terminal refusal,
  showing its code and cause without reconnecting. It opens the owner's newest
  session (`list`); with none, or on New session, it shows the new-session
  view (frame `NewSession-2`). The view calls `profiles()`
  once when it opens and lists each profile as a radio row (its name, and
  `Claude Code` or `ChatGPT` with the model when there is one; the first is
  selected). The list is the kernel's: the view adds no profile of its own and
  calls `check` only for a listed one; an empty list, or a kernel that cannot
  answer, shows no profile and Start is off, saying why as text. An
  Enter pressed before the list answers waits for it, the line beside Start
  reading "Starts once the kernel lists your profiles."; once the list
  answers, the first Send follows if Start is on; if Start is off, the line
  says why. An Enter while Start is off says why in that line as a
  `role="status"`; the text stays in the box. Clearing the box
  cancels the wait. The
  composer's placeholder names the selected backend (`Message Claude…`,
  `Message ChatGPT…`). "Runs on"
  marks the selected profile's backend; the other is not selectable (title
  "Set in the profile"). On each selection the view calls `check(name, "{}")`
  and lists every refusal under "Can't run on <backend>", each `field` and
  `reason`, in a `role="status"` `aria-live="polite"` region; while any holds,
  Start is off and says why as text. The view has no refusal rule of its own.
  A `start` refused `refused(list)` shows each refusal's `field: reason` in
  the line above the composer and puts the text back. An optional absolute
  folder path stays. The first Send calls `start` for a blank path or
  `start-in-folder` for a picked path. Both take a fresh key. The page accepts its owner-reader attachment before calling `drive(session)`, so an immediate first ask can reach it; Stop
  calls `interrupt` or `cancel`, and dropping the page drive call interrupts
  that turn. Any owner page connection that opens a session with an inherited
  `idle {awaiting-drive}` turn starts that provider run once after its reader
  attaches. It invokes a new drive after a later `say`. The page
  opens the session and displays the picked path from `list`. Without `window.watane` (the
  component tests, `npm run dev`) it opens the scripted fake kernel
  (`console/fake/`), which the page never ships as its kernel when served.
  On reconnect the page obtains a fresh direct attachment from its last
  committed index and calls `read` if the attach reports `behind`.
- State: the console's own reducer over the wire of 9.4
  (`console/kit/wire.ts`, `console/kit/reduce.ts`); its view is the state the
  transcript draws. assistant-ui's External-store runtime
  (`useExternalStoreRuntime`) is fed only the newest rows (100 today,
  `RUNTIME_TAIL` in `console/kit/thread.tsx`), and nothing reads its
  messages. Dropping the runtime is open (the human's call). The ACP adapter
  of assistant-ui is not published, so the console reads ACP itself.
- Rendering: Shiki with its JavaScript regex engine for code, anser
  (escaped) for program output, and a diff view that needs no `eval`.
- Every dependency is pinned in a lockfile, and the build records a hash of
  each file it writes. `ui/` is committed and is the only thing the host
  reads.
- The console's parts stay in their own folder, `console/kit/`, so a second
  mod can take them as one package (`@watane/agent-ui`) when it needs them.
  It is not published before then.

### 18.3 From the kernel to the screen

On open and on every reconnect: `attach(session, after: <last index shown>,
caps)` and read its direct byte stream; on the first in-band `behind` error, page with `read` backwards (`before`, newest page first, so the end of the
transcript shows at once), then attach again. The items before `synced`
replace nothing that is already shown, and an index already shown is
dropped. Then live updates follow. A message that was being written at
attach shows "Writing…" until its entry arrives.

A terminal attach refusal before `synced` stops reconnecting and keeps its
code and cause in the view. The console shows a failed current-session row,
the participant-facing refusal cause in the status, and an inactive composer and session
controls; a typed message cannot be sent by Send or Enter. This is an
attachment failure, not a failed turn (`console/src/s503_refusal.test.tsx`,
`console/kit/thread.test.tsx`). A stream that ends `replaced` after attach
instead keeps the transcript and last index for "Use here" (18.6;
`console/src/replaced_S36_3.test.tsx`).

| Kernel gives | Console shows |
|---|---|
| `message` (user) | a quiet panel, right |
| `AgentThoughtChunk` | "Thinking…", open while it streams; then folded to "Thought for n s" |
| `ToolCall` of reads and searches in a row | one folded line, "Explored · n reads, m searches" |
| `ToolCall` of an edit, a program run, or any failed call | a card: name, argument, diff or output, status; a failed one open |
| `ask` (unanswered) | the card of its tool call with the ask bar, drawn from the ask entry only, never from any `ToolCall`, `ToolCallUpdate` or `tool` entry of the same `toolCallId`, before or after the ask, while it is open; its argument line comes from the ask's `input` (not `toolCall.rawInput` or `title`); an open ask's call is never folded into "Explored" (a `check` shows as a pending check with no answer buttons); "Needs you (n)" above the input, counting open asks only, not checks |
| `ask` (decided), `allow`, `verdict` | a decision line: who, what, the reason; a decided ask's line names the call by the ask's `toolCall.title` and shows its `input`'s argument, and its card keeps the ask's call (9.8) |
| `Plan` | the plan above the input, "n of m done" |
| `turn` | the status line (18.5); at a turn's end, a footer line of time, tools and tokens |
| `queue` | the queue above the input |
| `child` | a link beside the parent tool call that opens the child transcript via the standard session calls, live and on replay |
| `usage` | the context meter in the header when a sample is current; warning only with `compact-at` |
| `unknown`, `unreadable` | a muted line, "An event this console does not know", raw on demand |

### 18.4 Layout and look

The frames give layout, spacing and words; these values are fixed:
- Sidebar 260 px (hidden under 760 px); header with title, profile, provider,
  workspace and any session allow; transcript column at most 780 px; the
  dock: Needs you, plan, queue, status line, input.
- The profile reads as its stored name (`scratch`) in the header and in the
  new-session view alike. The input's model-and-mode line names the profile's
  model and mode once the kernel reports them; before that no session shows
  it, not even one of `scratch`: a stored `profile/scratch` (9.1) lists as
  the built-in does, so the console cannot tell that a session runs Claude's
  default model in mode `manual`. The header's context meter shows once
  the session's stream carries a `usage` item (9.4); the kernel pushes `usage`
  for OpenAI (9.5) and, under the conditions of 9.7, for Claude.
- The look is Drift, watane's house style (watane
  FUNCTIONAL 2.12, watane `F-LOOK-1` to `F-LOOK-4`; dev TECHNICAL 4.2), on every page of
  this mod: the console, the manager and the checked provider's page. Each
  page loads one copy of watane's `dev/template/ui/drift.css` and its fonts
  (Geist for text, Space Mono for numbers and labels, with their OFL texts),
  served from the mod's own `ui/` by same-origin `@font-face`; no other
  origin. There is one palette: a page's own token names, where it keeps any,
  are aliases of Drift's (`--panel` is `--surface`, `--font-sans` is
  `--f-text`, `--font-mono` is `--f-mono`, and so on), never values of their
  own. Light and dark follow the system setting. The console and the
  manager share the one copy the console's build writes to `ui/` (from
  `console/public/`); the checked provider, a mod of its own, keeps its
  copy in `provider-checked/ui/`. Where a page's text sits on the bare
  ground (the console's transcript and dock, the checked provider's form),
  that ground is Drift's solid `--bg`, without the aurora: accent and danger
  text over the aurora's colours would miss 4.5:1.
- Drift's rules hold on each page: text 4.5:1 and control edges and focus
  rings 3:1 in both themes (WCAG 2.2 AA), checked by a contrast test over the
  token pairs a page uses; no state by colour alone; controls at least 32 px
  high, each with a visible focus ring; nothing moves on its own under
  reduced motion and every surface is solid under reduced transparency; one
  primary action per view; Undo over "Are you sure?".
- Never the app's consent treatment (a solid surface, an ink double ring, a
  mono consent mark): it is watane's alone (watane `F-LOOK-4`). Consents are answered
  in watane's own window; the console only says that one waits.
- Sizes and radii are Drift's: cards 12 px, controls 8 px, the input 20 px;
  rows at least 44 px. An outer radius is the inner one plus the padding.

### 18.5 The status line

At a turn's start with no named activity, the word is “Working”; a streaming
thought changes it to “Thinking”. A consent wait names the folder when the
host provides one: “Waiting for your answer in watane”, followed by a
muted subject “asking you whether this session may use <folder>”. A decorative
separator is drawn before the subject and is not part of its text. The
subject shows the full folder, with control characters rendered as visible
symbols. Its
“Open the question” action remains disabled until the host/page interface
can open the native question. During a folder-consent wait (`workspace:`),
Esc and Stop send `sessions.cancel` and Stop and send is off; the status
shows “Esc to stop” while the page owns the turn. During any other consent
wait, Esc and Stop send `interrupt`. The disabled “Open the question” button
explains that this console cannot open it yet (States-2 shows the eventual
enabled action). The word and subject are one live region; the clock is not read out.

For an idle failed turn, a workspace refusal reads “Workspace access was
refused for <folder>” when the host names the folder. A `gone` provider
ending reads “Connection to Claude Code ended”; the transcript remains
through the last finished message (14, Known limits).
The 0.2.0 provider terminal code `consent-refused` reads “Consent was refused
or withdrawn”; the code alone does not name a folder.
An OpenAI account refusal reads “Consent was refused for the OpenAI account”
when access to your ChatGPT plan is refused.
An attach refusal has a failed shape and says “You cannot open this session.”
for `not-owner`, “This session is no longer available.” for
`unknown-session`, or “This session could not be opened.” for another cause.
It does not invent an idle failed turn (`console/kit/thread.test.tsx`,
`console/src/s503_refusal.test.tsx`). A replaced attachment says “Open in
another tab” with a dashed ring until "Use here" syncs, even if the last
turn update said Working (`console/src/replaced_S36_3.test.tsx`).

| Turn | Word | Shape | Time | Acts |
|---|---|---|---|---|
| `running` | the activity: Thinking, Reading `<file>`, Writing; Working when no activity is named | dot | elapsed | Esc stops |
| `running {checking}` | Checking with your judge | square | elapsed | |
| `running {compacting}` | Making room | dot | elapsed | |
| `running {consent}` | Waiting for your answer in watane; muted subject names `<folder>` when known | diamond | | Esc to stop; Open the question (disabled until the host/page can open it) |
| `waiting` | Waiting for you | diamond | time left to `expires-at` | Needs you |
| `paused {until}` | Paused until hh:mm | two bars | | Resume now |
| `idle {completed}` | Idle | ring | | |
| `idle {stopped}` | Stopped at the `<limit>` | ring | | |
| `idle {failed}` | Failed, with the cause | triangle | | Try again |
| `unknown` | Not running: watane restarted | dashed ring | | Continue |
| `resume-lost` | Claude no longer has this session | dashed ring | | Continue from a summary |

Continue on `unknown` sends `say` with the text `Continue` (9.3, R5).

Only the word and its subject are in the live region; the clock is not read
out. Stop shows "Stopping…" until a `turn` update says idle, or shows another running turn (Stop and send's replacement, whose running update may reach the view in the same frame as the interrupted one).

### 18.6 Behaviour

- **Place.** The transcript follows new output only while the reader is
  within 40 px of the end and focus is not inside a card with an open ask;
  otherwise a "New activity below" pill appears. While focus is inside such a
  card the transcript does not follow, whatever the scroll position. Needs you
  ends the follow. The pill returns to the end and resumes it. Focus leaving
  the card (or the ask being decided) resumes it too, at the next scroll that
  ends within 40 px of the end (`console/kit/thread.tsx`,
  `console/src/follow_S7_fix3.test.tsx`). A pointer press on the transcript's
  scrollbar or on non-focusable text inside the card is not focus leaving the
  card and does not resume the follow (not built yet: today such a press still
  counts as leaving). Session rows do not move while the
  pointer is over the list.
- **Asks.** The bar is for an ask (`kind: "ask"`) only; a check has none.
  Allow once (primary), Allow `<reach>` this session, Deny… with a
  reason field, Cancel, and Esc in that field closing it. Opening Deny… puts
  focus in the reason field and keeps the whole form (the field, Cancel and
  Deny) in view: where any of it lies outside the transcript's visible part,
  or under the dock or a pill over the transcript ("Needs you", "New activity
  below"), the transcript scrolls just enough to show it, and no more (`design/frames/Main-2`). "Needs you" scrolls
  to the first open ask and puts focus on Allow once. A session allow shows
  in the header until the session ends or `take-back`.
  After a Stop, an allow whose call never began reads "Stopped".
  Known limit: when that allow arrived as a short decision
  before its ask entry was read, its line still reads "Allowed"; only the
  label is wrong, and the call never runs.
- **Queue.** Up to 3 shown, then "+ n more". Take it back first: a queue action calls
  `unqueue(n)` first, the kernel's one atomic take (9.3), so no turn can
  take the item after it, and the original and its replacement are never
  both alive. `unknown-input` (a turn took it first) says "That message was
  already sent" and changes nothing else. Edit, once `unqueue` succeeds, puts
  the input in the composer, and she sends it as an ordinary `say` (its slot
  is free, also in a full queue); a refused `say` comes back as "Send" says.
  Stop and send calls `unqueue`, then `interrupt` with the input (the
  replacement runs before queued inputs, 2.3); a refused `interrupt` copies the
  text into an empty composer; the error stays on the taken item's row. Edit and Stop and send
  while the composer holds text do nothing but say "Finish or clear your
  message first". What a queue action took is kept on a list per session,
  outside the dock: an item (its text,
  and what was tried: edit, stop and send, or Remove's undo) enters when
  `unqueue` succeeds and leaves only when the kernel accepts its `say` or
  `interrupt`, or when she discards it. Copying its text into the composer
  (Edit, or a refused `interrupt`, into an empty composer) does not remove
  it. One owner, one guard: a taken item has one
  send path at a time and one in-flight guard, keyed by its id. While the
  composer holds its text, the composer owns it: the draft carries the
  item's id, also in its `sessionStorage` mirror beside the draft, so the
  link survives a reload, and the item's row shows no Undo or retry.
  Sending the composer (edited or not) is the item's send, under its guard;
  when the kernel accepts it, the item and the link leave together; when it
  is refused, the text stays where it is (back in the composer and linked,
  or, if she typed since, the item back with its row). Clearing the
  composer gives the item back to its row; discarding the item drops the
  link and leaves the composer's text as an ordinary draft.
  Nothing else removes or overwrites one: not a timer, another queue action,
  a newer draft, a refused send, two calls that end together, or a session
  switch; a reply that ends after she switched writes to its own session's
  list. Memory is the list's truth while the page lives; `sessionStorage` is
  only a mirror, written after memory and read once on the page's first look
  (back after a reload): a failed write leaves memory as it is. Each item
  under the queue shows its text, its last error, Undo (a `say` that puts it
  back in the queue), Stop and send again for a stop and send's, and
  Discard (except during the ordinary six-second Undo window); one call in flight at a time. Remove is `unqueue`, and its item
  stores the absolute time 6 s on, when its ordinary Undo ends: past it
  (also after a reload) Undo is hidden, unless it was refused or is in
  flight, and the item stays with Discard. Each ordinary Undo has its own
  timer for its deadline, and a click checks the deadline again; a refused
  item's retry is not an ordinary Undo and has no deadline. Known
  cost: a refused re-send loses the item's place in the queue, and an
  Edit's send or an Undo puts the message at the end, since the kernel has
  `say` and no insert at a place: the row says so ("It goes to
  the end of the queue when sent."; Undo's title "Puts it back at the end of
  the queue"). Known limit: if the browser fails to delete the
  mirror (`removeItem` throws), an item the kernel accepted, gone from the
  live list, comes back after a reload; it needs a storage failure. The controls are off under "Another tab". A
  full queue turns Send off and says why in the composer control row (the
  placeholder may also say it): 32 inputs, or a `say` refused
  `queue-full` (the 2 MiB limit), also one that ends after she typed again,
  which keeps Send off until the queue's length changes or the turn ends.
  Each session has a capacity epoch, one more for every queue or turn update
  the console receives, bumped by the kernel client on receipt
  (`kit/kernel.ts`), before the page is told; a `say` records it when sent,
  and its `queue-full` refusal turns Send off only if the epoch is unchanged:
  a refusal from an earlier epoch describes a queue that is gone and changes
  nothing, even when the same length and turn state come back. The lock
  stores the epoch it was set in and holds only in it. Every queue action
  stays in its session: the dock is the shown session's (App keys it by the
  session), and a call that ends after she switched acts on its own session
  alone.
- **Send.** A `say` that fails (any error of 2.3: `refused`, `queue-full`,
  `quota`, `paused`, `busy`, `backend`, ...) puts its text back into the
  composer, unless the participant has typed since, and shows the error's
  message in one line above the composer (`role="alert"`) until the next edit
  or send; the failure never escapes as an unhandled rejection.
  The composer keeps only unsent text: what the participant typed and has
  not sent, per session, in `sessionStorage`, back after a reload. Send takes
  the text out of the composer and the kept draft at once; a pending send is
  kept in the tab's `sessionStorage` beside the draft (`<draft key>:sending`) until its `say` returns, accepted or refused, and then not
  at all. A page that finds such a copy it did not send itself (it reloaded
  in the middle of the `say`) does not offer it as unsent text: it shows a
  line (`role="status"`) `This page was reloaded while a message was sent; it may not have arrived` with the text and the buttons "Put it back in the
  message box" (when the composer is empty) and "Discard". A refusal while the composer that sent it is
  still mounted puts the text back there and in the kept draft (typing since
  wins). A send refused after its page reloaded or its composer unmounted
  is not put back by itself, but its text is recoverable as above; the host
  refuses a `say` only on `busy` or a slash command.
- **Another tab.** When the attach stream ends `replaced` (9.4: another
  tab attached to the session), the tab does not reattach by itself. It
  shows one line above the composer (`role="status"`): "This session is open
  in another tab." with a button "Use here", which attaches again after the
  last index shown (and so replaces the other tab, which then says the same).
  The notice goes once that attach syncs. While it shows, Send, Stop and
  every ask button (Allow once, Allow ... this session, Deny...) are
  `disabled`, and the status line says "Open in another tab". Switching to
  another session and back clears it (`console/kit/kernel.ts`,
  `console/src/replaced_S36_3.test.tsx`).
  Watane rc.6 ends the earlier reader on replacement; the page shows this notice on that stream end.
- **Cannot open.** A terminal attach refusal leaves the message box and
  Send inactive, with the reason beside the composer. Stop and queued Edit,
  Remove and Undo are inactive too, so no session action uses a connection
  the page does not own. The current sidebar row says "Cannot open" with a
  failed glyph, distinct from an idle or running row. The status uses the
  attach refusal words of 18.5 (`console/src/s503_refusal.test.tsx`).
- **Plan.** It folds to one line while an ask waits or inputs are queued,
  unless the participant opened it.
- **Keys.** Enter sends, Shift+Enter is a new line, Esc in the composer
  stops the turn; during a folder-consent wait Esc cancels the launch with
  `sessions.cancel` (18.5).
- **Motion.** Only under `prefers-reduced-motion: no-preference`; hover
  styles only under `hover: hover`; a pressed button scales to 0.96 over
  150 ms.
- **Long sessions.** A session of thousands of entries costs what a short one
  does (P14).
  - The transcript is windowed: the rows within 800 px of the viewport, at
    most 100 (`OVERSCAN`, `WINDOW_CAP` in `console/kit/thread.tsx`), plus the
    rows kept, so at most about 120 are mounted. A row with focus, and a row
    with an open ask or check, stays mounted.
  - The page is told at most once per animation frame, with a 16 ms timer
    where there is no frame (`console/kit/kernel.ts`).
  - Code is highlighted once its block is complete and near the viewport,
    off the main thread or on it. Either way each block has a time budget
    (a value not set yet): a block past it stays plain, and on a Worker the
    Worker is ended so the blocks behind it are not held up. Today only the
    size limit is built: a block over 64 KiB (`MAX_CODE` characters,
    `console/kit/parts/highlight.ts`) stays plain.
  - The reducer does no work per message that walks the transcript: at 5 000
    rows a message costs at most 8 times what it costs at 300 rows, and at
    most 50 µs (`console/kit/s7_fix1.test.ts`; copying the rows array on a
    change is what still grows).
  - The 100 ms Stop measurement starts when the browser's click handler runs.
    It does not include input queueing behind a busy render, so it does not
    measure the entire click as felt by the participant.
  - The long fixture runs in `npm test` (`console/src/long_S7.test.tsx`): 5 000
    entries and the stream at 50 deltas a second; p95 over 20 samples: input
    at most 50 ms, Stop at most 100 ms, scroll at most 100 ms, stream at most
    100 ms; the end shown at most 2 s after open.
- **Accessibility.** Every state has its own shape; a streaming message is
  `aria-busy` until done; every control is reachable by keyboard and named.

### 18.7 Tests

| Level | What | How |
|---|---|---|
| View | each row of 18.3 and 18.5 from recorded event streams: the fake `claude`'s and the scripted Responses server's output, stored as fixtures | a component test run, under the 2-minute budget |
| Long | the limits of "Long sessions" in 18.6 on 5 000 entries with the stream running (`console/src/long_S7.test.tsx`, the fixture `console/fake/long.ts`) | in the component test run |
| Page | AGT-J6 against the kernel in `watane-dev serve` with the fake `claude` | a browser test, marked slow |
| Host | the stage A story on watane's own host: cases 20, 21, 36 and 51 (kernel part) and the page's live and reload story, against `watane-dev serve` of `kernel/wasm` (`console/test/host/stage_a.mjs`, `npm run test:host`; by hand, not in the gate: it needs a watane with host 19) | a script, run after a kernel or console change and each watane bump |
| Seen | each slice's console part, by the user-sim against the frames | the acceptance step |

### 18.8 Not in the first target

The items of the index `FUNCTIONAL.md` section 5 under "In the console". Each
needs its backend first, through the kernel interface (2.3).

## Not designed yet

- The console-style profile and offer pages (index `FUNCTIONAL.md` section 5).
