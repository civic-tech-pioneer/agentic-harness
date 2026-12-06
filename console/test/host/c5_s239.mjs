// S239 C5: one tool-less client suite on the real kernel and on the scripted mock.
// Slow: each leg starts a real Watane preview and the kernel leg uses the fake Claude binary.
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
const temp = mkdtempSync(join(tmpdir(), "c5-s239-"));
const env = { ...process.env, WATANE_HOME: join(temp, "home"), WATANE_DEV_CACHE: join(temp, "cache") };
const input = '[{"type":"text","text":"item-1"}]';
const answer = '[{"type":"text","text":"rated"}]';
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
    try { last = await f(); if (last) return last; } catch (e) { last = e; }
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
const call = (page, fn, args = {}) => page.evaluate(([fn, args]) => window.watane.call(fn, args), [fn, args]);
const api = (page, fn, args = {}) => call(page, `api.${fn}`, args);
const ok = (r, what) => { assert.ok(r && Object.hasOwn(r, "ok"), `${what}: ${JSON.stringify(r)}`); return r.ok; };

// The same assertions run on each provider. A changed mock that duplicates a key or
// reverses message and turn fails here, as does a client WIT mismatch.
async function conformance(client, label) {
  const profiles = await api(client, "profiles");
  assert.ok(profiles.includes("rater"), `${label}: profile visible`);
  assert.deepEqual(await api(client, "check", { profile: "rater", overlay: "{}" }), [], `${label}: profile checks`);
  const start = () => api(client, "start", { key: "c5-key", profile: "rater", input });
  const id = ok(await start(), `${label}: start`);
  // AGT-F-6: the same key returns the same session.
  assert.equal(ok(await start(), `${label}: repeated start`), id, `${label}: start key is idempotent`);
  const entries = await until(`${label}: agent message and idle turn`, async () => {
    const p = ok(await api(client, "read", { session: id, after: 0, before: null, max: 256 }), `${label}: read`);
    const es = p.entries.map((s) => JSON.parse(s));
    const message = es.findIndex((e) => e.kind === "message" && e.body?.role === "agent");
    const turn = es.findIndex((e, i) => i > message && e.kind === "turn" && e.body?.state === "idle");
    return message >= 0 && turn > message ? es : null;
  });
  assert.equal(entries[0].kind, "message", `${label}: first entry is a message`);
  assert.equal(entries[0].body?.role, "user", `${label}: first entry is the user`);
  assert.deepEqual(entries[0].body?.content, JSON.parse(input), `${label}: first entry has input`);
  const message = entries.find((e) => e.kind === "message" && e.body?.role === "agent");
  assert.ok(message.body.content.some((b) => b.text === "rated"), `${label}: scripted answer`);
  assert.ok(entries.some((e) => e.kind === "turn" && e.body?.stop?.kind === "completed"), `${label}: completed turn`);
  assert.ok(typeof ok(await api(client, "attach", { session: id, after: 0, caps: "{}" }), `${label}: attach`) === "string");
  const attached = await until(`${label}: attach replay`, async () => {
    const items = (await api(client, "attach-items")).map((s) => JSON.parse(s)?._meta?.watane);
    return items.some((item) => item?.type === "synced") ? items : null;
  });
  // AGT-F-8: replay carries every stored entry exactly once.
  assert.deepEqual(attached.filter((item) => item?.type === "entry").map((item) => item.entry.i), entries.map((entry) => entry.i), `${label}: attach replays every entry`);
  assert.equal(attached.find((item) => item?.type === "synced")?.through, entries.at(-1).i, `${label}: attach synced through last entry`);
  // regress_S287_attach_resets_items (#230): a second attach starts the client's item list afresh,
  // so it cannot read the first attach's `synced`; before `synced` come entries only (TECHNICAL 9.4).
  ok(await api(client, "attach", { session: id, after: entries.at(-1).i, caps: "{}" }), `${label}: second attach`);
  const again = await until(`${label}: second attach synced`, async () => {
    const items = (await api(client, "attach-items")).map((s) => JSON.parse(s)?._meta?.watane);
    return items.some((item) => item?.type === "synced") ? items : null;
  });
  const replayed = again.slice(0, again.findIndex((item) => item?.type === "synced"));
  assert.deepEqual(replayed.map((item) => item?.type === "entry" ? item.entry.i : item?.type), [], `${label}: a second attach after the last entry replays nothing`);
  // AGT-F-7: the client sees its own session.
  assert.ok(ok(await api(client, "list"), `${label}: list`).includes(id), `${label}: listed`);
  ok(await api(client, "delete", { session: id }), `${label}: delete`);
  assert.ok(!ok(await api(client, "list"), `${label}: list after delete`).includes(id), `${label}: deleted`);
  console.log(`PASS C5 ${label}: tool-less client, repeated key, message then idle, attach, delete`);
}

