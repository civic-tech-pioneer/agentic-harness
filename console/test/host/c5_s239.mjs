// S424-14 C5-async: the same awaited role-turn assertions on kernel and mock.
// Slow: only a real Watane 0.2.0 preview proves cross-mod async calls and direct pipes.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../slow-kit.mjs";
import { NotRun } from "./outcome.mjs";
import { bounded, conformance, input, ok } from "./c5_conformance.mjs";

const consoleDir = fileURLToPath(new URL("../..", import.meta.url));
const root = join(consoleDir, "..");
const temp = mkdtempSync(join(tmpdir(), "c5-s239-"));
const env = { ...process.env, WATANE_HOME: join(temp, "home"), WATANE_DEV_CACHE: join(temp, "cache") };
const answer = '[{"type":"text","text":"rated"}]';
const legs = ["mock", "kernel"].includes(process.env.C5_LEGS) ? [process.env.C5_LEGS] : ["mock", "kernel"];
const clientIdentity = "local/c5client";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const run = (bin, args, cwd) => execFileSync(bin, args, { cwd, env, stdio: ["ignore", "pipe", "inherit"], encoding: "utf8", timeout: 900_000 });
const stage = (from, to) => cpSync(from, to, { recursive: true, filter: (p) => !p.split("/").some((x) => ["target", "logic.wasm", "node_modules"].includes(x)) });
function dev(dir, ...args) {
  const r = spawnSync("watane-dev", [...args, "--json", "--dir", dir], { env, encoding: "utf8", timeout: 900_000 });
  if (r.error?.code === "ENOENT") throw new NotRun("watane-dev is missing from PATH");
  assert.equal(r.status, 0, `watane-dev ${args.join(" ")}: ${r.stdout || r.stderr}`);
  return JSON.parse(r.stdout).result;
}
async function until(what, f, ms = 20_000) {
  const end = Date.now() + ms; let last;
  while (Date.now() < end) {
    try { last = await bounded(what, f, Math.max(1, end - Date.now())); if (last) return last; } catch (e) { last = e; }
    await sleep(200);
  }
  throw new Error(`timed out: ${what} (last ${JSON.stringify(last)})`);
}
const pageOf = (preview, slug) => preview.pages.find((p) => p.slug === slug || p.local === slug)?.url;
async function pageAt(browser, url, label) {
  assert.ok(url, `preview has the ${label} page`);
  const page = await browser.newPage();
  const browserErrors = [];
  page.on("pageerror", (error) => browserErrors.push(error.message));
  page.on("console", (message) => { if (message.type() === "error") browserErrors.push(message.text()); });
  const response = await page.goto(url);
  try {
    await page.waitForFunction(() => window.watane);
  } catch (error) {
    const state = await page.evaluate(() => ({
      title: document.title,
      body: document.body?.textContent?.slice(0, 1000),
      scripts: Array.from(document.scripts, (script) => script.src),
      watane: typeof window.watane,
    })).catch((cause) => ({ readError: String(cause) }));
    throw new Error(`${label} page did not expose window.watane: ${JSON.stringify({ url: page.url(), http: response?.status(), state, browserErrors })}`, { cause: error });
  }
  return page;
}
const call = (page, fn, args = {}) => bounded(`C5 setup call ${fn}`, () => page.evaluate(([method, value]) => window.watane.call(method, value), [fn, args]), 30_000);
const api = (page, fn, args = {}) => call(page, `api.${fn}`, args);

