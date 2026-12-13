// TECHNICAL 18.2, 9.4: the console's `Kernel` over `window.watane` (host 8.4 `stream`, `stream-end`; 8.5 `watane.js`).
import type { Kernel } from "./kernel";

/** The part of `window.watane` the console uses: `call` resolves to the `{ok|err}` value, `on` opens the page's event stream. */
export interface Watane {
  call(fn: string, args: object): Promise<unknown>;
  on(handler: (message: any) => void): unknown;
}

const HOLD_MS = 10_000;
const HOLD_MAX = 1000;
const FIRST_MS = 30_000;

type Item = { seq: number; body: string };
interface Live { last: number; onMessage: (json: string) => void; onEnd: (reason: string, refusal?: boolean) => void; direct?: boolean; hosted?: boolean; parts?: { m: number; n: number; hex: string }; first?: (result: { ok: true } | { behind: number }) => void; firstTimer?: ReturnType<typeof setTimeout> }
interface Held { since: number; items: Item[]; end?: string }

function fail(kind: string, message: string, extra?: object): Error {
  return Object.assign(new Error(message), { kind }, extra);
}
const caseOf = (o: unknown): [string, unknown] => {
  if (typeof o === "string") return [o, undefined];
  const k = o && typeof o === "object" ? Object.keys(o)[0] : undefined;
  return k === undefined ? ["unknown", undefined] : [k, (o as Record<string, unknown>)[k]];
};
const outcomeOf = (o: unknown): string => caseOf(o)[0];
const decoder = new TextDecoder();
const directValue = (value: unknown): string | undefined =>
  Array.isArray(value) && value.every((n) => Number.isInteger(n) && n >= 0 && n <= 255)
    ? decoder.decode(new Uint8Array(value)) : undefined;

