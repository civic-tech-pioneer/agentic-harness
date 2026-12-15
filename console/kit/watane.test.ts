// S32-3 AC1-AC3: the Kernel over `window.watane`.
import { describe, expect, it, vi } from "vitest";
import { wataneKernel } from "./watane";
import { isAskRefusal } from "./model";
import { openSession } from "./kernel";
import { emptyView } from "./model";
import { entry, fakeWatane, items, synced } from "./watane_fake";

const noop = () => {};
const direct = (stream: string, seq: number, body: string) =>
  ({ type: "stream", stream, seq, value: [...new TextEncoder().encode(body)] });
const kernelError = (e: object) => JSON.stringify({ _meta: { watane: e } });

describe("in-band errors as the kernel writes them", () => {
  it("kernel_behind_error_is_paged_not_delivered", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    await Promise.resolve();
    f.push(direct("st", 0, kernelError({ type: "error", code: "behind", message: "Read pages before attaching", through: 300 })));
    f.push({ type: "stream-end", stream: "st" });
    expect(await opened).toEqual({ behind: 300 });
    expect(got).toEqual([]);
  });
  it("kernel_not_owner_error_ends_the_attach", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const got: string[] = []; const ends: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), (r) => ends.push(r));
    await Promise.resolve();
    f.push(direct("st", 0, kernelError({ type: "error", code: "not-owner", message: "not-owner: the caller does not own this session" })));
    await opened;
    expect(got).toEqual([]);
    expect(ends[0]).toMatch(/^not-owner/);
  });
});

describe("S425-17 direct async attachment", () => {
  it("ac1_reads_direct_bytes_in_order_once", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    await Promise.resolve();
    f.push(direct("st", 0, entry(1, "one")));
    f.push(direct("st", 0, entry(1, "one")));
    f.push(direct("st", 1, synced(1)));
    expect(await opened).toEqual({ ok: true });
    expect(got).toEqual([entry(1, "one"), synced(1)]);
  });
  it("ac3_returns_the_in_band_behind_index", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    await Promise.resolve();
    f.push(direct("st", 0, kernelError({ type: "error", code: "behind", message: "Read pages before attaching", through: 300 })));
    expect(await opened).toEqual({ behind: 300 });
    expect(got).toEqual([]);
  });
  it("ac2_names_a_terminal_consent_cause", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const ends: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, noop, (reason) => ends.push(reason));
    await Promise.resolve();
    f.push(direct("st", 0, synced(0)));
    await opened;
    f.push(direct("st", 1, kernelError({ type: "error", code: "consent-refused", message: "workspace consent withdrawn" })));
    expect(ends).toEqual(["consent-refused: workspace consent withdrawn"]);
  });
  it("ac1_reattaches_after_a_replaced_page_connection", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const ends: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, noop, (reason) => ends.push(reason));
    await Promise.resolve();
    f.push(direct("st", 0, synced(0)));
    await opened;
    f.push({ type: "connection", id: "new", previous: "old" });
    expect(ends).toEqual(["gone"]);
  });
  it("reads direct values without page sequence fields in arrival order", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    const value = (body: string) => ({ type: "stream", stream: "st", value: [...new TextEncoder().encode(body)] });
    f.push(value(entry(1, "early")));
    await Promise.resolve();
    f.push(value(entry(2, "later")));
    expect(await opened).toEqual({ ok: true });
    expect(got).toEqual([entry(1, "early"), entry(2, "later")]);
  });
  it("keeps arrival order for unsequenced values after the handle is known", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    const value = (body: string) => ({ type: "stream", stream: "st", value: [...new TextEncoder().encode(body)] });
    for (let i = 0; i < 5; i++) await Promise.resolve();
    f.push(value(synced(0)));
    expect(await opened).toEqual({ ok: true });
    f.push(value(entry(1, "live")));
    f.push(value(entry(2, "later")));
    expect(got).toEqual([synced(0), entry(1, "live"), entry(2, "later")]);
  });
  it("ends a direct attach with no first item", async () => {
    vi.useFakeTimers();
    try {
      const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
      const opened = wataneKernel(f.w).attach("s", 0, noop, noop);
      await Promise.resolve();
      const failed = expect(opened).rejects.toMatchObject({ kind: "unreadable", message: "sessions.attach: no first item" });
      await vi.advanceTimersByTimeAsync(30_000);
      await failed;
    } finally { vi.useRealTimers(); }
  });
  it("ac2_the_direct_turn_cause_reaches_the_console_view", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ stream: "st" }) });
    let view = emptyView;
    const opened = openSession(wataneKernel(f.w), "s", (next) => { view = next; });
    await vi.waitFor(() => expect(f.calls.some((c) => c.fn === "owner-reader.attach")).toBe(true));
    f.push(direct("st", 0, synced(0)));
    f.push(direct("st", 1, JSON.stringify({ _meta: { watane: { type: "turn", state: { state: "idle", stop: { kind: "failed", error: "provider-ended", cause: "consent-refused" } } } } })));
    await vi.waitFor(() => expect(view.turn).toMatchObject({ state: "idle", stop: { cause: "consent-refused" } })); // AGT-F-29
    opened.close();
  });
});

