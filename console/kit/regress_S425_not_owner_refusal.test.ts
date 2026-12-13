import { describe, expect, it, vi } from "vitest";
import { wataneKernel } from "./watane";
import { openSession } from "./kernel";
import { emptyView } from "./model";
import { fakeWatane } from "./watane_fake";
const direct = (stream: string, seq: number, body: string) =>
  ({ type: "stream", stream, seq, value: [...new TextEncoder().encode(body)] });
const notOwner = JSON.stringify({ _meta: { watane: { type: "error", code: "not-owner", message: "not-owner: the caller does not own this session" } } });
describe("regress_S425", () => {
  it("regress_S425_not_owner_attach_is_a_refusal_not_a_retried_unknown_event", async () => {
    vi.useFakeTimers();
    try {
      let n = 0;
      const f = fakeWatane({ "sessions.attach": () => {
        const st = `st${++n}`;
        setTimeout(() => { f.push(direct(st, 0, notOwner)); f.push({ type: "stream-end", stream: st }); }, 0);
        return { stream: st };
      } });
      let view = emptyView;
      const opened = openSession(wataneKernel(f.w), "s", (next) => { view = next; });
      await vi.advanceTimersByTimeAsync(60_000);
      const attaches = f.calls.filter((c) => c.fn === "sessions.attach").length;
      const shown = JSON.stringify(view);
      opened.close();
      expect(attaches, "a kernel refusal is final: the page should not attach again").toBe(1);
      expect(view.loading).toBe(false);
      expect(shown).not.toMatch(/"kind":"unknown"/);
      expect(shown).toMatch(/not-owner/);
    } finally { vi.useRealTimers(); }
  });
  it("unknown-session before sync is a terminal visible refusal", async () => {
    vi.useFakeTimers();
    try {
      const f = fakeWatane({ "sessions.attach": () => ({ stream: "st" }) });
      let view = emptyView;
      const opened = openSession(wataneKernel(f.w), "s", (next) => { view = next; });
      for (let i = 0; i < 5; i++) await Promise.resolve();
      f.push(direct("st", 0, JSON.stringify({ _meta: { watane: { type: "error", code: "unknown-session", message: "unknown-session: no session s" } } })));
      await vi.advanceTimersByTimeAsync(60_000);
      expect(f.calls.filter((c) => c.fn === "sessions.attach")).toHaveLength(1);
      expect(view.attachRefusal).toBe("unknown-session: no session s");
      expect(view.loading).toBe(false);
      opened.close();
    } finally { vi.useRealTimers(); }
  });
  it("s503_ac2_successful_reattach_clears_an_older_refusal", async () => {
    let n = 0;
    const f = fakeWatane({ "sessions.attach": () => ({ stream: `st${++n}` }) });
    let view = emptyView;
    const opened = openSession(wataneKernel(f.w), "s", (next) => { view = next; });
    for (let i = 0; i < 5; i++) await Promise.resolve();
    f.push(direct("st1", 0, notOwner));
    expect(view.attachRefusal).toMatch(/not-owner/);
    opened.reattach();
    await vi.waitFor(() => expect(f.calls.filter((c) => c.fn === "sessions.attach")).toHaveLength(2));
    f.push(direct("st2", 0, JSON.stringify({ _meta: { watane: { type: "synced", through: 0 } } })));
    await vi.waitFor(() => expect(view.attachRefusal).toBeUndefined());
    opened.close();
  });
});
