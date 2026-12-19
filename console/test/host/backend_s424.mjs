// S424-16 backend-only host check. Slow: only rc.5's scripted account host can
// show a real 0.2.0 awaited turn pausing and Stop cancelling its pending call.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../slow-kit.mjs";
import { NotRun } from "./outcome.mjs";
import { ok } from "./c5_conformance.mjs";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const consoleDir = join(root, "console");
const temp = mkdtempSync(join(tmpdir(), "backend-s424-"));
const env = { ...process.env, WATANE_HOME: join(temp, "home"), WATANE_DEV_CACHE: process.env.WATANE_DEV_CACHE ?? join(temp, "cache") };
// By default the host fixture isolates its build cache. A caller may reuse a
// cache for local reruns; preserve an explicit verified vendor either way.
const invokingVendor = join(process.env.WATANE_DEV_CACHE ?? join(homedir(), ".cache", "watane-dev"), "vendor");
if (!env.WATANE_DEV_VENDOR && existsSync(invokingVendor)) env.WATANE_DEV_VENDOR = invokingVendor;
const client = join(temp, "c5client");
const agent = join(temp, "agent");
const skilloffers = join(temp, "skilloffers");
const script = join(temp, "responses.json");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const stage = (from, to) => cpSync(from, to, { recursive: true, filter: (path) => !path.split("/").some((part) => ["target", "logic.wasm", "node_modules"].includes(part)) });
const run = (bin, args, cwd) => execFileSync(bin, args, { cwd, env, stdio: ["ignore", "pipe", "inherit"], encoding: "utf8", timeout: 900_000 });
function dev(dir, ...args) {
  const result = spawnSync("watane-dev", [...args, "--json", "--dir", dir], { env, encoding: "utf8", timeout: 900_000 });
  if (result.error?.code === "ENOENT") throw new NotRun("watane-dev missing");
  assert.equal(result.status, 0, `watane-dev ${args.join(" ")}: ${result.stdout || result.stderr}`);
  return JSON.parse(result.stdout).result;
}
async function until(what, read, ms = 20_000) {
  const end = Date.now() + ms; let last;
  while (Date.now() < end) {
    try { last = await read(); if (last) return last; } catch (error) { last = String(error); }
    await sleep(100);
  }
  throw new Error(`timed out: ${what} (last ${JSON.stringify(last)})`);
}
const call = (page, fn, args = {}) => page.evaluate(([fn, args]) => window.watane.call(fn, args), [fn, args]);
const api = (page, fn, args = {}) => call(page, `api.${fn}`, args);
async function pageAt(browser, url) {
  assert.ok(url, "preview page URL");
  const page = await browser.newPage();
  await page.goto(url);
  await page.waitForFunction(() => window.watane);
  return page;
}
const urlOf = (preview, slug) => preview.pages.find((page) => page.slug === slug || page.local === slug)?.url;
const reply = (text) => ({ sse: [
  { delta: text },
  { raw: `data: ${JSON.stringify({ type: "response.output_item.done", item: { type: "message", id: "msg_1", role: "assistant", content: [{ type: "output_text", text }] } })}\n\n` },
  { completed: { input_tokens: 12, output_tokens: 3 } },
] });
const skillReply = { sse: [
  { raw: `data: ${JSON.stringify({ type: "response.output_item.done", item: { type: "function_call", id: "fc_skill", call_id: "call_skill", name: "skill", arguments: '{"name":"writer"}' } })}\n\n` },
  { completed: { input_tokens: 12, output_tokens: 3 } },
] };
const toolReply = { sse: [
  { raw: `data: ${JSON.stringify({ type: "response.output_item.done", item: { type: "function_call", id: "fc_1", call_id: "call_1", name: "not_granted", arguments: "{}" } })}\n\n` },
  { completed: { input_tokens: 12, output_tokens: 3 } },
] };

