import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
const src = readFileSync(join(__dirname, "host", "stage_c.mjs"), "utf8");
const body = src.match(/async function startInPage\(page, folder, input\) \{[\s\S]*?\n\}/)![0];
const startInPage = new Function(`return (${body.replace("async function startInPage", "async function")})`)() as (p: unknown, f: string, i: string) => Promise<void>;
function lateProfilesPage(lateMs: number) {
  const opened = Date.now(); const startOn = () => Date.now() - opened >= lateMs;
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const startButton = { isEnabled: async () => startOn(), isDisabled: async () => !startOn(),
    waitFor: async () => { while (!startOn()) await sleep(10); },
    getAttribute: async (a: string) => (a === "disabled" || a === "aria-disabled") && !startOn() ? "true" : null };
  const loc = { count: async () => 1, waitFor: async () => {}, click: async () => {}, fill: async () => {}, isEnabled: async () => true };
  const presses: { key: string; startOn: boolean }[] = [];
  const page = { waitForSelector: async () => {}, locator: () => loc,
    getByText: (t: string) => (/Start is off/.test(String(t)) ? { ...loc, count: async () => (startOn() ? 0 : 1), waitFor: async (o?: { state?: string }) => { if (o?.state === "detached" || o?.state === "hidden") await startButton.waitFor(); } } : loc),
    getByLabel: () => loc,
    getByRole: (role: string, o?: { name?: string | RegExp }) => (role === "button" && /Start session/.test(String(o?.name)) ? startButton : loc),
    waitForFunction: async () => { await startButton.waitFor(); },
    evaluate: async () => (startOn() ? "" : "Start is off until the kernel lists your profiles."),
    keyboard: { press: async (key: string) => { presses.push({ key, startOn: startOn() }); } } };
  return { page, presses };
}
describe("regress_S227 stage C startInPage", () => {
  it("regress_S227_start_waits_for_profiles: presses Enter only once Start is on", async () => {
    const { page, presses } = lateProfilesPage(300);
    await startInPage(page, "/tmp/x", "read my notes");
    expect(presses).toEqual([{ key: "Enter", startOn: true }]);
  });
});
