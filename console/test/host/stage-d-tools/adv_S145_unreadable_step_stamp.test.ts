// S145 review r1 adversary (PR #66; S180-3 AC8, #107 P1.2): `readStamps` gives NaN for a torn line, and a step whose start stamp is NaN
// passed neither `at >= from` nor `at < to`, so openaiPageCoverage skipped it and a batch the page never showed raised no fault.
import { expect, it } from "vitest";
// @ts-expect-error: a plain ES module of the host runner
import { openaiPageCoverage } from "./metrics.mjs";

const step = (n: number, at: number) => {
  const marker = `oa-s1-${n}`;
  return [
    { marker, step: marker, at },
    ...Array.from({ length: 4 }, (_, j) => ({ marker: `call_${n}_${j}`, step: marker, at: at + 1 })),
    { marker: `${marker}/completed`, step: marker, at: at + 2 },
  ];
};
const interrupted = { kind: "turn", i: 20, at: 3065, body: { state: "idle", stop: { kind: "interrupted" } } };

it("adv_S145_unreadable_step_stamp_hides_a_lost_batch", () => {
  const admitted = step(2, 2000);
  const lost = step(3, 1500);
  lost[0].at = Number("garbled");
  const seen = new Set(admitted.map(({ marker }) => marker));
  const coverage = openaiPageCoverage([...admitted, ...lost], seen, [interrupted], 1000, 3064, 3064);
  expect(coverage.faults.join(" ")).toContain("oa-s1-3");
});

it("adv_S145_a_step_with_a_readable_stamp_outside_the_window_is_still_left_alone", () => {
  const before = step(1, 500);
  const coverage = openaiPageCoverage(before, new Set(), [interrupted], 1000, 3064, 3064);
  expect(coverage.faults.join(" ")).not.toContain("oa-s1-1");
});
