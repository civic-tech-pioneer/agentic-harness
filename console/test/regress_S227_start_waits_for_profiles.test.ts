import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
const src = readFileSync(join(__dirname, "host", "stage_c.mjs"), "utf8");
const body = src.match(/async function startInPage\(page, folder, input\) \{[\s\S]*?\n\}/)![0];
type StartInPage = (p: unknown, f: string, i: string) => Promise<void>;
const compile = (b: string) => new Function(`return (${b.replace("async function startInPage", "async function")})`)() as StartInPage;
const startInPage = compile(body);
/** #215: the same helper with an always-true wait, which the fake page below must catch. */
const alwaysTrue = compile(body.replace(/page\.waitForFunction\(\(\) => \{[\s\S]*?\}, null,/, "page.waitForFunction(() => true, null,"));

afterEach(() => { document.body.innerHTML = ""; });
/** A page whose Start button (in this jsdom document) turns on `lateMs` after it opens. `waitForFunction` polls the helper's own
 * predicate against that DOM, and fails at its timeout, as Playwright's does (#215). */
function lateProfilesPage(lateMs: number) {
  document.body.innerHTML = '<button class="wa-send" aria-label="Start session" disabled></button>';
  const start = document.querySelector("button.wa-send") as HTMLButtonElement;
  setTimeout(() => { start.disabled = false; }, lateMs);
  const startOn = () => !start.disabled;
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const loc = { count: async () => 1, waitFor: async () => {}, click: async () => {}, fill: async () => {} };
  const presses: { key: string; startOn: boolean }[] = [];
  const page = {
    waitForSelector: async () => {}, locator: () => loc, getByText: () => loc, getByLabel: () => loc, getByRole: () => loc,
    waitForFunction: async (fn: (a: unknown) => unknown, arg: unknown, o?: { timeout?: number }) => {
      const until = Date.now() + (o?.timeout ?? 30_000);
      for (;;) {
        if (fn(arg)) return;
        if (Date.now() >= until) throw new Error("waitForFunction: timeout");
        await sleep(10);
      }
    },
    keyboard: { press: async (key: string) => { presses.push({ key, startOn: startOn() }); } },
  };
  return { page, presses };
}
describe("regress_S227 stage C startInPage", () => {
  it("regress_S227_start_waits_for_profiles: presses Enter only once Start is on", async () => {
    const { page, presses } = lateProfilesPage(300);
    await startInPage(page, "/tmp/x", "read my notes");
    expect(presses).toEqual([{ key: "Enter", startOn: true }]);
  });
  it("regress_S228_the_fake_page_catches_an_always_true_wait (#215)", async () => {
    expect(alwaysTrue.toString()).toContain("waitForFunction(() => true");
    const { page, presses } = lateProfilesPage(300);
    await alwaysTrue(page, "/tmp/x", "read my notes");
    expect(presses).toEqual([{ key: "Enter", startOn: false }]);
  });
});
