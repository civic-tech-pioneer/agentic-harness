// Slow (S170-5, TECHNICAL case 86 served half): AGT-J7 on `watane-dev serve` with dev's fake
// profile answers (dev 18), the fake `claude` and the stand-in client `local/factory`
// (test/host/factoryclient), whose offers `local/factoryoffers` answers (test/host/factoryoffers:
// a mod that answers the kernel's collect cannot also call the kernel, W34). Alice works the manager page in Chromium; the client's calls go
// through its own page. Exit 2: a prerequisite is missing.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../slow-kit.mjs";
import { NotRun } from "./outcome.mjs";

const consoleDir = fileURLToPath(new URL("../..", import.meta.url));
const root = join(consoleDir, "..");
const temp = mkdtempSync(join(tmpdir(), "stage-f-"));
const agent = join(temp, "agent");
const client = join(temp, "factory");
const offers = join(temp, "factoryoffers");
const bad = join(temp, "badoffers");
const skillonly = join(temp, "skilloffers");
const env = { ...process.env, WATANE_HOME: join(temp, "home"), WATANE_DEV_CACHE: join(temp, "cache") };
const CLIENT = "local/factory";
const EDITED = `{"backend":"claude","tools":["Read","Edit","Grep"],"deny":["Read(./secrets/**)"]}`;
const run = (bin, args, cwd) => execFileSync(bin, args, { cwd, env, stdio: ["ignore", "pipe", "inherit"], encoding: "utf8", timeout: 900_000 });
function dev(dir, ...args) {
  const r = spawnSync("watane-dev", [...args, "--json", "--dir", dir], { env, encoding: "utf8", timeout: 900_000 });
  if (r.error) throw r.error;
  assert.equal(r.status, 0, `watane-dev ${args.join(" ")}: ${r.stdout || r.stderr}`);
  return JSON.parse(r.stdout).result;
}
const stage = (from, to) => cpSync(from, to, { recursive: true, filter: (p) => !p.split("/").some((x) => x === "target" || x === "logic.wasm") });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(what, f, ms = 15_000) {
  const end = Date.now() + ms;
  let last;
  for (;;) {
    try { last = await f(); if (last) return last; } catch (e) { last = e; }
    if (Date.now() > end) throw new Error(`timed out: ${what} (last: ${last?.stack ?? JSON.stringify(last)})`);
    await sleep(200);
  }
}

let browser, preview, started = false;
const answers = (access) => ["--profile-manager-answer", "allow", "--profile-change-answer", "allow", "--profile-access-answer", access,
  "--skill-store-answer", "allow", "--skill-remove-answer", "allow"];
function serve(access) {
  preview = dev(client, "serve", ...answers(access));
  started = true;
  const pageOf = (slug) => preview.pages.find((p) => p.slug === slug || p.local === slug)?.url;
  const a = pageOf("agent"), f = pageOf("factory");
  assert.ok(a && f, `serve gave no page for the kernel or the client: ${JSON.stringify(preview.pages)}`);
  return { manager: new URL("manager/index.html", a).href, factory: f };
}

