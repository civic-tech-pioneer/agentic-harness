// regress_S539: the manager's first render after a collect shows the marks that collect wrote.
import { afterEach, expect, it } from "vitest";
import { mountManager, type Watane } from "../../manager/src/manager";
class Kernel implements Watane {
  leased = false; collected = false;
  async call(fn: string) {
    if (fn === "manage.open") return { ok: "ABC234" };
    if (!this.leased) return { err: "not-owner" };
    if (fn === "manage.offers") { this.collected = true; return { ok: [{ name: "impl", description: "changed", digest: "c".repeat(64), bytes: 5, "adopted-as": [] }] }; }
    if (fn === "manage.profiles") { const c = this.collected; return { ok: [
      { name: "impl", digest: "a".repeat(64), rev: 1, bytes: 12, offer: "impl", stale: c, gone: false },
      { name: "flaky", digest: "b".repeat(64), rev: 1, bytes: 12, offer: "flaky", stale: false, gone: c } ] }; }
    return { ok: [] };
  }
}
let root: HTMLElement; let m: { destroy(): void } | undefined;
afterEach(() => { m?.destroy(); root?.remove(); });
const tick = (ms = 40) => new Promise((r) => setTimeout(r, ms));
it("regress_S539_first_open_shows_stale_and_gone_marks", async () => {
  const k = new Kernel();
  root = document.createElement("div"); document.body.append(root);
  m = mountManager(root, k, { pollMs: 5 });
  [...root.querySelectorAll("button")].find((b) => b.textContent === "Open")!.click();
  await tick(); k.leased = true; await tick(120);
  expect(root.querySelector('[data-offer="impl"]')!.textContent).toContain("changed");
  expect(root.querySelector('[data-profile="impl"]')!.textContent).toContain("offer changed");
  expect(root.querySelector('[data-profile="flaky"]')!.textContent).toContain("no longer offered");
});