let browser, preview, activeClient;
try {
  for (const bin of ["watane-dev", "watane", "fake-claude", "cargo"]) if (spawnSync(bin, ["--version"]).error?.code === "ENOENT") throw new NotRun(`${bin} is missing from PATH`);
  browser = await launch().catch((e) => { throw new NotRun(`Chromium cannot start: ${e.message.split("\n")[0]}`); });
  const vendor = join(process.env.HOME ?? "", ".cache", "watane-dev", "vendor");
  if (!env.WATANE_DEV_VENDOR && existsSync(vendor)) env.WATANE_DEV_VENDOR = vendor;
  const installed = process.env.C5_RELEASE_LINK;
  if (!installed) {
    run("npm", ["run", "build"], consoleDir);
    run("cargo", ["build", "--release", "--target", "wasm32-wasip2", "-p", "agent-mod"], join(root, "kernel"));
  }
  // #237: the mock leg uses mock/logic.wasm as `watane-dev test` in mock/ (mock-ci's step before this
  // suite, and the gate) left it; the suite builds it that same way only when it is missing.
  const mockBuilt = join(root, "mock", "logic.wasm");
  if (!existsSync(mockBuilt)) dev(join(root, "mock"), "test");
  const kernelTarget = installed ? null : JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version", "1"], join(root, "kernel"))).target_directory;
  for (const label of ["mock", "kernel"]) {
    const folder = join(temp, label); const agent = join(folder, "agent");
    const client = join(folder, "c5client");
    if (label === "mock" || !installed) stage(join(root, label === "mock" ? "mock" : "kernel/wasm"), agent);
    stage(join(consoleDir, "test", "host", "c5client"), client);
    if (label === "mock" || !installed) {
      const built = label === "mock" ? mockBuilt : join(kernelTarget, "wasm32-wasip2", "release", "agent_mod.wasm");
      cpSync(built, join(agent, "logic.wasm"));
    }
    if (label === "kernel") {
      if (installed) {
        assert.ok(process.env.C5_PUBLISHER_HOME, "C5_PUBLISHER_HOME is needed for the installed release");
        const added = dev(client, "add", "--release", installed, "--home", process.env.C5_PUBLISHER_HOME);
        const publisher = installed.match(/^watane:([^@]+)@/)?.[1];
        assert.equal(added.publisher, publisher, "C5 serves the publisher's agent release");
        assert.equal(added.release, `${publisher}/agent@${added.version}`, "C5 uses the released kernel identity and package");
        // A dev preview installs cached release packages as folders. Its runtime
        // therefore calls the signed kernel as local/agent. Keep the kernel's
        // signed bytes, but use a preview-only Claude provider pinned to that
        // preview identity. The desktop leg below exercises the actual signed
        // kernel/provider identities in the app host.
        const config = JSON.parse(readFileSync(join(client, ".watane-dev.json"), "utf8"));
        const packageId = config.release_providers?.agent?.package;
        assert.ok(packageId, "released agent package is recorded in the dev cache");
        const cachedAgent = join(env.WATANE_DEV_CACHE, "providers", packageId);
        stage(cachedAgent, agent);
        cpSync(join(cachedAgent, "logic.wasm"), join(agent, "logic.wasm"));
        const localProvider = join(folder, "claude-code");
        stage(join(root, "provider"), localProvider);
        const providerTarget = JSON.parse(run("cargo", ["metadata", "--manifest-path", join(root, "provider/logic/Cargo.toml"), "--no-deps", "--format-version", "1"], root)).target_directory;
        execFileSync("cargo", ["build", "--locked", "--manifest-path", join(root, "provider/logic/Cargo.toml"), "--release", "--target", "wasm32-wasip2"], {
          cwd: root, env: { ...env, AGENT_KERNEL_IDENTITY: "local/agent" }, stdio: "inherit", timeout: 900_000,
        });
        cpSync(join(providerTarget, "wasm32-wasip2/release/claude_code.wasm"), join(localProvider, "logic.wasm"));
        dev(agent, "add", localProvider);
        dev(client, "add", agent);
      } else {
        rmSync(join(agent, "ui"), { recursive: true, force: true }); cpSync(join(root, "ui"), join(agent, "ui"), { recursive: true });
        dev(agent, "add", join(root, "provider"));
      }
    }
    if (label === "mock" || !installed) dev(client, "add", agent);
    if (label === "mock") {
      const contract = dev(client, "test").contract;
      assert.equal(contract.files, 1, "c5client: forward.json is its contract");
      assert.equal(contract.failed, 0, `c5client contract: ${JSON.stringify(contract.failures)}`);
    }
    preview = dev(client, "serve", "--profile-manager-answer", "allow", "--profile-change-answer", "allow", "--profile-access-answer", "allow");
    activeClient = client;
    const clientPage = await pageAt(browser, pageOf(preview, "c5client"), "C5 client");
    const agentPage = await pageAt(browser, pageOf(preview, "agent"), "agent console");
    if (label === "mock") {
      ok(await call(agentPage, "script.install", { profile: "rater", subject: input, answer, failed: false }), "install script");
    } else {
      const fake = join(dirname(preview.home), "claude", "fake-claude.json");
      if (!existsSync(fake)) throw new NotRun("preview did not supply fake Claude");
      writeFileSync(fake, JSON.stringify({ steps: [{ do: "expect-user", contains: "item-1" }, { do: "message", text: "rated" }, { do: "result" }, { do: "idle" }] }));
      await api(clientPage, "profiles"); // registers the client with the kernel
      const manager = await pageAt(browser, new URL("manager/index.html", pageOf(preview, "agent")).href, "agent profile manager");
      await manager.getByRole("button", { name: "Open" }).click();
      await manager.locator(".wm-code").waitFor({ timeout: 15_000 });
      ok(await call(manager, "manage.put-profile", { name: "rater", profile: '{"backend":"claude","tools":[]}' }), "store profile");
      await until("stored rater", async () => ok(await call(manager, "manage.profiles", { after: null, max: 64 }), "stored profiles").some((p) => p.name === "rater"));
      ok(await call(manager, "manage.allow", { client: clientIdentity, profile: "rater" }), "allow profile");
      await until("rater allowed", async () => (await api(clientPage, "profiles")).includes("rater"));
      await manager.close();
    }
    await conformance(clientPage, installed && label === "kernel" ? "installed kernel" : label);
    await clientPage.close(); await agentPage.close();
    dev(client, "serve", "--stop");
    activeClient = null;
  }
} catch (e) {
  const notRun = e instanceof NotRun;
  console.error(`${notRun ? "NOT RUN" : "FAIL"} test:host:c5: ${e.stack ?? e}`);
  if (preview?.pages) console.error(`C5 preview pages: ${JSON.stringify(preview.pages)}`);
  if (preview?.log && existsSync(preview.log)) console.error(readFileSync(preview.log, "utf8").split("\n").slice(-30).join("\n"));
  process.exitCode = notRun ? 2 : 1;
} finally {
  await browser?.close();
  if (activeClient) { try { dev(activeClient, "serve", "--stop"); } catch {} }
  rmSync(temp, { recursive: true, force: true });
}