export function wataneKernel(w: Watane): Kernel {
  const live = new Map<string, Live>();
  const ended = new Set<string>();
  const held = new Map<string, Held>();
  const readers = new Map<string, number>();
  const driving = new Map<string, { running: boolean; queued: boolean }>();
  const pendingStarts = new Set<string>();
  let pending = 0;

  // A queued say belongs to the next turn. Keep one waiter for it until the current drive
  // returns; another call to drive during that turn would only get Busy.
  function scheduleDrive(session: string) {
    let task = driving.get(session);
    if (!task) { task = { running: false, queued: false }; driving.set(session, task); }
    task.queued = true;
    if (task.running) return;
    task.running = true;
    void (async () => {
      try {
        while (task.queued) {
          task.queued = false;
          try { await call("sessions.drive", { session }); }
          catch { /* the turn's committed end or refusal is read through attach */ }
        }
      } finally { task.running = false; driving.delete(session); }
    })();
  }

  const deliver = (id: string, s: Live, items: Item[]) => {
    for (const it of [...items].sort((a, b) => a.seq - b.seq)) {
      if (typeof it.seq !== "number" || it.seq <= s.last) continue;
      s.last = it.seq;
      s.onMessage(it.body);
    }
  };
  const finish = (id: string, s: Live, reason: string, refusal = false) => {
    if (live.get(id) !== s) return;
    clearTimeout(s.firstTimer);
    live.delete(id); ended.add(id);
    s.onEnd(reason, refusal);
  };
  const settleFirst = (s: Live, result: { ok: true } | { behind: number }) => {
    clearTimeout(s.firstTimer);
    s.first?.(result); s.first = undefined;
  };
  const hold = (id: string, f: (h: Held) => void) => {
    if (!pending || ended.has(id)) return;
    const now = Date.now();
    let h = held.get(id);
    if (h && now - h.since > HOLD_MS) { held.delete(id); h = undefined; }
    if (!h) { h = { since: now, items: [] }; held.set(id, h); }
    f(h);
  };

  // The page adapter returns a direct stream handle. Its first item can precede the call reply,
  // so retain early items until the handle is known. A new page connection ends old handles.
  w.on((m: any) => {
    if (m?.type === "connection" && typeof m.previous === "string") {
      for (const [id, s] of live) if (s.direct) { settleFirst(s, { ok: true }); finish(id, s, "gone"); }
      return;
    }
    if (!m || (m.type !== "stream" && m.type !== "stream-end") || typeof m.stream !== "string") return;
    const id: string = m.stream;
    const s = live.get(id);
    if (m.type === "stream") {
      const body = directValue(m.value);
      if (body !== undefined) {
        if (s) deliverDirect(id, s, { seq: Number.isSafeInteger(m.seq) ? m.seq : s.last + 1, body });
        else hold(id, (h) => { if (h.end === undefined && h.items.length < HOLD_MAX) h.items.push({ seq: Number.isSafeInteger(m.seq) ? m.seq : (h.items.at(-1)?.seq ?? -1) + 1, body }); });
      } else if (Array.isArray(m.items)) {
        if (s) deliver(id, s, m.items);
        else hold(id, (h) => { if (h.end === undefined) for (const it of m.items) if (h.items.length < HOLD_MAX) h.items.push(it); });
      }
    } else if (s) { settleFirst(s, { ok: true }); finish(id, s, s.hosted && m.outcome === undefined ? "replaced" : outcomeOf(m.outcome ?? "closed")); }
    else hold(id, (h) => { h.end ??= outcomeOf(m.outcome); });
  });

  function deliverDirect(id: string, s: Live, item: Item) {
    if (!Number.isInteger(item.seq) || item.seq <= s.last) return;
    if (item.body === "") { s.last = item.seq; return; }
    s.last = item.seq;
    let body = item.body;
    let error: any;
    try {
      const parsed = JSON.parse(body);
      const frame = parsed?._meta?.watane;
      if (frame?.type === "wire-part") {
        if (!Number.isInteger(frame.n) || !Number.isInteger(frame.m) || frame.n < 1 || frame.n > frame.m || frame.m > 256 ||
            typeof frame.hex !== "string" || frame.hex.length > 32768 || !/^(?:[0-9a-f]{2})*$/.test(frame.hex) ||
            (s.parts ? frame.m !== s.parts.m || frame.n !== s.parts.n + 1 : frame.n !== 1)) {
          finish(id, s, "unreadable wire part", true); return;
        }
        s.parts = { m: frame.m, n: frame.n, hex: (s.parts?.hex ?? "") + frame.hex };
        if (frame.n < frame.m) return;
        const hex = s.parts.hex; s.parts = undefined;
        body = decoder.decode(Uint8Array.from({ length: hex.length / 2 }, (_, n) => parseInt(hex.slice(n * 2, n * 2 + 2), 16)));
      }
      const joined = JSON.parse(body);
      error = joined?._meta?.watane?.type === "error" ? joined._meta.watane : joined;
    } catch { finish(id, s, "unreadable wire part", true); return; }
    if (error?.type === "error") {
      if (error.code === "behind" && Number.isSafeInteger(error.through) && s.first) {
        const first = s.first; clearTimeout(s.firstTimer); s.first = undefined; live.delete(id); ended.add(id);
        first({ behind: error.through });
      } else {
        settleFirst(s, { ok: true });
        const code = typeof error.code === "string" ? error.code : "error";
        const message = typeof error.message === "string" ? error.message : undefined;
        finish(id, s, message?.startsWith(`${code}:`) ? message : `${code}${message ? `: ${message}` : ""}`, true);
      }
      return;
    }
    settleFirst(s, { ok: true });
    s.onMessage(body);
  }

  /** The `{ok}` payload of a call, or an `Error` whose `kind` is the case name. */
  async function call(fn: string, args: object): Promise<unknown> {
    let r: any;
    try { r = await w.call(fn, args); }
    catch (e) { throw fail("host", `${fn} failed: ${(e as Error)?.message ?? String(e)}`); }
    if (r && typeof r === "object" && "ok" in r) return r.ok;
    if ((fn === "sessions.attach" || fn === "owner-reader.attach") && r && typeof r === "object" && (typeof r.stream === "string" || (r.body && typeof r.body.stream === "string"))) return r;
    if (r && typeof r === "object" && "err" in r) {
      const [kind, payload] = caseOf(r.err);
      const msg = typeof payload === "string" ? payload : payload === undefined ? "" : JSON.stringify(payload);
      throw fail(kind, `${fn}: ${kind}${msg ? ` (${msg})` : ""}`, { payload, ...(kind === "refused" && Array.isArray(payload) ? { refusals: payload } : {}) });
    }
    throw fail("unreadable", `${fn} returned an unreadable value`);
  }

  /** `profiles` and `check` return a bare list in the WIT (2.3: no `result`), so the host's value is the array itself; a fake that wraps it in `{ok}` reads the same. */
  async function list(fn: string, args: object): Promise<unknown> {
    let r: any;
    try { r = await w.call(fn, args); }
    catch (e) { throw fail("host", `${fn} failed: ${(e as Error)?.message ?? String(e)}`); }
    return r && typeof r === "object" && !Array.isArray(r) && "ok" in r ? r.ok : r;
  }

  return {
    async attach(session, after, onMessage, onEnd) {
      pending++;
      try {
        let id: unknown;
        try {
          try { id = await call("owner-reader.attach", { session, after, caps: "{}" }); }
          catch (e) {
            if ((e as any)?.kind !== "host") throw e;
            id = await call("sessions.attach", { session, after, caps: "{}" });
          }
        }
        catch (e) {
          const n = (e as any)?.kind === "behind" ? (e as any).payload : undefined;
          if (typeof n === "number") return { behind: n };
          throw e;
        }
        if (typeof id === "object" && id !== null && "reader" in id && typeof (id as { reader: unknown }).reader === "number")
          readers.set(session, (id as { reader: number }).reader);
        const value = typeof id === "object" && id !== null && "body" in id ? (id as { body: unknown }).body : id;
        const direct = typeof value === "object" && value !== null && typeof (value as { stream?: unknown }).stream === "string";
        const stream = direct ? (value as { stream: string }).stream : value;
        if (typeof stream !== "string") throw fail("unreadable", "sessions.attach: the stream id is not a string");
        const opened = await new Promise<{ ok: true } | { behind: number }>((resolve, reject) => {
          const received = (json: string) => {
            onMessage(json);
            // A reloaded page can inherit an awaiting first turn. This current
            // state is delivered only after the host accepts the reader record.
            try {
              const state = JSON.parse(json)?._meta?.watane;
              if (state?.type === "turn" && state.state?.state === "idle" && state.state?.stop?.kind === "awaiting-drive" && !driving.has(session)) {
                pendingStarts.delete(session);
                scheduleDrive(session);
              }
            } catch { /* the reducer handles unreadable items */ }
          };
          const s: Live = { last: direct ? -1 : 0, onMessage: received, onEnd, direct, hosted: typeof id === "object" && id !== null && "reader" in id && (id as {reader: unknown}).reader !== 0, ...(direct ? { first: resolve } : {}) };
          live.set(stream, s); ended.delete(stream);
          if (direct) s.firstTimer = setTimeout(() => {
            if (live.get(stream) !== s || !s.first) return;
            live.delete(stream); ended.add(stream); s.first = undefined;
            reject(fail("unreadable", "sessions.attach: no first item"));
          }, FIRST_MS);
          const h = held.get(stream);
          held.delete(stream);
          if (h && Date.now() - h.since <= HOLD_MS) {
            if (direct) for (const item of h.items) deliverDirect(stream, s, item);
            else deliver(stream, s, h.items);
            if (h.end !== undefined && live.get(stream) === s) { settleFirst(s, { ok: true }); finish(stream, s, h.end); }
          }
          if (!direct) resolve({ ok: true });
        });
        if ("ok" in opened && pendingStarts.delete(session) && !driving.has(session)) scheduleDrive(session);
        return opened;
      } finally {
        if (--pending === 0) held.clear();
      }
    },
    detach(session) {
      const reader = readers.get(session);
      readers.delete(session);
      if (reader) void w.call("owner-reader.attach", { session, after: 0, caps: JSON.stringify({ detach: reader }) }).catch(() => {});
    },
    async read(session, after, max) {
      const o = (await call("sessions.read", { session, after, before: null, max })) as { entries?: unknown };
      if (!o || !Array.isArray(o.entries)) throw fail("unreadable", "sessions.read: no entries");
      return o.entries.map((e) => (typeof e === "string" ? e : JSON.stringify(e)));
    },
    async start(key, profile, overlay, input, folder) {
      const fn = folder === undefined ? "sessions.start" : "sessions.start-in-folder";
      const r = await call(fn, { key, profile, overlay, input, ...(folder === undefined ? {} : { folder }) });
      if (typeof r !== "string") throw fail("unreadable", `${fn}: the session id is not a string`);
      pendingStarts.add(r);
      return r;
    },
    async profiles() {
      const r = await list("sessions.profiles", {});
      if (!Array.isArray(r)) throw fail("unreadable", "sessions.profiles: not a list");
      return r as { name: string; backend: string; model?: string | null }[];
    },
    async check(profile, overlay) {
      const r = await list("sessions.check", { profile, overlay });
      if (!Array.isArray(r)) throw fail("unreadable", "sessions.check: not a list");
      return r as { field: string; backend: string; model: string; reason: string }[];
    },
    async say(session, key, input) {
      const r = await call("sessions.say", { session, key, input });
      scheduleDrive(session);
      return typeof r === "number" ? r : 0;
    },
    async answer(session, key, ask, decision) { await call("sessions.answer", { session, key, ask, decision }); },
    async cancel(session) { await w.call("sessions.cancel", { session }); },
    async interrupt(session, replacement) { await call("sessions.interrupt", { session, replacement: replacement ?? null }); },
    async unqueue(session, n) { await call("sessions.unqueue", { session, n }); },
    async takeBack(session, allow) { await call("sessions.take-back", { session, allow }); },
  };
}
