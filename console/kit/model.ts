// TECHNICAL 18.2, 18.3: the session view the console shows, built from a kernel stream.
export type ToolKind = "read"|"edit"|"delete"|"move"|"search"|"execute"|"think"|"fetch"|"other";
export type ToolStatus = "pending"|"in_progress"|"completed"|"failed";
export type ToolContent =
  | { type: "content"; content: { type: "text"; text: string } }
  | { type: "diff"; path: string; oldText: string | null; newText: string }
  | { type: "terminal"; terminalId: string };
export interface ToolCall { id: string; title: string; kind: ToolKind; status: ToolStatus;
  content: ToolContent[]; locations: { path: string; line?: number }[]; rawInput?: unknown; rawOutput?: unknown }
export interface Decision { outcome: "allow"|"deny"|"none"; for?: "session"; reason?: string; by: string }
/** 9.8: the kernel's own deny reasons in words (S156; frame Main-2 "Ask cancelled · when you stopped the turn"); undefined for any other decision. */
const KERNEL_CLOSED: Record<string, string> = { cancel: "the turn was stopped", restart: "watane restarted", ended: "the connection to Claude Code ended", busy: "too many open asks" };
export const kernelClosed = (d: Decision): string | undefined =>
  d.by === "kernel" && d.outcome === "deny" && d.reason !== undefined && Object.hasOwn(KERNEL_CLOSED, d.reason) ? KERNEL_CLOSED[d.reason] : undefined;
export interface Ask { id: string; kind: "ask"|"check"; toolCallId: string; input: unknown; expiresAt: number; reach?: string; decision?: Decision }
/** The one argument of an ask's input the card names (9.4): `file_path`, `path`, `command`, `url`, `pattern`, in that order. */
export function askArg(input: unknown): string | undefined {
  if (typeof input !== "object" || input === null) return undefined;
  for (const k of ["file_path", "path", "command", "url", "pattern"]) {
    const v = (input as Record<string, unknown>)[k];
    if (typeof v === "string" && v !== "") return v;
  }
  return undefined;
}
/** The card's argument (9.4, 18.3): with an ask, its input's argument; else the call's first path; else its rawInput's argument
 *  (Claude Code titles a Bash call "Bash" and the kernel gives it no kind, so its command comes from rawInput: S221 r2 F2.1). */
export function callArg(call: ToolCall, ask?: Ask): string | undefined {
  if (ask) return askArg(ask.input);
  return call.locations[0]?.path ?? askArg(call.rawInput);
}
/** The card's name for a call (9.4): its argument (callArg), else the title. */
export function cardName(call: ToolCall, ask?: Ask): string {
  const path = callArg(call, ask);
  return path ? `${call.kind.charAt(0).toUpperCase() + call.kind.slice(1)} ${path}` : call.title;
}
export type Activity = { kind: "checking"; on?: string } | { kind: "compacting" } | { kind: "consent"; what: string };
export function isActiveTurn(turn: TurnState | null | undefined): boolean {
  return turn?.state === "running" || turn?.state === "waiting";
}
export function isFolderConsent(turn: TurnState | null | undefined): boolean {
  return turn?.state === "running" && turn.activity?.kind === "consent" && turn.activity.what.startsWith("workspace:");
}

export type TurnState =
  | { state: "running"; activity?: Activity; since: number }
  | { state: "waiting"; asks: string[]; expiresAt: number }
  | { state: "paused"; until?: number }
  | { state: "idle"; stop: { kind: "completed" } | { kind: "interrupted" } | { kind: "stopped"; limit: string } | { kind: "failed"; error: string; cause?: string } }
  | { state: "unknown" } | { state: "resume-lost" };
export type Row =
  | { kind: "user"; key: string; i?: number; text: string }
  | { kind: "agent"; key: string; i?: number; text: string; writing: boolean }
  | { kind: "thought"; key: string; i?: number; text: string; streaming: boolean; seconds?: number }
  | { kind: "explored"; key: string; reads: number; searches: number; calls: ToolCall[] }
  | { kind: "tool"; key: string; i?: number; call: ToolCall; ask?: Ask; checking?: true; ended?: true; child?: string }
  /** 9.4 `child` entry whose call has no tool row (or whose row already links another child): shown on its own, never dropped. */
  | { kind: "child"; key: string; i?: number; session: string; toolCallId: string }
  | { kind: "decision"; key: string; i?: number; who: string; what: string; reason?: string }
  | { kind: "footer"; key: string; seconds: number; tools: number; tokens?: number; stopped?: string; interrupted?: true; failed?: true }
  | { kind: "unknown"; key: string; i?: number; raw: unknown };