let browser, preview, activeClient, activeClientPage, activeSparePage;
try {
  for (const bin of ["watane-dev", "watane", "fake-claude", "cargo"]) if (spawnSync(bin, ["--version"]).error?.code === "ENOENT") throw new NotRun(`${bin} is missing from PATH`);
  browser = await launch().catch((e) => { throw new NotRun(`Chromium cannot start: ${e.message.split("\n")[0]}`); });
  const vendor = join(process.env.HOME ?? "", ".cache", "watane-dev", "vendor");
  if (!env.WATANE_DEV_VENDOR && existsSync(vendor)) env.WATANE_DEV_VENDOR = vendor;
  run("npm", ["run", "build"], consoleDir);
  if (legs.includes("kernel")) run("cargo", ["build", "--release", "--target", "wasm32-wasip2", "-p", "agent-mod"], join(root, "kernel"));
  // #237: the mock leg uses mock/logic.wasm as `watane-dev test` in mock/ (mock-ci's step before this
  // suite, and the gate) left it; the suite builds it that same way only when it is missing.
  const mockBuilt = join(root, "mock", "logic.wasm");
  if (!existsSync(mockBuilt)) dev(join(root, "mock"), "test");
  const kernelTarget = JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version", "1"], join(root, "kernel"))).target_directory;
  for (const label of legs) {
    console.log(`C5 ${label}: staging served fixture`);
    const folder = join(temp, label); const agent = join(folder, "agent");
    const client = join(folder, "c5client");
    stage(join(root, label === "mock" ? "mock" : "kernel/wasm"), agent);
    stage(join(consoleDir, "test", "host", "c5client"), client);
    {
      const built = label === "mock" ? mockBuilt : join(kernelTarget, "wasm32-wasip2", "release", "agent_mod.wasm");
      cpSync(built, join(agent, "logic.wasm"));
    }
    if (label === "kernel") {
      rmSync(join(agent, "ui"), { recursive: true, force: true }); cpSync(join(root, "ui"), join(agent, "ui"), { recursive: true });
      dev(agent, "add", join(root, "provider"));
    }
    dev(client, "add", agent);
    // The local provider's world imports host and Claude packages; keep their
    // canonical WIT files available while building this disposable client.
    cpSync(join(agent, "wit", "deps"), join(client, "wit", "deps"), { recursive: true });
    if (label === "mock") {
      const contract = dev(client, "test").contract;
      assert.equal(contract.files, 1, "c5client: forward.json is its contract");
      assert.equal(contract.failed, 0, `c5client contract: ${JSON.stringify(contract.failures)}`);
    }
    preview = dev(client, "serve", "--profile-manager-answer", "allow", "--profile-change-answer", "allow", "--profile-access-answer", "allow");
    console.log(`C5 ${label}: preview ready`);
    activeClient = client;
    const clientPage = await pageAt(browser, pageOf(preview, "c5client"), "C5 client");
    activeClientPage = clientPage;
    const sparePage = await pageAt(browser, pageOf(preview, "c5client"), "second C5 client tab");
    activeSparePage = sparePage;
    const agentPage = await pageAt(browser, pageOf(preview, "agent"), "agent console");
    let prepareCase = async () => {};
    if (label === "mock") {
      ok(await call(agentPage, "script.install", { profile: "rater", subject: input, answer, failed: false }), "install first script");
      ok(await call(agentPage, "script.install", { profile: "rater", subject: "item-2", answer: '[{"type":"text","text":"second"}]', failed: false }), "install live script");
      ok(await call(agentPage, "script.install", { profile: "rater", subject: "item-failed", answer, failed: true }), "install failed turn");
      ok(await call(agentPage, "script.install", { profile: "rater", subject: "item-unreadable", answer: "[]", failed: false }), "install unreadable turn");
      ok(await call(agentPage, "script.outage", { profile: "rater", subject: "item-outage" }), "install outage");
      ok(await call(agentPage, "script.hold", { profile: "rater", subject: "item-cancel" }), "hold cancellable turn");
      ok(await call(agentPage, "script.allow", { client: clientIdentity, profile: "rater" }), "pin rater to client");
    } else {
      const fake = join(dirname(preview.home), "claude", "fake-claude.json");
      if (!existsSync(fake)) throw new NotRun("preview did not supply fake Claude");
      // Force several kernel heartbeat ticks while a served event read is pending (#290).
      writeFileSync(fake, JSON.stringify({ steps: [
        { do: "expect-user", contains: "item-1" }, { do: "sleep", ms: 250 },
        { do: "message", text: "rated" }, { do: "result" }, { do: "idle" },
      ] }));
      await api(clientPage, "profiles"); // registers the client with the kernel
      const manager = await pageAt(browser, new URL("manager/index.html", pageOf(preview, "agent")).href, "agent profile manager");
      await manager.getByRole("button", { name: "Open" }).click();
      // The pairing code is shown while the manager still returns not-owner.
      // Its Close button appears only after the lease and first profiles read.
      await manager.getByRole("button", { name: "Close", exact: true }).waitFor({ timeout: 15_000 });
      ok(await call(manager, "manage.put-profile", { name: "rater", profile: '{"backend":"claude","tools":[]}' }), "store profile");
      await until("stored rater", async () => ok(await call(manager, "manage.profiles", { after: null, max: 64 }), "stored profiles").some((p) => p.name === "rater"));
      ok(await call(manager, "manage.allow", { client: clientIdentity, profile: "rater" }), "allow profile");
      await until("rater allowed", async () => (await api(clientPage, "profiles")).includes("rater"));
      await manager.close();
      const binary = join(dirname(fake), "fake-claude");
      const parked = `${binary}.parked`;
      prepareCase = async (subject) => {
        if (existsSync(parked)) renameSync(parked, binary);
        if (subject === "item-outage") { renameSync(binary, parked); return; }
        const steps = subject === "item-failed"
          ? [{ do: "expect-user", contains: subject }, { do: "sleep", ms: 250 },
            { do: "result", subtype: "error_max_turns" }, { do: "idle" }]
          : subject === "item-unreadable"
            ? [{ do: "expect-user", contains: subject }, { do: "result" }, { do: "idle" }]
            : subject === "item-2"
              ? [{ do: "expect-user", contains: subject }, { do: "message", text: "second" }, { do: "result" }, { do: "idle" }]
            : [{ do: "expect-user", contains: subject }, { do: "sleep", ms: 15_000 }, { do: "message", text: "late" }, { do: "result" }, { do: "idle" }];
        writeFileSync(fake, JSON.stringify({ steps }));
      };
    }
    await conformance(clientPage, label, agentPage, sparePage, prepareCase);
    if (label === "kernel") {
      // S638 / AGT-F-58: two scripted kernel turns of one owner finish together.
      // This observes the host commit as well as the kernel's separate keys.
      const fake = join(dirname(preview.home), "claude", "fake-claude.json");
      const binary = join(dirname(fake), "fake-claude");
      if (existsSync(`${binary}.parked`)) renameSync(`${binary}.parked`, binary);
      writeFileSync(fake, JSON.stringify({ steps: [
        { do: "expect-user", contains: "item-1" }, { do: "sleep", ms: 250 },
        { do: "message", text: "rated" }, { do: "result" }, { do: "idle" },
      ] }));
      const parallel = await bounded("S638 parallel kernel role turns", () => clientPage.evaluate(() =>
        Promise.all(["s638-kernel-a", "s638-kernel-b"].map((key) =>
          window.watane.call("api.role-turn", { key, profile: "rater", text: "item-1" })))), 30_000);
      const answers = parallel.map((result) => ok(result, "S638 parallel kernel role turn"));
      assert.notEqual(answers[0].session, answers[1].session, "S638: distinct kernel role sessions");
      for (const [index, key] of ["s638-kernel-a", "s638-kernel-b"].entries()) {
        assert.deepEqual(await api(clientPage, "role-turn", { key, profile: "rater", text: "item-1" }), parallel[index], "S638: kernel replay keeps each answer");
      }
      console.log("PASS S638 kernel simultaneous scripted role turns");
    }
    console.log(`C5 ${label}: stopping preview`);
    await prepareCase("item-cancel"); // restores a parked fake binary after an outage
    await clientPage.close(); await agentPage.close();
    activeClientPage = null; activeSparePage = null;
    dev(client, "serve", "--stop");
    activeClient = null;
  }
} catch (e) {
  const notRun = e instanceof NotRun;
  console.error(`${notRun ? "NOT RUN" : "FAIL"} test:host:c5: ${e.stack ?? e}`);
  if (preview?.pages) console.error(`C5 preview pages: ${JSON.stringify(preview.pages)}`);
  const diagnosticPage = [activeSparePage, activeClientPage].find((page) => page && !page.isClosed());
  if (diagnosticPage) {
    const key = String(e).match(/key=([^\s]+)/)?.[1] ?? "unknown";
    try {
      // Public sessions.list/read exposes transcripts, not a key-to-session
      // lookup. The newest sessions are the closest available kernel view.
      const listed = await bounded("C5 failure sessions.list", () => diagnosticPage.evaluate(() => window.watane.call("api.list", {})), 2_000);
      const ids = ok(listed, "C5 failure list");
      console.error(`C5 kernel view key=${key}: sessions=${JSON.stringify(ids)}`);
      for (const session of ids.slice(-5)) {
        const page = await bounded("C5 failure sessions.read", () => diagnosticPage.evaluate((id) => window.watane.call("api.read", { session: id, after: 0, before: null, max: 256 }), session), 2_000);
        const entries = ok(page, "C5 failure read").entries.map((line) => JSON.parse(line));
        console.error(`C5 kernel view key=${key} session=${session}: ${JSON.stringify(entries.slice(-12)).slice(0, 8_000)}`);
      }
    } catch (diagnostic) { console.error(`C5 kernel view key=${key}: unavailable: ${diagnostic}`); }
  }
  if (preview?.home) {
    const fakeLog = join(dirname(preview.home), "claude", "fake-claude.log");
    if (existsSync(fakeLog)) {
      const stdin = readFileSync(fakeLog, "utf8").split("\n").flatMap((line) => {
        try { const item = JSON.parse(line); return typeof item.stdin === "string" ? [item.stdin] : []; }
        catch { return []; }
      });
      console.error(`C5 fake Claude stdin: ${JSON.stringify(stdin.slice(-10))}`);
    }
  }
  if (preview?.log && existsSync(preview.log)) console.error(`C5 host log (${preview.log}):\n${readFileSync(preview.log, "utf8").split("\n").slice(-200).join("\n")}`);
  process.exitCode = notRun ? 2 : 1;
} finally {
  await browser?.close();
  if (activeClient) { try { dev(activeClient, "serve", "--stop"); } catch {} }
  rmSync(temp, { recursive: true, force: true });
}
