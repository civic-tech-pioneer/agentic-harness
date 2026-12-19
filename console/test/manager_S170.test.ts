// S170-2: the profile manager on a scripted fake Watane (TECHNICAL 9.10, 18.1; AGT-J7).
import { afterEach, describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { mountManager, type Watane } from "../../manager/src/manager";

type Reply = unknown | ((args: any) => unknown);
class Fake implements Watane {
  calls: { fn: string; args: any }[] = [];
  leased = false;
  replies: Record<string, Reply> = {};
  async call(fn: string, args: object) {
    this.calls.push({ fn, args });
    if (fn === "manage.open") return this.replies[fn] ?? { ok: "ABC234" };
    if (!this.leased && fn !== "manage.open") return { err: "not-owner" };
    const r = this.replies[fn];
    return typeof r === "function" ? (r as (a: any) => unknown)(args) : r ?? { ok: [] };
  }
  names() { return this.calls.map((c) => c.fn); }
}
const sp = (name: string, extra: object = {}) => ({ name, digest: "a".repeat(64), rev: 1, bytes: 12, offer: null, stale: false, gone: false, ...extra });

let root: HTMLElement;
let m: { destroy(): void } | undefined;
afterEach(() => { m?.destroy(); root?.remove(); });
const mount = (f: Fake) => { root = document.createElement("div"); document.body.append(root); m = mountManager(root, f, { pollMs: 5 }); return root; };
const tick = (ms = 40) => new Promise((r) => setTimeout(r, ms));
const click = (label: string, within: ParentNode = root) => {
  const b = [...within.querySelectorAll("button")].find((x) => x.textContent === label);
  if (!b) throw new Error(`no button ${label}`);
  b.click();
};
const open = async (f: Fake) => { mount(f); click("Open"); await tick(); f.leased = true; await tick(80); };

describe("the manager", () => {
  it("ac1_before_a_lease_only_open_is_called_and_nothing_is_read", async () => {
    const f = new Fake(); mount(f);
    expect(f.calls).toEqual([]);
    expect(root.textContent).toContain("Open");
    click("Open"); await tick();
    expect(f.calls[0]).toEqual({ fn: "manage.open", args: {} });
    expect(root.textContent).toContain("ABC234");
    expect(f.names().filter((n) => n !== "manage.open" && n !== "manage.profiles")).toEqual([]);
  });

  it("ac1_not_owner_from_a_read_shows_open_first_and_no_list", async () => {
    const f = new Fake(); await open(f);
    expect(root.textContent).toContain("Stored profiles");
    f.replies["manage.profile"] = { err: "not-owner" };
    f.replies["manage.profiles"] = { ok: [sp("a")] };
    f.leased = true;
    click("Refresh"); await tick();
    click("a"); await tick();
    expect(root.textContent).toContain("Open the manager in the app first");
    expect(root.textContent).not.toContain("Stored profiles");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Open"]);
  });

  it("ac2_the_code_and_the_words_show_and_the_view_polls_until_ok", async () => {
    const f = new Fake(); mount(f); click("Open"); await tick(30);
    expect(root.textContent).toContain("ABC234");
    expect(root.textContent).toContain("Grant only the app question that shows the code ABC234");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).not.toContain("Save");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).not.toContain("Close");
    const polls = f.names().filter((n) => n === "manage.profiles").length;
    expect(polls).toBeGreaterThan(1);
    expect(root.textContent).not.toContain("Stored profiles");
    f.leased = true; await tick(60);
    expect(root.textContent).toContain("Stored profiles");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).toContain("Save");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).toContain("Close");
  });

  it("ac2_lists_page_to_their_end", async () => {
    const f = new Fake();
    const all = Array.from({ length: 70 }, (_, i) => sp(`p${String(i).padStart(2, "0")}`));
    f.replies["manage.profiles"] = (a: any) => ({ ok: all.filter((p) => a.after === null || p.name > a.after).slice(0, a.max) });
    const cl = Array.from({ length: 17 }, (_, i) => ({ identity: `c${String(i).padStart(2, "0")}`, allowed: [], asking: [] }));
    f.replies["manage.clients"] = (a: any) => ({ ok: cl.filter((c) => a.after === null || c.identity > a.after).slice(0, a.max) });
    const of = Array.from({ length: 17 }, (_, i) => ({ name: `o${i}`, description: "d", digest: "b".repeat(64), bytes: 3, "adopted-as": [] }));
    f.replies["manage.offers"] = (a: any) => ({ ok: of.slice(a.after, a.after + a.max) });
    await open(f);
    expect(root.querySelectorAll("[data-profile]")).toHaveLength(70);
    expect(root.querySelectorAll("[data-client]")).toHaveLength(17);
    expect(root.querySelectorAll("[data-offer]")).toHaveLength(17);
    const pf = f.calls.filter((c) => c.fn === "manage.profiles" && c.args.after !== null);
    expect(pf[0].args).toEqual({ after: "p63", max: 64 });
    expect(f.calls.filter((c) => c.fn === "manage.offers").map((c) => c.args)).toEqual([{ after: 0, max: 16 }, { after: 16, max: 16 }]);
  });

  it("ac3_profile_rows_show_state_and_selecting_shows_the_text", async () => {
    const f = new Fake();
    f.replies["manage.profiles"] = { ok: [sp("plain"), sp("adopted", { offer: "o1" }), sp("old", { stale: true }), sp("lost", { gone: true, offer: "o2" })] };
    f.replies["manage.profile"] = { ok: '{"backend":"claude"}' };
    await open(f);
    const row = (n: string) => root.querySelector(`[data-profile="${n}"]`)!.textContent!;
    expect(row("plain")).toContain("aaaaaaaa"); expect(row("plain")).toContain("12 bytes");
    expect(row("plain")).not.toContain("adopted from an offer");
    expect(row("adopted")).toContain("adopted from an offer");
    expect(row("old")).toContain("offer changed");
    expect(row("lost")).toContain("no longer offered");
    click("plain", root.querySelector('[data-profile="plain"]')!); await tick();
    expect(f.calls.some((c) => c.fn === "manage.profile" && c.args.name === "plain")).toBe(true);
    expect((root.querySelector("textarea") as HTMLTextAreaElement).value).toBe('{"backend":"claude"}');
  });

  it("ac4_offers_view_and_adopt", async () => {
    const f = new Fake();
    f.replies["manage.offers"] = { ok: [{ name: "fx", description: "Does fx", digest: "c".repeat(64), bytes: 5, "adopted-as": ["mine"] }] };
    f.replies["manage.offer-text"] = { ok: "OFFER BODY" };
    f.replies["manage.adopt"] = { ok: "d".repeat(64) };
    await open(f);
    const row = root.querySelector('[data-offer="fx"]')!;
    expect(row.textContent).toContain("Does fx"); expect(row.textContent).toContain("cccccccc"); expect(row.textContent).toContain("mine");
    click("View", row); await tick();
    expect(f.calls.find((c) => c.fn === "manage.offer-text")!.args).toEqual({ offer: "fx", digest: "c".repeat(64) });
    expect(root.querySelector("pre")!.textContent).toBe("OFFER BODY");
    const as = root.querySelector(".wm-adopt-as") as HTMLInputElement;
    as.value = "fx2"; as.dispatchEvent(new Event("input"));
    click("Adopt", root.querySelector('[data-offer="fx"]')!); await tick();
    expect(f.calls.find((c) => c.fn === "manage.adopt")!.args).toEqual({ offer: "fx", digest: "c".repeat(64), as: "fx2" });
    expect(root.textContent).toContain("Confirm in the app");
  });

  it("s539_ac4_failed_collect_keeps_stored_profiles_and_manager_actions", async () => {
    const f = new Fake();
    f.replies["manage.profiles"] = { ok: [sp("mine")] };
    f.replies["manage.offers"] = { err: { backend: "offers collect: no-mod" } };
    await open(f);
    expect(root.textContent).toContain("Stored profiles"); // AGT-F-2 failed collect does not block the manager
    expect(root.querySelector('[data-profile="mine"]')).not.toBeNull();
    expect(root.textContent).toContain("offers collect: no-mod");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).toContain("Save");
    expect(root.querySelectorAll("[data-offer]")).toHaveLength(0);
    expect(root.textContent).toContain("Offers could not be loaded.");
    expect(root.textContent).not.toContain("No offers.");
    f.replies["manage.offers"] = { ok: [] };
    click("Refresh"); await tick();
    expect(root.textContent).toContain("No offers.");
    expect(root.textContent).not.toContain("Offers could not be loaded.");
  });

  it("s546_ac1_refresh_clears_a_resolved_backend_error", async () => {
    const f = new Fake();
    f.replies["manage.offers"] = { ok: [{ name: "fx", description: "d", digest: "c".repeat(64), bytes: 5, "adopted-as": [] }] };
    f.replies["manage.offer-text"] = { err: { backend: "temporary" } };
    await open(f);
    click("View", root.querySelector('[data-offer="fx"]')!); await tick();
    expect(root.textContent).toContain("Backend error: temporary");
    click("Refresh"); await tick();
    expect(root.textContent).not.toContain("Backend error: temporary");
  });

  it("s546_ac2_refresh_closes_text_if_offer_digest_changes_or_offer_leaves", async () => {
    const f = new Fake();
    const offer = (digest: string) => ({ name: "fx", description: "d", digest, bytes: 5, "adopted-as": [] });
    f.replies["manage.offers"] = { ok: [offer("c".repeat(64))] };
    f.replies["manage.offer-text"] = { ok: "OLD BODY" };
    await open(f);
    click("View", root.querySelector('[data-offer="fx"]')!); await tick();
    expect(root.querySelector("pre")?.textContent).toBe("OLD BODY");
    f.replies["manage.offers"] = { ok: [offer("d".repeat(64))] };
    click("Refresh"); await tick();
    expect(root.querySelector("pre")).toBeNull();
    click("View", root.querySelector('[data-offer="fx"]')!); await tick();
    expect(root.querySelector("pre")?.textContent).toBe("OLD BODY");
    f.replies["manage.offers"] = { ok: [] };
    click("Refresh"); await tick();
    expect(root.querySelector("pre")).toBeNull();
  });

  it("s543_ac1_refresh_clears_old_refusal_and_removed_offer", async () => {
    const f = new Fake();
    const offer = { name: "fx", description: "old", digest: "c".repeat(64), bytes: 5, "adopted-as": [] };
    f.replies["manage.offers"] = { ok: [offer] };
    f.replies["manage.offer-text"] = { err: { refused: [{ field: "offer", reason: "no longer offered" }] } };
    await open(f);
    click("View", root.querySelector('[data-offer="fx"]')!); await tick();
    expect(root.textContent).toContain("no longer offered");
    expect(root.querySelector('[data-offer="fx"]')).toBeNull();
    f.replies["manage.offers"] = { ok: [] };
    click("Refresh"); await tick();
    expect(root.querySelector('[data-offer="fx"]')).toBeNull();
    expect(root.textContent).not.toContain("no longer offered");
  });

  it("s543_ac1_refused_adoption_removes_the_offer_row", async () => {
    const f = new Fake();
    f.replies["manage.offers"] = { ok: [{ name: "fx", description: "old", digest: "c".repeat(64), bytes: 5, "adopted-as": [] }] };
    f.replies["manage.adopt"] = { err: { refused: [{ field: "offer", reason: "no longer offered" }] } };
    await open(f);
    click("Adopt", root.querySelector('[data-offer="fx"]')!); await tick();
    expect(root.querySelector('[data-offer="fx"]')).toBeNull();
  });

  it("s543_ac3_kernel_page_is_named_and_can_be_allowed", async () => {
    const f = new Fake();
    f.replies["manage.profiles"] = { ok: [sp("impl")] };
    f.replies["manage.clients"] = { ok: [{ identity: "page", allowed: [], asking: [] }] };
    await open(f);
    const page = root.querySelector('[data-client="page"]')!;
    expect(page.textContent).toContain("Kernel page");
    const sel = page.querySelector(".wm-allow-pick") as HTMLSelectElement;
    expect(sel.getAttribute("aria-label")).toBe("Allow the agent console to use");
    click("Allow", page); await tick();
    expect(f.calls.find((x) => x.fn === "manage.allow")!.args).toEqual({ client: "page", profile: "impl" });
    expect([...page.querySelectorAll("button")].map((b) => b.textContent)).not.toContain("Forget");
  });

  it("s543_p14_refresh_keeps_a_success_notice_and_open_offer_text", async () => {
    const f = new Fake();
    f.replies["manage.offers"] = { ok: [{ name: "fx", description: "d", digest: "c".repeat(64), bytes: 5, "adopted-as": [] }] };
    f.replies["manage.offer-text"] = { ok: "OFFER BODY" };
    f.replies["manage.adopt"] = { ok: "d".repeat(64) };
    await open(f);
    click("View", root.querySelector('[data-offer="fx"]')!); await tick();
    click("Adopt", root.querySelector('[data-offer="fx"]')!); await tick();
    click("Refresh"); await tick();
    expect(root.textContent).toContain("Confirm in the app");
    expect(root.querySelector("pre")?.textContent).toBe("OFFER BODY");
  });

  const clientOf = () => ({ identity: "local/fac", allowed: [{ profile: "impl", digest: "e".repeat(64), standing: "changed" }], asking: ["q1", "q2"] });
  it("ac5_clients_allow_withdraw_forget", async () => {
    const f = new Fake();
    f.replies["manage.profiles"] = { ok: [sp("impl"), sp("rev")] };
    f.replies["manage.clients"] = { ok: [clientOf()] };
    f.replies["manage.allow"] = { ok: null };
    f.replies["manage.withdraw"] = { ok: 2 };
    f.replies["manage.forget"] = { ok: null };
    await open(f);
    const c = root.querySelector('[data-client="local/fac"]')!;
    expect(c.textContent).toContain("impl"); expect(c.textContent).toContain("changed"); expect(c.textContent).toContain("q1"); expect(c.textContent).toContain("q2");
    const sel = c.querySelector("select") as HTMLSelectElement; sel.value = "rev"; sel.dispatchEvent(new Event("change"));
    click("Allow", c); await tick();
    expect(f.calls.find((x) => x.fn === "manage.allow")!.args).toEqual({ client: "local/fac", profile: "rev" });
    expect(root.textContent).toContain("Confirm in the app");
    click("Withdraw", root.querySelector('[data-client="local/fac"]')!); await tick();
    expect(f.calls.find((x) => x.fn === "manage.withdraw")!.args).toEqual({ client: "local/fac", profile: "impl" });
    expect(root.textContent).toContain("2 stopping");
    click("Forget", root.querySelector('[data-client="local/fac"]')!); await tick();
    expect(f.calls.find((x) => x.fn === "manage.forget")!.args).toEqual({ client: "local/fac" });
  });

  it("ac5_withdraw_with_none_stopping_says_no_stopping", async () => {
    const f = new Fake();
    f.replies["manage.clients"] = { ok: [clientOf()] }; f.replies["manage.withdraw"] = { ok: 0 };
    await open(f);
    click("Withdraw"); await tick();
    expect(root.textContent).not.toContain("stopping");
  });

  it("ac6_put_and_delete_and_their_errors", async () => {
    const f = new Fake();
    f.replies["manage.profiles"] = { ok: [sp("a")] };
    f.replies["manage.put-profile"] = { ok: "f".repeat(64) };
    f.replies["manage.delete-profile"] = { ok: null };
    await open(f);
    const name = root.querySelector(".wm-edit-name") as HTMLInputElement; name.value = "new"; name.dispatchEvent(new Event("input"));
    const text = root.querySelector("textarea") as HTMLTextAreaElement; text.value = "TEXT"; text.dispatchEvent(new Event("input"));
    click("Save"); await tick();
    expect(f.calls.find((x) => x.fn === "manage.put-profile")!.args).toEqual({ name: "new", profile: "TEXT" });
    expect(root.textContent).toContain("Confirm in the app");
    click("Delete"); await tick();
    expect(f.calls.find((x) => x.fn === "manage.delete-profile")!.args).toEqual({ name: "a" });

    f.replies["manage.put-profile"] = { err: { refused: [{ field: "model", backend: "claude", model: "x", reason: "unknown model" }, { field: "name", backend: "", model: "", reason: "taken" }] } };
    click("Save"); await tick();
    expect(root.textContent).toContain("model: unknown model"); expect(root.textContent).toContain("name: taken");
    f.replies["manage.put-profile"] = { err: "busy" };
    click("Save"); await tick();
    expect(root.textContent).toContain("Busy");
    expect(root.textContent).not.toContain("taken");
    f.replies["manage.put-profile"] = { err: { backend: "host down" } };
    click("Save"); await tick();
    expect(root.textContent).toContain("host down");
    expect(root.textContent).toContain("Stored profiles"); // an error is not a lost lease
  });

  it("ac7_close_calls_manage_close_and_returns_to_open", async () => {
    const f = new Fake(); f.replies["manage.close"] = { ok: null };
    await open(f);
    click("Close"); await tick();
    expect(f.names()).toContain("manage.close");
    expect([...root.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["Open"]);
    expect(root.textContent).not.toContain("Stored profiles");
  });

  it("ac9_kernel_text_is_never_markup", async () => {
    const f = new Fake();
    const evil = '<img src=x onerror="window.pwned=1">';
    f.replies["manage.profiles"] = { ok: [sp(evil)] };
    f.replies["manage.profile"] = { ok: evil };
    f.replies["manage.offers"] = { ok: [{ name: evil, description: evil, digest: "c".repeat(64), bytes: 1, "adopted-as": [evil] }] };
    f.replies["manage.offer-text"] = { ok: evil };
    f.replies["manage.clients"] = { ok: [{ identity: evil, allowed: [{ profile: evil, digest: "e".repeat(64), standing: evil }], asking: [evil] }] };
    await open(f);
    click("View"); await tick();
    expect(root.querySelector("img")).toBeNull();
    expect(root.textContent).toContain(evil);
  });

  it("ac9_the_source_has_no_markup_sinks_and_calls_only_manage", () => {
    const src = readFileSync(join(__dirname, "../../manager/src/manager.ts"), "utf8");
    expect(src).not.toMatch(/innerHTML|outerHTML|insertAdjacentHTML|document\.write|dangerouslySetInnerHTML/);
    const fns = [...src.matchAll(/call\("([\w-]+)"/g)].map((x) => x[1]);
    expect(fns.length).toBeGreaterThan(0);
    expect(src).not.toMatch(/w\.call\(`(?!manage\.)/);
  });

  it("ac8_the_look_is_drift_light_and_dark", () => {
    const css = readFileSync(join(__dirname, "../../manager/src/style.css"), "utf8");
    // S261 (18.4): the look is Drift's; light and dark come from ../drift.css, and the manager's tokens are aliases of it
    for (const v of ["--panel: var(--surface)", "--font-sans: var(--f-text)", "--font-mono: var(--f-mono)"]) expect(css).toContain(v);
    expect(css).not.toMatch(/#[0-9A-Fa-f]{6}|@font-face/);
    expect(readFileSync(join(__dirname, "../../manager/index.html"), "utf8")).toContain('<link rel="stylesheet" href="../drift.css" />');
  });
});

describe("S576 skill offers", () => {
  it("s591_p1_5_first_skill_adoption_does_not_promise_reallow", async () => {
    const f = new Fake();
    const digest = "a".repeat(64);
    f.replies["skill-manage.skill-offers"] = { ok: [{ name: "research", description: "Find sources", digest, bytes: 42, "adopted-as": [] }] };
    f.replies["skill-manage.skill-offer-text"] = { ok: { name: "research", files: [{ path: "SKILL.md", content: "Skill" }] } };
    f.replies["skill-manage.adopt-skill"] = { ok: "question-1" };
    await open(f);
    const row = root.querySelector('[data-skill-offer="research"]')!;
    click("View skill", row); await tick();
    click("Adopt skill", root.querySelector('[data-skill-offer="research"]')!); await tick();
    expect(root.textContent).toContain("First confirm adoption in the app.");
    expect(root.textContent).not.toContain("allow each profile that uses this skill again");
  });
  it("s591_ac3_changed_listed_digest_disables_adopt_after_an_in_flight_view", async () => {
    const f = new Fake();
    const listed = (digest: string) => ({ name: "research", description: "Find sources", digest, bytes: 42, "adopted-as": [] });
    f.replies["skill-manage.skill-offers"] = { ok: [listed("a".repeat(64))] };
    let finishView!: (reply: unknown) => void;
    f.replies["skill-manage.skill-offer-text"] = () => new Promise((resolve) => { finishView = resolve; });
    await open(f);
    click("View skill", root.querySelector('[data-skill-offer="research"]')!);
    await tick();
    f.replies["skill-manage.skill-offers"] = { ok: [listed("b".repeat(64))] };
    click("Refresh"); await tick();
    finishView({ ok: { name: "research", description: "Find sources", files: [{ path: "SKILL.md", content: "Old" }] } });
    await tick();
    const row = root.querySelector('[data-skill-offer="research"]')!;
    const adopt = [...row.querySelectorAll("button")].find((b) => b.textContent === "Adopt skill")!;
    expect(adopt.hasAttribute("disabled")).toBe(true); // AGT-F-2: a viewed old digest cannot authorize a changed listed digest
  });
  it("s576_ac8_skill_offer_review_and_standing", async () => {
    const f = new Fake();
    const digest = "a".repeat(64);
    f.replies["skill-manage.adopted-skills"] = { ok: [
      { name: "old", offer: "research", digest, rev: 1, bytes: 42, stale: true, gone: false },
      { name: "lost", offer: "missing", digest, rev: 1, bytes: 42, stale: false, gone: true },
    ] };
    f.replies["skill-manage.skill-offers"] = { ok: [
      { name: "research", description: "Find sources", digest, bytes: 42, "adopted-as": [] },
      { name: "other", description: "Another skill", digest: "b".repeat(64), bytes: 40, "adopted-as": [] },
    ] };
    f.replies["skill-manage.skill-offer-text"] = (args: any) => ({ ok: args.offer === "research"
      ? { name: "research", description: "Find sources", files: [{ path: "SKILL.md", content: "FULL OFFER CONTENT" }] }
      : { name: "other", description: "Another skill", files: [
        { path: "SKILL.md", content: "SECOND OFFER" }, { path: "notes.txt", content: "ALL FILES VISIBLE" },
      ] } });
    f.replies["skill-manage.adopt-skill"] = { ok: "question-1" };
    await open(f);
    expect(root.querySelector('[data-skill="old"]')?.textContent).toContain("offer changed");
    expect(root.querySelector('[data-skill="lost"]')?.textContent).toContain("no longer offered");
    const row = root.querySelector('[data-skill-offer="research"]')!;
    const adopt = [...row.querySelectorAll("button")].find((b) => b.textContent === "Adopt skill")!;
    expect(adopt.hasAttribute("disabled")).toBe(true); // AGT-F-2: full content first
    click("View skill", row); await tick();
    expect(root.textContent).toContain("SKILL.md");
    expect(root.querySelector("pre")?.textContent).toContain("FULL OFFER CONTENT");
    expect(root.textContent).not.toContain("offered by"); // AGT-F-2: no source attribution
    const other = root.querySelector('[data-skill-offer="other"]')!;
    expect([...other.querySelectorAll("button")].find((b) => b.textContent === "Adopt skill")!.hasAttribute("disabled")).toBe(true);
    click("View skill", other); await tick();
    expect(root.textContent).toContain("notes.txt");
    expect(root.textContent).toContain("ALL FILES VISIBLE");
    expect([...root.querySelector('[data-skill-offer="research"]')!.querySelectorAll("button")].find((b) => b.textContent === "Adopt skill")!.hasAttribute("disabled")).toBe(true);
    expect([...root.querySelector('[data-skill-offer="other"]')!.querySelectorAll("button")].find((b) => b.textContent === "Adopt skill")!.hasAttribute("disabled")).toBe(false);
    click("View skill", root.querySelector('[data-skill-offer="research"]')!); await tick();
    const adoptAs = root.querySelector<HTMLInputElement>('[data-skill-offer="research"] input')!;
    adoptAs.value = "old"; adoptAs.dispatchEvent(new Event("input", { bubbles: true }));
    click("Adopt skill", root.querySelector('[data-skill-offer="research"]')!); await tick();
    expect(f.calls.some((c) => c.fn === "skill-manage.adopt-skill" && c.args.offer === "research" && c.args.digest === digest)).toBe(true);
    expect(root.textContent).toContain("First confirm adoption in the app. Then allow each profile that uses this skill again; the app asks for a second confirmation.");
    f.replies["skill-manage.skill-offers"] = { ok: [{ name: "research", description: "Find sources", digest: "c".repeat(64), bytes: 42, "adopted-as": [] }] };
    click("Refresh"); await tick();
    const changed = root.querySelector('[data-skill-offer="research"]')!;
    expect([...changed.querySelectorAll("button")].find((b) => b.textContent === "Adopt skill")!.hasAttribute("disabled")).toBe(true); // AGT-F-2: viewed digest cannot authorize changed bytes
  });
  it("validator_r2_adopting_an_offer_under_a_new_name_does_not_promise_reallow", async () => {
    const f = new Fake();
    const digest = "a".repeat(64);
    f.replies["skill-manage.adopted-skills"] = { ok: [{ name: "old", offer: "research", digest, rev: 1, bytes: 42, stale: true, gone: false }] };
    f.replies["skill-manage.skill-offers"] = { ok: [{ name: "research", description: "Find sources", digest, bytes: 42, "adopted-as": ["old"] }] };
    f.replies["skill-manage.skill-offer-text"] = { ok: { name: "research", description: "Find sources", files: [{ path: "SKILL.md", content: "Text" }] } };
    f.replies["skill-manage.adopt-skill"] = { ok: "question-1" };
    await open(f);
    const row = root.querySelector('[data-skill-offer="research"]')!;
    click("View skill", row); await tick();
    const adoptAs = row.querySelector<HTMLInputElement>("input")!;
    adoptAs.value = "research-two"; adoptAs.dispatchEvent(new Event("input", { bubbles: true }));
    click("Adopt skill", root.querySelector('[data-skill-offer="research"]')!); await tick();
    expect(root.textContent).toContain("First confirm adoption in the app.");
    expect(root.textContent).not.toContain("Then allow each profile that uses this skill again");
  });
});