try {
  for (const bin of ["watane-dev", "cargo"]) {
    if (spawnSync(bin, ["--version"]).error?.code === "ENOENT") throw new NotRun(`${bin} is missing from PATH`);
  }
  for (const target of ["wasm32-wasip2", "wasm32-wasip3"]) {
    const r = spawnSync("rustc", ["--print", "target-libdir", "--target", target], { encoding: "utf8" });
    if (r.error?.code === "ENOENT" || r.status !== 0 || !existsSync(r.stdout.trim())) {
      throw new NotRun(`Rust target ${target} is not installed for the active toolchain`);
    }
  }
  browser = await launch().catch((e) => { throw new NotRun(`Chromium cannot start: ${e.message.split("\n")[0]}`); });
  const vendor = join(process.env.HOME ?? "", ".cache", "watane-dev", "vendor");
  if (!env.WATANE_DEV_VENDOR && existsSync(vendor)) env.WATANE_DEV_VENDOR = vendor;
  stage(join(root, "kernel", "wasm"), agent);
  stage(join(consoleDir, "test", "host", "factoryclient"), client);
  stage(join(consoleDir, "test", "host", "factoryoffers"), offers);
  stage(join(consoleDir, "test", "host", "badoffers"), bad);
  stage(join(consoleDir, "test", "host", "skilloffers"), skillonly);
  run("cargo", ["build", "--release", "--target", "wasm32-wasip2", "-p", "agent-mod"], join(root, "kernel"));
  const { target_directory } = JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version", "1"], join(root, "kernel")));
  cpSync(join(target_directory, "wasm32-wasip2", "release", "agent_mod.wasm"), join(agent, "logic.wasm"));
  run("npm", ["run", "build"], consoleDir);
  rmSync(join(agent, "ui"), { recursive: true, force: true });
  cpSync(join(root, "ui"), join(agent, "ui"), { recursive: true });
  dev(agent, "add", join(root, "provider"));
  dev(offers, "add", agent);
  dev(bad, "add", agent);
  dev(skillonly, "add", agent);
  execFileSync("python3", [join(root, "kernel", "wasm", "tests", "offers-conformance.py"), offers], { cwd: root, env, stdio: "inherit", timeout: 900_000 });
  execFileSync("python3", [join(root, "kernel", "wasm", "tests", "offers-conformance.py"), skillonly], { cwd: root, env, stdio: "inherit", timeout: 900_000 });
  execFileSync("python3", [join(root, "kernel", "wasm", "tests", "offers-conformance.py"), bad], { cwd: root, env, stdio: "inherit", timeout: 900_000 });
  dev(client, "add", agent);
  dev(client, "add", offers);
  dev(client, "add", bad);
  dev(client, "add", skillonly);

  // Step 1 (access questions refused): the factory lists nothing; she opens the manager, adopts both offers, refuses "reviewer".
  let urls = serve("deny");
  const fake = join(dirname(preview.home), "claude", "fake-claude.json");
  if (!existsSync(fake)) throw new NotRun("the preview could not find fake-claude");
  writeFileSync(fake, JSON.stringify({ steps: [
    { do: "expect-user", contains: "work" }, { do: "message", text: "Working." },
    { do: "expect-interrupt" }, { do: "result", subtype: "error_during_execution" }, { do: "idle" },
  ] }));
  let factory = await browser.newPage();
  const api = async (fn, args = {}) => factory.evaluate(([fn, args]) => window.watane.call(`api.${fn}`, args), [fn, args]);
  const profiles = async () => { const r = await api("profiles"); const list = Array.isArray(r) ? r : r?.ok; assert.ok(Array.isArray(list), `api.profiles: ${JSON.stringify(r)}`); return list.filter((n) => n !== "scratch"); };
  const start = async (key, profile) => {
    const r = await api("start", { key, profile, input: "work" });
    if (r.ok) await factory.evaluate((session) => {
      window.pendingDrives ??= {};
      window.pendingDrives[session] = window.watane.call("api.drive", { session });
    }, r.ok);
    return r;
  };
  const refused = (r, reason) => assert.ok(r.err && r.err.includes(reason), `expected refused (${reason}): ${JSON.stringify(r)}`);
  await factory.goto(urls.factory);
  await factory.waitForFunction(() => window.watane);
  assert.deepEqual(await profiles(), [], "the factory lists no profile before she allows one");

  let manager = await browser.newPage({ viewport: { width: 1100, height: 1400 } });
  const openManager = async () => {
    await manager.goto(urls.manager);
    assert.equal(await manager.evaluate(async () => Object.keys(await window.watane.call("manage.profiles", { after: null, max: 8 }))[0]), "err",
      "a page with no lease reads no profile");
    await manager.getByRole("button", { name: "Open" }).click();
    await manager.locator(".wm-code").waitFor({ timeout: 15_000 });
    assert.match(await manager.locator(".wm-code").textContent(), /^[A-Z2-7]{6}$/);
    await manager.getByRole("heading", { name: "Stored profiles" }).waitFor({ timeout: 15_000 });
  };
  const refresh = () => manager.getByRole("button", { name: "Refresh" }).click();
  const stored = (name) => manager.locator(`li[data-profile="${name}"]`);
  const adopt = async (name, wait) => {
    await manager.locator(`li[data-offer="${name}"]`).last().getByRole("button", { name: "Adopt" }).click();
    await until(`${name} stored`, async () => { await refresh(); return wait(); });
  };
  const allow = async (profile) => {
    const card = manager.locator(`[data-client="${CLIENT}"]`);
    await until("the factory's card", async () => { await refresh(); return (await card.count()) === 1; });
    await card.getByRole("combobox").selectOption(profile);
    await card.getByRole("button", { name: "Allow" }).click();
    await manager.getByRole("status").filter({ hasText: "Confirm in the app" }).waitFor();
  };
  await openManager();
  await until("two offers", async () => (await manager.locator("li[data-offer]").count()) === 2);
  const offered = manager.locator('li[data-offer="implementer"]');
  assert.match(await offered.textContent(), /Claude with file tools/);
  assert.doesNotMatch(await offered.textContent(), /factoryoffers|local\//, "offers name no source");
  await offered.getByRole("button", { name: "View" }).click();
  await manager.locator("pre.wm-offer-text").getByText('"tools":["Read","Edit"]', { exact: false }).waitFor();
  await adopt("implementer", async () => (await stored("implementer").getByText("adopted from an offer").count()) === 1);
  await adopt("reviewer", async () => (await stored("reviewer").count()) === 1);
  assert.deepEqual(await profiles(), [], "adopting allows nothing");
  await allow("reviewer");
  await sleep(1000);
  assert.deepEqual(await profiles(), [], "the refused question allowed nothing");
  refused(await start("k2", "reviewer"), "this client may not use this profile");
  console.log("PASS AGT-J7 1-4a: no profile listed, manager opened by its code, both offers adopted, reviewer refused");

  // Step 2 (access questions granted, a new preview run): she allows "implementer"; the factory starts with it.
  urls = serve("allow");
  await factory.goto(urls.factory);
  await factory.waitForFunction(() => window.watane);
  await openManager();
  await allow("implementer");
  await until("implementer allowed", async () => JSON.stringify(await profiles()) === '["implementer"]');
  const r1 = await start("k1", "implementer");
  assert.ok(r1.ok, `the first start: ${JSON.stringify(r1)}`);
  const first = r1.ok;
  refused(await start("k2b", "reviewer"), "this client may not use this profile");
  console.log("PASS AGT-J7 4b: implementer allowed and started; reviewer still refused");

  // Step 3: the factory changes its offer; the allowance is stale and the next start refused.
  await api("change-offer");
  await refresh();
  await stored("implementer").getByText("offer changed").waitFor();
  await manager.locator(`[data-allowed="implementer"]`).getByText("stale").waitFor();
  refused(await start("k3", "implementer"), "its offer changed");
  assert.deepEqual(await profiles(), []);
  console.log("PASS AGT-J7 5: a changed offer marks the allowance stale and refuses the next start");

  // Step 4: she adopts the new text and allows again; the session started before stays refused.
  await adopt("implementer", async () => (await manager.locator(`[data-allowed="implementer"]`).getByText("stale").count()) === 0
    && (await stored("implementer").getByText("offer changed").count()) === 0);
  await allow("implementer");
  await until("allowed again", async () => JSON.stringify(await profiles()) === '["implementer"]');
  assert.ok((await api("say", { session: first, key: "k4", input: "more" })).err, "the session started before stays refused");
  const second = (await start("k5", "implementer")).ok;
  assert.ok(second, "a new start");
  await api("cancel", { session: first });
  await api("cancel", { session: second });
  await until("earlier turns ended", async () =>
    (await api("turn", { session: first })).ok?.includes("idle") && (await api("turn", { session: second })).ok?.includes("idle"));
  console.log("PASS AGT-J7 6: adopted and allowed again; the earlier session stays refused");

  // s576_ac9_skill_offer_claude: full review, skill consent, profile reference, changed-offer refusal.
  const skillOffer = manager.locator('li[data-skill-offer="research"]');
  await skillOffer.waitFor();
  assert.doesNotMatch(await skillOffer.textContent(), /factoryoffers|local\//, "AGT-F-2: no skill source label");
  assert.equal(await skillOffer.getByRole("button", { name: "Adopt skill" }).isDisabled(), true);
  await skillOffer.getByRole("button", { name: "View skill" }).click();
  await manager.locator("pre.wm-offer-text").getByText("Original skill content.", { exact: false }).waitFor();
  await skillOffer.getByLabel("Adopt skill research as").fill("mine");
  await skillOffer.getByRole("button", { name: "Adopt skill" }).click();
  await until("skill adopted", async () => { await refresh(); return (await manager.locator('li[data-skill="mine"]').count()) === 1; });
  const skillProfile = '{"backend":"claude","skills":[{"adopted":"mine"}]}';
  const putSkillProfile = await manager.evaluate((profile) => window.watane.call("manage.put-profile", { name: "skill-claude", profile }), skillProfile);
  assert.ok(putSkillProfile.ok, `skill profile proposal: ${JSON.stringify(putSkillProfile)}`);
  await until("skill profile stored", async () => { await refresh(); return (await stored("skill-claude").count()) === 1; });
  refused(await start("skill-before-allow", "skill-claude"), "this client may not use this profile");
  await allow("skill-claude");
  await until("skill profile allowed", async () => (await profiles()).includes("skill-claude"));
  const skillSession = (await start("skill-1", "skill-claude")).ok;
  assert.ok(skillSession, "Claude starts with the approved skill");
  await api("change-skill"); await refresh();
  await manager.locator('li[data-skill="mine"]').getByText("offer changed").waitFor();
  refused(await start("skill-stale", "skill-claude"), "changed since the participant allowed it");
  assert.ok((await api("say", { session: skillSession, key: "skill-next", input: "more" })).err, "stale skill refuses old session new work");
  const changedOffer = manager.locator('li[data-skill-offer="research"]');
  await changedOffer.getByRole("button", { name: "View skill" }).click();
  await manager.locator("pre.wm-offer-text").getByText("Changed skill content.", { exact: false }).waitFor();
  await changedOffer.getByLabel("Adopt skill research as").fill("mine");
  await changedOffer.getByRole("button", { name: "Adopt skill" }).click();
  await until("skill readopted", async () => { await refresh(); return (await manager.locator('li[data-skill="mine"]').getByText("offer changed").count()) === 0; });
  await allow("skill-claude");
  await until("skill profile reallowed", async () => (await profiles()).includes("skill-claude"));
  assert.ok((await api("say", { session: skillSession, key: "skill-again", input: "more" })).err, "old skill revision stays pinned");
  assert.ok((await start("skill-renewed", "skill-claude")).ok, "a new Claude session starts with readopted skill bytes");
  await api("cancel", { session: skillSession });
  console.log("PASS AGT-F-2 skill Claude: full review, adoption, stale refusal, readoption and pin");

  // Step 5: she edits it (a deny rule); hers now, no longer linked; refused until she allows the edit.
  await stored("implementer").getByRole("button", { name: "implementer" }).click();
  await manager.getByText("Profile implementer").waitFor();
  await manager.getByLabel("Profile text").fill(EDITED);
  await manager.getByRole("button", { name: "Save" }).click();
  await manager.getByRole("status").filter({ hasText: /\S/ }).waitFor();
  const saved = await manager.getByRole("status").textContent();
  assert.equal(saved, "Confirm in the app", `the save: ${saved}`);
  await until("edited", async () => { await refresh(); return (await stored("implementer").getByText("adopted from an offer").count()) === 0; });
  refused(await start("k6", "implementer"), "changed since the participant allowed it");
  await allow("implementer");
  const third = await until("the edited version allowed", async () => (await start("k7", "implementer")).ok);
  await until("third turn active", async () => { const t = (await api("turn", { session: third })).ok; return t && !t.includes("idle"); });
  console.log("PASS AGT-J7 7: an edit unlinks the profile and needs a new allowance");

  // Step 6: she withdraws and closes the page; the turn stops and its next input is refused.
  const row = manager.locator(`[data-client="${CLIENT}"] [data-allowed="implementer"]`);
  await row.getByRole("button", { name: "Withdraw" }).click();
  await manager.getByRole("status").filter({ hasText: /stopping|Withdrawn/ }).waitFor();
  await manager.close();
  await until("third turn stopped", async () => (await api("turn", { session: third })).ok?.includes("idle"), 20_000);
  assert.ok((await api("say", { session: third, key: "k8", input: "more" })).err, "the stopped session's next input is refused");
  assert.deepEqual(await profiles(), ["skill-claude"], "withdrawing implementer keeps the separately allowed skill profile");

  // Step 7: with the lease gone, a page reads no profile.
  manager = await browser.newPage();
  await manager.goto(urls.manager);
  assert.equal(await manager.evaluate(async () => Object.keys(await window.watane.call("manage.profiles", { after: null, max: 8 }))[0]), "err");
  console.log("PASS AGT-J7 8-9: withdrawn, the turn stopped, and no lease is left");

  // Host contract: a failing offering mod is omitted while the healthy mod still answers.
  await openManager();
  await api("badmode", { mode: 4 });
  await refresh();
  await manager.locator('li[data-offer="flaky"]').waitFor();
  await adopt("flaky", async () => (await stored("flaky").count()) === 1);
  await api("badmode", { mode: 0 });
  await refresh();
  await stored("flaky").getByText("no longer offered").waitFor();
  const failed = await manager.evaluate(() => window.watane.call("manage.offers", { after: 0, max: 64 }));
  assert.ok(failed.ok, `the host skips a failing offering mod: ${JSON.stringify(failed)}`);
  assert.ok(failed.ok.some((o) => o.name === "implementer"), "the healthy mod still answers");
  assert.ok(!failed.ok.some((o) => o.name === "flaky"), "the failed mod is omitted");
  await api("badmode", { mode: 4 });
  await refresh();
  await until("flaky recovered", async () => (await stored("flaky").count()) === 1
    && (await stored("flaky").getByText("no longer offered").count()) === 0);
  console.log("PASS S539 r1: a failing offering mod is omitted, its adoption is gone, and recovery clears gone");
} catch (e) {
  const notRun = e instanceof NotRun;
  console.error(`${notRun ? "NOT RUN" : "FAIL"} test:host:f: ${e.stack ?? e}`);
  if (preview?.log && existsSync(preview.log)) console.error(readFileSync(preview.log, "utf8").split("\n").slice(-30).join("\n"));
  process.exitCode = notRun ? 2 : 1;
} finally {
  await browser?.close();
  if (started) {
    try { dev(client, "serve", "--stop"); } catch (e) { console.error(e.message); process.exitCode ||= 1; }
  }
  rmSync(temp, { recursive: true, force: true });
}
