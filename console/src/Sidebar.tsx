// TECHNICAL 18.4-18.6: the sidebar, 260 px, hidden under 760 px: Agents, the off "+ New session", rows grouped by state.
import { useEffect, useRef, useState } from "react";
import { errorWords, type TurnState } from "../kit";
import { metaOf, type SessionInfo } from "./Header";

export type SessionShape = "needs" | "running" | "paused" | "idle" | "unknown" | "failed";
export interface SidebarSession { id: string; title: string; place: string; meta: string; state: SessionShape }

const WORD: Record<SessionShape, string> = { needs: "Needs you", running: "Running", paused: "Paused", idle: "Idle", unknown: "Unknown", failed: "Cannot open" };
const GLYPH: Record<SessionShape, string> = { needs: "g-ask", running: "g-run", paused: "g-pause", idle: "g-idle", unknown: "g-unknown", failed: "g-failed" };
/** Drift tokens only (TECHNICAL 18.4): each keeps 4.5:1 with the letter's `--surface` in both themes (test/drift_S261.test.ts). */
const COLORS = ["var(--ok)", "var(--muted)", "var(--accent)", "var(--warn)", "var(--ink)"];
const colorOf = (place: string) => {
  let h = 0;
  for (const c of place) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return COLORS[h % COLORS.length];
};

export function shapeOf(turn: TurnState["state"] | undefined): SessionShape {
  switch (turn) {
    case "waiting": return "needs";
    case "running": return "running";
    case "paused": return "paused";
    case "unknown": case "resume-lost": return "unknown";
    default: return "idle";
  }
}
type Group = "needs" | "running" | "recent";
const groupOf = (s: SessionShape): Group => (s === "needs" ? "needs" : s === "running" ? "running" : "recent");
const GROUPS: [Group, string][] = [["needs", "Needs you"], ["running", "Running"], ["recent", "Recent"]];
const OFF = "Not in this console yet.";

function Row({ s, on, onOpen }: { s: SidebarSession; on?: boolean; onOpen?: () => void }) {
  return (
    <button type="button" className="wa-srow" aria-current={on ? "true" : undefined} onClick={onOpen}>
      <span className="wa-mono" aria-hidden="true" style={{ background: colorOf(s.place) }}>{s.place.charAt(0).toUpperCase()}</span>
      <span className="wa-stext"><span className="wa-stitle">{s.title}</span><span className="wa-smeta">{s.meta}</span></span>
      <span className={`glyph ${GLYPH[s.state]}`} role="img" aria-label={WORD[s.state]} />
    </button>
  );
}

/** `info` is absent in the new-session view (no session is open); `onNew` makes New session work (served by watane). */
export function Sidebar({ info, turn, refused, needs, sessions = [], onNew, onOpen }: { info?: SessionInfo; turn?: TurnState["state"]; refused?: boolean; needs?: boolean; sessions?: SidebarSession[]; onNew?: () => void; onOpen?: (id: string) => Promise<void> }) {
  const [err, setErr] = useState<string | null>(null);
  const pick = (id: string) => () => { setErr(null); if (onOpen) onOpen(id).catch((e) => setErr(errorWords(e))); };
  const [held, setHeld] = useState<Group | null>(null);
  const [over, setOver] = useState(false);
  // React flushes mouseleave at continuous priority, so a leave can still be pending when a sync render runs: the hold effect
  // reads this ref, which a native listener keeps current, and never starts a hold for a pointer that has left.
  const navRef = useRef<HTMLElement>(null);
  const overNow = useRef(false);
  useEffect(() => {
    const nav = navRef.current!;
    const inside = (e: MouseEvent) => e.relatedTarget instanceof Node && nav.contains(e.relatedTarget);
    const enter = (e: MouseEvent) => { if (!inside(e)) overNow.current = true; };
    const leave = (e: MouseEvent) => { if (!inside(e)) overNow.current = false; };
    nav.addEventListener("mouseover", enter); nav.addEventListener("mouseout", leave);
    return () => { nav.removeEventListener("mouseover", enter); nav.removeEventListener("mouseout", leave); };
  }, []);
  // an open ask puts the row under Needs you, except once the turn has ended (idle): then the ask can no longer be answered
  const live = refused ? "failed" : turn === "waiting" && needs === false ? "running" : needs && turn !== "idle" ? "needs" : shapeOf(turn);
  // The hold begins once the state is known: a pointer already over the list before the first turn holds nothing.
  useEffect(() => { if (over && overNow.current && (turn !== undefined || refused)) setHeld((h) => h ?? groupOf(live)); }, [over, turn, needs, refused, live]);
  const group = held ?? groupOf(live);
  const cur: SidebarSession | null = info ? { id: info.id, title: info.title, place: info.place ?? (info.workspace || info.profile), meta: info.place ? `${info.place} · ${info.provider}` : metaOf(info), state: live } : null;
  const others = sessions.filter((s) => s.id !== info?.id);
  return (
    <nav ref={navRef} className="wa-sidebar" aria-label="Sessions" onMouseEnter={() => setOver(true)} onMouseLeave={() => { setOver(false); setHeld(null); }}>
      <div className="wa-brand">
        <span className="wa-markshape" aria-hidden="true">
          <i style={{ background: "var(--grad-1)" }} /><i style={{ background: "var(--grad-2)", borderRadius: "50%" }} /><i style={{ background: "var(--grad-3)", transform: "rotate(45deg)" }} />
        </span>
        <h2 className="wa-sidebar-title">Agents</h2>
      </div>
      <button type="button" className="wa-newbtn" {...(onNew ? { onClick: onNew } : { "aria-disabled": true, "aria-describedby": "wa-off-new", onClick: (e: { preventDefault(): void }) => e.preventDefault() })}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
        New session
      </button>
      {onNew ? null : <span id="wa-off-new" className="wa-control-reason">{OFF}</span>}
      {err ? <p className="wa-child-err" role="alert">{err}</p> : null}
      {GROUPS.map(([g, label]) => {
        const rows = others.filter((s) => groupOf(s.state) === g);
        const here = group === g;
        if (!rows.length && !(here && cur)) return null;
        return (
          <div className="wa-group" key={g}>
            <div className="wa-glabel">{label}</div>
            {here && cur ? <Row s={cur} on /> : null}
            {rows.map((s) => <Row key={s.id} s={s} onOpen={onOpen ? pick(s.id) : undefined} />)}
          </div>
        );
      })}
      {/* 18.1: the profile manager is its own document of the same page; the console calls no `manage` function */}
      <a className="wa-profiles" href="manager/index.html" target="_blank" rel="noopener">Profiles</a>
    </nav>
  );
}