describe("S425-18 async turns", () => {
  it("s480_r1_reloaded_page_drives_an_inherited_awaiting_turn_once", async () => {
    let finishDrive!: (value: unknown) => void;
    const drive = new Promise((resolve) => { finishDrive = resolve; });
    const f = fakeWatane({ "owner-reader.attach": () => ({ reader: 2, body: { stream: "st" } }), "sessions.drive": () => drive });
    const k = wataneKernel(f.w);
    const opening = k.attach("s1", 0, noop, noop);
    await Promise.resolve();
    f.push(direct("st", 0, JSON.stringify({ _meta: { watane: { type: "turn", state: { state: "idle", stop: { kind: "awaiting-drive" } } } } })));
    f.push(direct("st", 1, synced(1)));
    expect(await opening).toEqual({ ok: true });
    await vi.waitFor(() => expect(f.calls.filter((c) => c.fn === "sessions.drive")).toEqual([{ fn: "sessions.drive", args: { session: "s1" } }]));
    finishDrive({ ok: null });
    for (let i = 0; i < 4; i++) await Promise.resolve();
    expect(f.calls.filter((c) => c.fn === "sessions.drive")).toHaveLength(1);
  });
  it("s480_r1_first_ask_waits_for_the_page_reader_before_drive", async () => {
    const f = fakeWatane({
      "sessions.start": () => ({ ok: "s1" }),
      "owner-reader.attach": () => ({ reader: 1, body: { stream: "st" } }),
      "sessions.drive": () => ({ ok: null }),
    });
    const k = wataneKernel(f.w);
    expect(await k.start("k", "p", "{}", "hello")).toBe("s1");
    expect(f.calls.map((c) => c.fn)).toEqual(["sessions.start"]);
    const opening = k.attach("s1", 0, noop, noop);
    await Promise.resolve();
    f.push(direct("st", 0, synced(1)));
    expect(await opening).toEqual({ ok: true });
    await vi.waitFor(() => expect(f.calls.map((c) => c.fn)).toEqual(["sessions.start", "owner-reader.attach", "sessions.drive"]));
  });
  it("ac1_drives_the_first_turn_after_start", async () => {
    const f = fakeWatane({ "sessions.start": () => ({ ok: "s1" }), "owner-reader.attach": () => ({ ok: "st" }), "sessions.drive": () => ({ ok: null }) });
    const k = wataneKernel(f.w);
    const id = await k.start("k", "p", "{}", "hello");
    expect(id).toBe("s1");
    expect(f.calls.map((c) => c.fn)).toEqual(["sessions.start"]);
    await k.attach(id, 0, noop, noop);
    expect(f.calls.map((c) => c.fn)).toEqual(["sessions.start", "owner-reader.attach", "sessions.drive"]);
  });
  it("ac1_a_queued_say_drives_after_the_current_turn", async () => {
    let finish!: (value: unknown) => void;
    const f = fakeWatane({
      "sessions.start": () => ({ ok: "s1" }),
      "owner-reader.attach": () => ({ ok: "st" }),
      "sessions.say": () => ({ ok: 2 }),
      "sessions.drive": () => new Promise((resolve) => { finish = resolve; }),
    });
    const k = wataneKernel(f.w);
    await k.start("k", "p", "{}", "first");
    await k.attach("s1", 0, noop, noop);
    await k.say("s1", "k2", "second");
    expect(f.calls.filter((c) => c.fn === "sessions.drive")).toHaveLength(1);
    finish({ ok: null });
    await vi.waitFor(() => expect(f.calls.filter((c) => c.fn === "sessions.drive")).toHaveLength(2));
    finish({ ok: null });
  });
});

