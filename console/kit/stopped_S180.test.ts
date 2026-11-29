// @vitest-environment node
// S180-3 AC3 (#102 P1.2c): an answer accepted on a launch that was then cancelled (the call never began, the turn ended `interrupted`)
// does not read "Allowed": Claude never got it. AC1 and AC2 (the footer counts tools not asks; "cancel" in words) hold since S156.
import { expect, it } from "vitest";
import { emptyView, type Row, type SessionView } from "./model";
import { reduce } from "./reduce";

const J = JSON.stringify;
const entry = (i: number, kind: string, body: object) => J({ v: 1, i, kind, at: i, body });
const meta = (m: object) => J({ _meta: { watane: m } });
const ask = (i: number, id: string, call: string, extra: object = {}) => entry(i, "ask", { id, kind: "ask", toolCallId: call, input: { file_path: `src/${call}.ts` }, "expires-at": 99, toolCall: { toolCallId: call, title: `Edit src/${call}.ts`, kind: "edit", status: "pending", locations: [{ path: `src/${call}.ts` }] }, ...extra });
const short = (i: number, askI: number, id: string, d: object) => entry(i, "ask", { id, kind: "ask", "ask-i": askI, decision: d });
const running = meta({ type: "turn", state: { state: "running", since: 1 } });
const idle = (stop: object) => entry(9, "turn", { state: "idle", stop, seconds: 3 });
const run = (...ms: string[]) => ms.reduce<SessionView>(reduce, emptyView);
const lines = (v: SessionView) => v.rows.filter((r): r is Extract<Row, { kind: "decision" }> => r.kind === "decision");
const alice = { outcome: "allow", by: "alice" }, cancel = { outcome: "deny", by: "kernel", reason: "cancel" };

it("ac3_an_answer_on_a_launch_that_was_then_stopped_does_not_read_allowed", () => {
  for (const decided of [short(4, 3, "a2", alice), ask(4, "a2", "c2", { decision: alice })]) {
    const v = run(running, ask(2, "a1", "c1"), ask(3, "a2", "c2"), decided, short(5, 2, "a1", cancel), idle({ kind: "interrupted" }));
    const l = lines(v);
    expect(l).toHaveLength(2);
    expect(l.map((r) => r.who + r.what + (r.reason ?? "")).join("|")).not.toMatch(/Allowed|cancel\b/);
    expect(l.some((r) => r.who === "Stopped" && r.what === "Edit src/c2.ts")).toBe(true);
  }
});

it("ac3_an_answer_on_a_call_that_ran_still_reads_allowed", () => {
  const v = run(running, ask(2, "a1", "c1"), short(3, 2, "a1", alice),
    J({ sessionUpdate: "tool_call_update", toolCallId: "c1", status: "completed" }), idle({ kind: "interrupted" }));
  expect(lines(v)[0]).toMatchObject({ who: "alice", what: "Allowed: Edit src/c1.ts" });
  const w = run(running, ask(2, "a1", "c1"), short(3, 2, "a1", alice), idle({ kind: "done" }));
  expect(lines(w)[0]).toMatchObject({ who: "alice", what: "Allowed: Edit src/c1.ts" });
});

it("r1_F1_3_stop_relabels_the_pending_calls_own_answer_not_one_with_the_same_words", () => {
  // Two calls with one title, both allowed by alice: the first ran, the second never began.
  const same = (i: number, id: string, call: string) => entry(i, "ask", { id, kind: "ask", toolCallId: call, input: { file_path: "src/x.ts" }, "expires-at": 99, toolCall: { toolCallId: call, title: "Edit src/x.ts", kind: "edit", status: "pending", locations: [{ path: "src/x.ts" }] } });
  const v = run(running, same(2, "a1", "c1"), short(3, 2, "a1", alice),
    J({ sessionUpdate: "tool_call_update", toolCallId: "c1", status: "completed" }),
    same(4, "a2", "c2"), short(5, 4, "a2", alice), idle({ kind: "interrupted" }));
  const l = lines(v);
  expect(l).toHaveLength(2);
  expect(l[0]).toMatchObject({ who: "alice", what: "Allowed: Edit src/x.ts" });
  expect(l[1]).toMatchObject({ who: "Stopped", what: "Edit src/x.ts" });
});
