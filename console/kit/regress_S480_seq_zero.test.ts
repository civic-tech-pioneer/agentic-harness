import { describe, expect, it } from "vitest";
import { wataneKernel } from "./watane";
import { entry, fakeWatane, synced } from "./watane_fake";
const noop = () => {};
const direct = (stream: string, seq: number, body: string) =>
  ({ type: "stream", stream, seq, value: [...new TextEncoder().encode(body)] });
describe("S480 host stream seq 0", () => {
  it("regress_S480_first_attach_item_at_seq_zero_is_delivered", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ reader: 1, body: { stream: "st" } }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 0, (j) => got.push(j), noop);
    await Promise.resolve();
    f.push(direct("st", 0, entry(1, "Alice question")));
    f.push(direct("st", 1, synced(1)));
    expect(await opened).toEqual({ ok: true });
    expect(got).toEqual([entry(1, "Alice question"), synced(1)]);
  });
  it("regress_S480_use_here_synced_at_seq_zero_is_delivered", async () => {
    const f = fakeWatane({ "owner-reader.attach": () => ({ reader: 2, body: { stream: "st2" } }) });
    const got: string[] = [];
    const opened = wataneKernel(f.w).attach("s", 5, (j) => got.push(j), noop);
    await Promise.resolve();
    f.push(direct("st2", 0, synced(5)));
    f.push(direct("st2", 1, JSON.stringify({ _meta: { watane: { type: "queue", inputs: [] } } })));
    expect(await opened).toEqual({ ok: true });
    expect(got[0]).toEqual(synced(5));
  });
});