describe("S32-3 AC1", () => {
  it("ac1_attach_sends_the_call_and_maps_ok_and_behind", async () => {
    const f = fakeWatane({ "owner-reader.attach": (a) => (a.after === 0 ? { ok: "st1" } : { err: { behind: 300 } }) });
    const k = wataneKernel(f.w);
    expect(await k.attach("s1", 0, noop, noop)).toEqual({ ok: true });
    expect(f.calls[0]).toEqual({ fn: "owner-reader.attach", args: { session: "s1", after: 0, caps: "{}" } });
    expect(await k.attach("s1", 5, noop, noop)).toEqual({ behind: 300 });
  });
  it("ac1_other_errors_reject_with_the_case_as_kind", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ err: { backend: "no provider" } }), "sessions.say": () => ({ err: "unknown-session" }) });
    const k = wataneKernel(f.w);
    const e = await k.attach("s", 0, noop, noop).catch((x) => x);
    expect(e).toBeInstanceOf(Error);
    expect(e.kind).toBe("backend");
    expect(e.message).toContain("no provider");
    expect((await k.say("s", "k", "hi").catch((x) => x)).kind).toBe("unknown-session");
  });
  it("ac1_a_host_failure_rejects", async () => {
    const k = wataneKernel(fakeWatane({}).w);
    await expect(k.say("s", "k", "x")).rejects.toThrow(/sessions.say/);
  });
  it("ac1_read_and_the_calls_use_the_names", async () => {
    const f = fakeWatane({
      "sessions.read": () => ({ ok: { entries: [entry(1, "a")], last: 1 } }),
      "sessions.say": () => ({ ok: 7 }), "sessions.answer": () => ({ ok: null }),
      "sessions.drive": () => ({ ok: null }),
      "sessions.interrupt": () => ({ ok: null }), "sessions.take-back": () => ({ ok: null }),
    });
    const k = wataneKernel(f.w);
    // AGT-F-45
    expect(await k.read("s", 0, 10)).toEqual([entry(1, "a")]);
    expect(await k.say("s", "k", "hi")).toBe(7);
    await k.answer("s", "k", "a1", '{"allow":true}');
    await k.interrupt("s");
    await k.takeBack("s", "al1");
    expect(f.calls.map((c) => c.fn)).toEqual(["sessions.read", "sessions.say", "sessions.drive", "sessions.answer", "sessions.interrupt", "sessions.take-back"]);
    expect(f.calls[3].args).toEqual({ session: "s", key: "k", ask: "a1", decision: '{"allow":true}' });
    expect(f.calls[4].args).toEqual({ session: "s", replacement: null });
    expect(f.calls[5].args).toEqual({ session: "s", allow: "al1" });
  });
  it("ac1_refused_carries_refusals_for_isAskRefusal", async () => {
    const f = fakeWatane({ "sessions.answer": () => ({ err: { refused: [{ field: "ask", backend: "", model: "", reason: "decided" }] } }) });
    const e = await wataneKernel(f.w).answer("s", "k", "a", "{}").catch((x) => x);
    expect(e.kind).toBe("refused");
    expect(isAskRefusal(e)).toBe(true);
  });
});