export interface PlanItem { content: string; status: "pending"|"in_progress"|"completed" }
/** The reducer's own bookkeeping; a reader of the view ignores it. */
export interface Internal { skip?: boolean; thoughtAt?: number; thoughtLast?: number; seq?: number; open?: { ask: Ask; title: string; call: ToolCall }[];
  /** Short decisions (9.4) whose ask entry the view did not hold: each has a placeholder decision row `e<i>` until its ask entry is read (`settleShort`). */
  shorts?: { i: number; askI: number; id: string; kind: "ask" | "check"; decision: Decision }[];
  /** The key of each ask's own decision row, by ask id (S180 r1 F1.3: a Stop relabels that row, never one with the same words). */
  decided?: Record<string, string> }
export interface SessionView {
  rows: Row[]; openAsks: string[]; turn: TurnState | null;
  queue: { n: number; input: string }[]; plan: PlanItem[] | null;
  usage: { used: number; window: number; compactAt?: number } | null;
  allows: { id: string; reach: string }[]; lastIndex: number; synced: boolean;
  /** Paging in the history behind the attach: the turn is not known yet. */
  loading: boolean;
  /** An in-band attach refusal before sync, kept apart from the session's turn. */
  attachRefusal?: string;
  x?: Internal;
}
export const emptyView: SessionView = {
  rows: [], openAsks: [], turn: null, queue: [], plan: null, usage: null,
  allows: [], lastIndex: 0, synced: false, loading: false,
};
export const SESSION_IN_ANOTHER_TAB = "This session is open in another tab.";

export interface Actions {
  /** The view's stream went to another tab: asks, Send and Stop are off (18.6 "Another tab"). */
  off?: boolean;
  /** The visible reason shared by disabled controls in the app. */
  offReasonId?: string;
  /** The asks this console answered that have no decision entry yet (9.4 rule 4), each with the open ask object it was answered for:
   * a card is answered only when its own row's ask is that object (the dock's count reads the same set). */
  answeredAsks?: ReadonlyMap<string, Ask>;
  /** A refused say rejects (2.3); the composer shows it (18.6 "Send"). */
  say(text: string): void | Promise<unknown>;
  answer(ask: string, decision: { outcome: "allow"|"deny"; for?: "session"; reason?: string }): void | Promise<void>;
  /** The card's answer: for the ask object it drew. It goes out only while that object is the open ask of its id (else it is refused, nothing sent). */
  answerDrawn?(drawn: Ask, decision: { outcome: "allow"|"deny"; for?: "session"; reason?: string }): void | Promise<void>;
  stop(): void;
  /** 2.3 `unqueue` of queued input `n`; `unknown-input` rejects when a turn took it first (18.6 "Queue"). */
  unqueue?(n: number): Promise<void>;
  /** 2.3 `interrupt` with the replacement input that starts the next turn (18.6 "Queue": Stop and send). */
  interrupt?(replacement: string): Promise<void>;
  takeBack(allowId: string): void;
  /** 18.3 `child`: opens the child's session as picking it in the sidebar does; a refusal (`unknown-session`) rejects and the open session stays. */
  openChild?(session: string): Promise<void>;
}
/** 2.3: did the kernel refuse an `answer` because the ask is already decided (a refusal whose field is `ask`, case 9)? */
export function isAskRefusal(e: unknown): boolean {
  const o = e as { field?: unknown; refusals?: { field?: unknown }[]; refusal?: { field?: unknown } } | null;
  return o?.field === "ask" || !!o?.refusals?.some((r) => r?.field === "ask") || o?.refusal?.field === "ask";
}
/** The event the page sends its scroller when the column changed size, or a card changed what holds focus: what is measured is read again. */
export const MEASURE = "wa-measure";