let browser, preview;
try {
  for (const bin of ["watane-dev", "watane", "fake-claude", "scripted-responses", "cargo"]) {
    if (spawnSync(bin, ["--version"]).error?.code === "ENOENT") throw new NotRun(`${bin} missing`);
  }
  browser = await launch().catch((error) => { throw new NotRun(`Chromium: ${error.message.split("\n")[0]}`); });
  run("npm", ["run", "build"], consoleDir);
  run("cargo", ["build", "--release", "--target", "wasm32-wasip2", "-p", "agent-mod"], join(root, "kernel"));
  const kernelTarget = JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version", "1"], join(root, "kernel"))).target_directory;
  stage(join(root, "kernel", "wasm"), agent);
  stage(join(consoleDir, "test", "host", "c5client"), client);
  stage(join(consoleDir, "test", "host", "skilloffers"), skilloffers);
  cpSync(join(kernelTarget, "wasm32-wasip2", "release", "agent_mod.wasm"), join(agent, "logic.wasm"));
  rmSync(join(agent, "ui"), { recursive: true, force: true });
  cpSync(join(root, "ui"), join(agent, "ui"), { recursive: true });
  dev(agent, "add", join(root, "provider"));
  dev(skilloffers, "add", agent);
  dev(client, "add", agent);
  // Keep the skill-only offerer in this served installation through a real nested call.
  const clientWorld = join(client, "wit", "world.wit");
  writeFileSync(clientWorld, readFileSync(clientWorld, "utf8")
    .replace("  %list:", "  skill-ping: async func();\n  change-skilloffer: async func();\n  %list:")
    .replace("  export api;", "  import mods:skilloffers/api@0.2.0;\n  export api;"));
  const clientLogic = join(client, "logic", "src", "lib.rs");
  writeFileSync(clientLogic, readFileSync(clientLogic, "utf8").replace("impl Guest for Client {",
    "impl Guest for Client {\n    async fn skill_ping() { mods::skilloffers::api::ping().await; }\n    async fn change_skilloffer() { mods::skilloffers::api::change().await; }"));
  dev(client, "add", skilloffers);
  cpSync(join(agent, "wit", "deps"), join(client, "wit", "deps"), { recursive: true });
  writeFileSync(script, JSON.stringify({ models: ["gpt-5"], replies: [
    { "usage-limit": { resets_in_s: 4 } }, reply("resumed answer"), "stall", toolReply, reply("summary"), skillReply, reply("skill finished"), skillReply, reply("new skill finished"),
  ] }));
  preview = dev(client, "serve", "--script", script, "--profile-manager-answer", "allow", "--profile-change-answer", "allow", "--profile-access-answer", "allow", "--skill-store-answer", "allow");
  const clientPage = await pageAt(browser, urlOf(preview, "c5client"));
  const manager = await pageAt(browser, new URL("manager/index.html", urlOf(preview, "agent")).href);
  await api(clientPage, "profiles");
  await manager.getByRole("button", { name: "Open" }).click();
  await manager.locator(".wm-code").waitFor({ timeout: 15_000 });
  ok(await call(manager, "manage.put-profile", { name: "scripted", profile: '{"backend":"openai","model":"gpt-5","tools":[]}' }), "store scripted profile");
  await until("scripted profile stored", async () => ok(await call(manager, "manage.profiles", { after: null, max: 64 }), "profiles").some((profile) => profile.name === "scripted"));
  ok(await call(manager, "manage.allow", { client: "local/c5client", profile: "scripted" }), "allow scripted profile");
  await until("scripted profile allowed", async () => (await api(clientPage, "profiles")).includes("scripted"));

  const spare = await pageAt(browser, urlOf(preview, "c5client"));
  await spare.evaluate(() => { window.__backendPending = window.watane.call("api.role-turn", { key: "backend-pause", profile: "scripted", text: "pause then resume" }); });
  const pausedId = await until("OpenAI session", async () => ok(await api(clientPage, "list"), "list")[0]);
  const pausedAt = await until("usage limit pauses turn", async () => {
    const page = ok(await api(clientPage, "read", { session: pausedId, after: 0, before: null, max: 256 }), "read pause");
    return page.entries.map((entry) => JSON.parse(entry)).find((entry) => entry.kind === "turn" && entry.body?.state === "paused");
  });
  assert.ok(pausedAt.body?.until, "AGT-F-24: pause names reset time");
  const result = await spare.evaluate(() => window.__backendPending);
  assert.equal(ok(result, "resumed awaited turn").answer, "resumed answer", "AGT-F-24: resumed turn returns final text");
  console.log("PASS S424 backend OpenAI usage pause and awaited resume");

  await spare.evaluate(() => { window.__backendPending = window.watane.call("api.role-turn", { key: "backend-stop", profile: "scripted", text: "stop this turn" }); });
  const stopId = await until("second OpenAI session", async () => ok(await api(clientPage, "list"), "list").find((id) => id !== pausedId));
  await api(clientPage, "cancel", { session: stopId });
  const stopped = await spare.evaluate(() => window.__backendPending);
  const stoppedKind = typeof stopped?.err === "string" ? stopped.err : Object.keys(stopped?.err ?? {})[0];
  assert.equal(stoppedKind, "failed", `AGT-F-36 / AGT-F-60: Stop returns failed role turn: ${JSON.stringify(stopped)}`);
  const stoppedPage = ok(await api(clientPage, "read", { session: stopId, after: 0, before: null, max: 256 }), "read stopped turn");
  assert.ok(stoppedPage.entries.map((entry) => JSON.parse(entry)).some((entry) => entry.kind === "turn" && entry.body?.state === "idle" && entry.body?.stop?.kind === "interrupted"), "AGT-F-36 / AGT-F-60: Stop records an interrupted turn");
  console.log("PASS S424 backend Stop cancels awaited OpenAI turn");

  ok(await call(manager, "manage.put-profile", { name: "stepcap", profile: '{"backend":"openai","model":"gpt-5","max-turns":1}' }), "store one-step profile");
  await until("one-step profile stored", async () => ok(await call(manager, "manage.profiles", { after: null, max: 64 }), "profiles").some((profile) => profile.name === "stepcap"));
  ok(await call(manager, "manage.allow", { client: "local/c5client", profile: "stepcap" }), "allow one-step profile");
  await until("one-step profile allowed", async () => (await api(clientPage, "profiles")).includes("stepcap"));
  const cappedId = ok(await api(clientPage, "start", { key: "backend-stepcap", profile: "stepcap", overlay: "{}", input: '[{"type":"text","text":"try one tool"}]' }), "start one-step session");
  await api(clientPage, "drive", { session: cappedId });
  const capped = ok(await api(clientPage, "read", { session: cappedId, after: 0, before: null, max: 256 }), "read one-step session");
  const cappedEntries = capped.entries.map((entry) => JSON.parse(entry));
  assert.ok(cappedEntries.some((entry) => entry.kind === "message" && entry.body?.content?.some((block) => block.text === "summary")), "AGT-F-36: step cap requests one summary");
  assert.ok(cappedEntries.some((entry) => entry.kind === "turn" && entry.body?.stop?.limit === "model-steps"), "AGT-F-36: step cap stops the turn");
  console.log("PASS S424 backend OpenAI model-step cap and summary");
  // s576_ac10_skill_offer_openai: real collect, app answer and exact OpenAI skill bytes.
  const skillRows = ok(await call(manager, "skill-manage.skill-offers", { after: 0, max: 16 }), "skill offers");
  const writer = skillRows.find((row) => row.name === "writer");
  assert.ok(writer, `skill-only offerer linked: ${JSON.stringify(skillRows)}`);
  const full = ok(await call(manager, "skill-manage.skill-offer-text", { offer: "writer", digest: writer.digest }), "skill text");
  assert.equal(full.files[0].path, "SKILL.md");
  assert.match(full.files[0].content, /Use short sentences/);
  ok(await call(manager, "skill-manage.adopt-skill", { offer: "writer", digest: writer.digest, as: "my-writer" }), "adopt writer");
  await until("writer adopted", async () => ok(await call(manager, "skill-manage.adopted-skills", { after: null, max: 16 }), "stored skills").some((row) => row.name === "my-writer"));
  const skillProfile = JSON.stringify({ backend: "openai", model: "gpt-5", skills: [{ adopted: "my-writer" }], allow: ["skill"] });
  ok(await call(manager, "manage.put-profile", { name: "writer-role", profile: skillProfile }), "store skill profile");
  await until("writer role stored", async () => ok(await call(manager, "manage.profiles", { after: null, max: 64 }), "profiles").some((row) => row.name === "writer-role"));
  assert.match(ok(await call(manager, "manage.profile", { name: "writer-role" }), "stored writer role"), /"adopted":"my-writer"/, "stored OpenAI role retains its adopted reference");
  assert.ok(!(await api(clientPage, "profiles")).includes("writer-role"), "adoption grants no client access");
  ok(await call(manager, "manage.allow", { client: "local/c5client", profile: "writer-role" }), "allow writer role");
  await until("writer role allowed", async () => (await api(clientPage, "profiles")).includes("writer-role"));
  const skillId = ok(await api(clientPage, "start", { key: "backend-skill", profile: "writer-role", overlay: "{}", input: '[{"type":"text","text":"write"}]' }), "start skill session");
  ok(await api(clientPage, "drive", { session: skillId }), "drive skill session");
  const skillPage = ok(await api(clientPage, "read", { session: skillId, after: 0, before: null, max: 256 }), "read skill session");
  assert.match(JSON.stringify(skillPage.entries), /Use short sentences/, `AGT-F-2: skill tool returned the approved SKILL.md bytes: ${JSON.stringify(skillPage.entries)}`);
  await api(clientPage, "change-skilloffer");
  ok(await call(manager, "skill-manage.skill-offers", { after: 0, max: 16 }), "refresh changed skill offer");
  const stale = await api(clientPage, "start", { key: "backend-skill-stale", profile: "writer-role", overlay: "{}", input: '[{"type":"text","text":"write"}]' });
  const staleError = String(stale.err);
  assert.match(staleError, /field: "profile"/, `AGT-F-2: changed skill refuses the stale client's new OpenAI session: ${JSON.stringify(stale)}`);
  assert.match(staleError, /reason: "changed since the participant allowed it"/, `AGT-F-2: the client receives the fixed stale-profile reason: ${JSON.stringify(stale)}`);
  assert.doesNotMatch(staleError, /my-writer|offer changed|no longer offered/, `AGT-F-2: an unallowed client learns no local skill name or standing: ${JSON.stringify(stale)}`);
  const changed = ok(await call(manager, "skill-manage.skill-offers", { after: 0, max: 16 }), "changed skill offers").find((row) => row.name === "writer");
  ok(await call(manager, "skill-manage.adopt-skill", { offer: "writer", digest: changed.digest, as: "my-writer" }), "readopt writer");
  await until("writer readopted", async () => ok(await call(manager, "skill-manage.adopted-skills", { after: null, max: 16 }), "stored skills").some((row) => row.name === "my-writer" && row.rev === 2 && !row.stale));
  ok(await call(manager, "manage.allow", { client: "local/c5client", profile: "writer-role" }), "reallow writer role");
  await until("writer role reallowed", async () => (await api(clientPage, "profiles")).includes("writer-role"));
  const renewed = ok(await api(clientPage, "start", { key: "backend-skill-renewed", profile: "writer-role", overlay: "{}", input: '[{"type":"text","text":"write"}]' }), "start renewed skill session");
  ok(await api(clientPage, "drive", { session: renewed }), "drive renewed skill session");
  const renewedPage = ok(await api(clientPage, "read", { session: renewed, after: 0, before: null, max: 256 }), "read renewed skill session");
  assert.match(JSON.stringify(renewedPage.entries), /Use long sentences/, "AGT-F-2: readoption supplies new approved bytes to a new OpenAI session");
  console.log("PASS AGT-F-2 skill OpenAI: approved bytes reached the skill tool, then readoption took effect");
  await spare.close(); await manager.close(); await clientPage.close();
} catch (error) {
  const missing = error instanceof NotRun;
  console.error(`${missing ? "NOT RUN" : "FAIL"} test:host:backend: ${error.stack ?? error}`);
  if (preview?.log && existsSync(preview.log)) console.error(readFileSync(preview.log, "utf8").split("\n").slice(-25).join("\n"));
  process.exitCode = missing ? 2 : 1;
} finally {
  await browser?.close();
  if (preview) { try { dev(client, "serve", "--stop"); } catch {} }
  rmSync(temp, { recursive: true, force: true });
}