describe("S32-3 AC2", () => {
  it("ac2_items_go_in_seq_order_and_a_redelivered_batch_shows_nothing_twice", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ ok: "st" }) });
    const got: string[] = [];
    await wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    f.push({ ...items([2, "b"], [1, "a"]), stream: "st" });
    f.push({ ...items([1, "a"], [2, "b"], [3, "c"]), stream: "st" });
    expect(got).toEqual(["a", "b", "c"]);
  });
  it("ac2_items_before_the_attach_answers_are_held_then_delivered_in_order", async () => {
    let answer!: (v: unknown) => void;
    const f = fakeWatane({ "owner-reader.attach": () => new Promise((r) => { answer = r; }) });
    const got: string[] = [];
    const p = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    f.push({ ...items([2, "b"]), stream: "st" });
    f.push({ ...items([1, "a"]), stream: "st" });
    f.push({ ...items([1, "x"]), stream: "other" });
    expect(got).toEqual([]);
    answer({ ok: "st" });
    await p;
    expect(got).toEqual(["a", "b"]);
  });
  it("ac2_held_items_expire_after_10s_and_cap_at_1000", async () => {
    vi.useFakeTimers();
    try {
      let answer!: (v: unknown) => void;
      const f = fakeWatane({ "owner-reader.attach": () => new Promise((r) => { answer = r; }) });
      const got: string[] = [];
      const k = wataneKernel(f.w);
      const p = k.attach("s", 0, (j) => got.push(j), noop);
      f.push({ ...items(...Array.from({ length: 1200 }, (_, n): [number, string] => [n + 1, "x"])), stream: "st" });
      answer({ ok: "st" });
      await p;
      expect(got.length).toBe(1000);
      let answer2!: (v: unknown) => void;
      f.w.call = async () => new Promise((r) => { answer2 = r; });
      const got2: string[] = [];
      const p2 = k.attach("s", 0, (j) => got2.push(j), noop);
      f.push({ ...items([1, "old"]), stream: "st2" });
      vi.advanceTimersByTime(10_001);
      answer2({ ok: "st2" });
      await p2;
      expect(got2).toEqual([]);
    } finally { vi.useRealTimers(); }
  });
  it("ac2_ac3_a_stream_end_before_the_attach_answers_ends_it_after_its_held_items", async () => {
    let answer!: (v: unknown) => void;
    const f = fakeWatane({ "owner-reader.attach": () => new Promise((r) => { answer = r; }) });
    const got: string[] = [], ends: string[] = [];
    const p = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), (r) => ends.push(r));
    f.push({ ...items([1, "a"]), stream: "st" });
    f.push({ type: "stream-end", stream: "st", outcome: "lagging" });
    f.push({ ...items([2, "b"]), stream: "st" });
    f.push({ type: "stream-end", stream: "st", outcome: { failed: "late" } });
    answer({ ok: "st" });
    await p;
    expect(got).toEqual(["a"]);
    expect(ends).toEqual(["lagging"]);
  });
  it("ac2_items_of_unknown_streams_are_ignored", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ ok: "st" }) });
    const got: string[] = [];
    await wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    f.push({ ...items([1, "x"]), stream: "zzz" });
    expect(got).toEqual([]);
  });
});

describe("S32-3 AC3", () => {
  it("ac3_stream_end_calls_onEnd_once_with_the_case_and_later_items_are_ignored", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ ok: "st" }) });
    const got: string[] = [], ends: string[] = [];
    await wataneKernel(f.w).attach("s", 0, (j) => got.push(j), (r) => ends.push(r));
    f.push({ type: "stream-end", stream: "st", outcome: { failed: "boom" } });
    f.push({ type: "stream-end", stream: "st", outcome: "lagging" });
    f.push({ ...items([1, "a"]), stream: "st" });
    expect(ends).toEqual(["failed"]);
    expect(got).toEqual([]);
  });
  it("ac3_lagging_then_reattach_shows_1_to_5_once_each", async () => {
    vi.useFakeTimers();
    try {
      let n = 0;
      const f = fakeWatane({ "owner-reader.attach": () => ({ ok: `st${++n}` }) });
      let view = emptyView;
      const h = openSession(wataneKernel(f.w), "s", (v) => { view = v; });
      await vi.advanceTimersByTimeAsync(50);
      f.push({ ...items([1, entry(1, "one")], [2, entry(2, "two")], [3, entry(3, "three")], [4, synced(0)]), stream: "st1" });
      await vi.advanceTimersByTimeAsync(50);
      f.push({ type: "stream-end", stream: "st1", outcome: "lagging" });
      await vi.advanceTimersByTimeAsync(500);
      expect(f.calls.map((c) => c.args.after)).toEqual([0, 3]);
      f.push({ ...items([1, entry(4, "four")], [2, entry(5, "five")]), stream: "st2" });
      await vi.advanceTimersByTimeAsync(50);
      const texts = view.rows.map((r) => JSON.stringify(r)).map((j) => ["one", "two", "three", "four", "five"].filter((w) => j.includes(`"${w}"`))[0]);
      expect(texts).toEqual(["one", "two", "three", "four", "five"]);
      h.close();
    } finally { vi.useRealTimers(); }
  });
});

