// F1.2: dropping the page that drives an open ask ends the turn and frees its slot.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../slow-kit.mjs";
import { NotRun } from "./outcome.mjs";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const temp = mkdtempSync(join(tmpdir(), "s480-dropped-tab-"));
const agent = join(temp, "agent");
const env = { ...process.env, WATANE_HOME: join(temp, "home"), WATANE_DEV_CACHE: join(temp, "cache") };
const vendor = join(process.env.HOME ?? "", ".cache", "watane-dev", "vendor");
if (!env.WATANE_DEV_VENDOR && existsSync(vendor)) env.WATANE_DEV_VENDOR = vendor;
const stage = (from, to) => cpSync(from, to, { recursive: true, filter: (path) => !path.split("/").some((part) => ["target", "logic.wasm", "node_modules"].includes(part)) });
const run = (bin, args, cwd) => execFileSync(bin, args, { cwd, env, stdio: ["ignore", "pipe", "inherit"], encoding: "utf8", timeout: 900_000 });
function dev(...args) {
  const result = spawnSync("watane-dev", [...args, "--json", "--dir", agent], { env, encoding: "utf8", timeout: 900_000 });
  if (result.error?.code === "ENOENT") throw new NotRun("watane-dev missing");
  assert.equal(result.status, 0, `watane-dev ${args.join(" ")}: ${result.stdout || result.stderr}`);
  return JSON.parse(result.stdout).result;
}
const until = async (label, read, timeout = 20_000) => {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    const value = await read();
    if (value) return value;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`Timed out waiting for ${label}`);
};

let browser, preview, tab;
try {
  for (const bin of ["watane-dev", "watane", "fake-claude", "cargo"]) {
    if (spawnSync(bin, ["--version"]).error?.code === "ENOENT") throw new NotRun(`${bin} missing`);
  }
  browser = await launch().catch((error) => { throw new NotRun(`Chromium: ${error.message.split("\n")[0]}`); });
  run("npm", ["run", "build"], join(root, "console"));
  run("cargo", ["build", "--release", "--target", "wasm32-wasip2", "-p", "agent-mod"], join(root, "kernel"));
  const target = JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version", "1"], join(root, "kernel"))).target_directory;
  stage(join(root, "kernel", "wasm"), agent);
  cpSync(join(target, "wasm32-wasip2", "release", "agent_mod.wasm"), join(agent, "logic.wasm"));
  rmSync(join(agent, "ui"), { recursive: true, force: true });
  cpSync(join(root, "ui"), join(agent, "ui"), { recursive: true });
  dev("add", join(root, "provider"));
  preview = dev("serve", "--profile-manager-answer", "allow", "--profile-change-answer", "allow", "--profile-access-answer", "allow");
  const url = preview.pages.find((entry) => entry.slug === "agent" || entry.local === "agent")?.url;
  assert.ok(url, "preview has the agent console page");
  const fake = join(dirname(preview.home), "claude", "fake-claude.json");
  if (!existsSync(fake)) throw new NotRun("preview did not supply fake Claude");
  writeFileSync(fake, JSON.stringify({ steps: [
    { do: "expect-user", contains: "S480 dropped tab" },
    { do: "sleep", ms: 1000 },
    { do: "ask", tool: "Edit", input: { file_path: "drop.txt", old_string: "a", new_string: "b" }, await: true },
    { do: "message", text: "S480 after the ask" }, { do: "result" }, { do: "idle" },
  ] }));
  tab = await browser.newPage(); await tab.goto(url);
  await tab.locator("textarea[aria-label=Message]").fill("S480 dropped tab");
  await tab.locator(".wa-send:enabled").click();
  await tab.getByRole("button", { name: "Allow once" }).waitFor();
  const askId = await tab.locator("[data-ask][data-asking]").getAttribute("data-ask");
  assert.ok(askId, "the open ask has an id to check after the drop");
  await tab.close();
  const back = await browser.newPage(); await back.goto(url);
  const turn = await until("dropped drive to settle", async () => {
    const result = await back.evaluate(() => window.watane.call("sessions.list", { after: null, max: 8 }));
    const turn = JSON.parse(result.ok?.[0]?.turn ?? "null");
    return turn?.state === "idle" ? turn : null;
  }, 8_000);
  assert.equal(turn.stop?.kind, "interrupted", `ask and drive remained open after tab close: ${JSON.stringify(turn)}`);
  const decided = await back.evaluate(async (id) => {
    const listed = await window.watane.call("sessions.list", { after: null, max: 8 });
    const read = await window.watane.call("sessions.read", { session: listed.ok[0].id, after: 0, before: null, max: 256 });
    return read.ok.entries.map((entry) => JSON.parse(entry)).filter((entry) =>
      entry.kind === "ask" && entry.body.id === id && entry.body.decision);
  }, askId);
  assert.equal(decided.length, 1, `#320 P2.8: dropped drive did not durably decide ask ${askId}: ${JSON.stringify(decided)}`);
  await back.locator(".wa-user").filter({ hasText: "S480 dropped tab" }).waitFor();
  await back.locator(".wa-status-word", { hasText: "Idle" }).waitFor();
  await back.getByRole("button", { name: "Allow once" }).waitFor({ state: "detached" });
  // This journey needs a fresh home and a scripted provider; folding it into
  // console_s425 would share that script with its own live-ask cases. The native
  // s424_6_stop_and_cancel_release_claude_drive_capacity test observes the slot
  // counter directly; the host sessions API exposes no slot counter.
  console.log("PASS F1.2 dropped page ends the open ask and drive");
} catch (error) {
  const notRun = error instanceof NotRun;
  console.error(`${notRun ? "NOT RUN" : "FAIL"} regress_S480_dropped_tab: ${error.stack ?? error}`);
  process.exitCode = notRun ? 2 : 1;
} finally {
  await browser?.close();
  if (preview) { try { dev("serve", "--stop"); } catch { /* report the first failure */ } }
  rmSync(temp, { recursive: true, force: true });
}