describe("S32-3 changed", () => {
  it("changed_after_every_item_neither_ends_the_stream_nor_reattaches", async () => {
    vi.useFakeTimers();
    try {
      const f = fakeWatane({ "owner-reader.attach": () => ({ ok: "st1" }) });
      let view = emptyView;
      const h = openSession(wataneKernel(f.w), "s", (v) => { view = v; });
      await vi.advanceTimersByTimeAsync(50);
      const names = ["one", "two", "three", "four", "five"];
      f.push({ ...items([1, synced(0)]), stream: "st1" });
      for (let n = 1; n <= 5; n++) {
        f.push({ ...items([n + 1, entry(n, names[n - 1])]), stream: "st1" });
        f.push({ type: "changed" });
        await vi.advanceTimersByTimeAsync(1100);
      }
      expect(f.calls.map((c) => c.args.after)).toEqual([0]);
      const texts = view.rows.map((r) => JSON.stringify(r)).map((j) => names.filter((w) => j.includes(`"${w}"`))[0]);
      expect(texts).toEqual(names);
      h.close();
    } finally { vi.useRealTimers(); }
  });
});

describe("S480 rc.6 host attachment record", () => {
  it("ac1_reads_the_body_stream_from_the_verified_reader_record", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ reader: 7, body: { stream: "reader-7" } }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    await Promise.resolve();
    f.push(direct("reader-7", 0, JSON.stringify({ _meta: { watane: { type: "synced", through: 0 } } })));
    expect(await opened).toEqual({ ok: true });
    expect(got).toHaveLength(1);
    const ended: string[] = [];
    const again = wataneKernel(f.w).attach("s", 0, noop, (reason) => ended.push(reason));
    await Promise.resolve();
    f.push(direct("reader-7", 1, JSON.stringify({ _meta: { watane: { type: "synced", through: 0 } } })));
    await again;
    f.push({ type: "stream-end", stream: "reader-7" });
    expect(ended).toEqual(["replaced"]);
  });
  it("ac1_joins_bounded_host_parts_into_one_transcript_item", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ reader: 8, body: { stream: "reader-8" } }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    await Promise.resolve();
    const body = JSON.stringify({ _meta: { watane: { type: "synced", through: 0 } } });
    const hex = [...new TextEncoder().encode(body)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
    const half = hex.length / 2;
    const part = (n: number, value: string) => JSON.stringify({ _meta: { watane: { type: "wire-part", n, m: 2, hex: value } } });
    f.push(direct("reader-8", 0, part(1, hex.slice(0, half))));
    expect(got).toEqual([]);
    f.push(direct("reader-8", 1, part(2, hex.slice(half))));
    expect(await opened).toEqual({ ok: true });
    expect(got).toEqual([body]);
  });
  it("ac2_closes_only_the_generation_this_page_opened", async () => {
    const f = fakeWatane({ "owner-reader.attach": (args) => args.caps.includes("detach") ? { reader: 0, body: { stream: "closed" } } : { reader: 7, body: { stream: "reader-7" } } });
    const kernel = wataneKernel(f.w);
    const opened = kernel.attach("s", 0, noop, noop);
    await Promise.resolve();
    f.push(direct("reader-7", 0, JSON.stringify({ _meta: { watane: { type: "synced", through: 0 } } })));
    await opened;
    kernel.detach?.("s");
    const detach = f.calls.find((call) => JSON.parse(call.args.caps).detach === 7);
    expect(detach?.args.session).toBe("s");
  });
  it("ac2_ignores_a_zero_byte_host_presence_probe", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ reader: 7, body: { stream: "reader-7" } }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    await Promise.resolve();
    f.push(direct("reader-7", 0, ""));
    f.push(direct("reader-7", 1, JSON.stringify({ _meta: { watane: { type: "synced", through: 0 } } })));
    expect(await opened).toEqual({ ok: true });
    expect(got).toHaveLength(1);
  });
});
