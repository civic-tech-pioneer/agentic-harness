// S425: Alice's live console journey on Watane 0.2.0 with dev's fake Claude.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../slow-kit.mjs";
import { NotRun } from "./outcome.mjs";

const root = fileURLToPath(new URL("../../..", import.meta.url));
const temp = mkdtempSync(join(tmpdir(), "console-s425-"));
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

let browser, preview, page;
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
    { do: "expect-user", contains: "S425 console question" },
    { do: "sleep", ms: 500 },
    { do: "delta", text: "A live fragment" },
    { do: "sleep", ms: 1000 },
    { do: "ask", tool: "Edit", input: { file_path: "s425.txt", old_string: "before", new_string: "after" }, await: true },
    { do: "message", text: "S425 answer complete" },
    { do: "result" }, { do: "idle" },
  ] }));
  page = await browser.newPage();
  await page.goto(url);
  await page.locator("textarea[aria-label=Message]").fill("S425 console question");
  await page.locator(".wa-send:enabled").click();
  await until("live fragment before completion", async () =>
    await page.getByText("A live fragment", { exact: false }).count() &&
    await page.locator(".wa-status-word").textContent() !== "Idle"); // AGT-F-8, AGT-F-47
  await page.getByRole("button", { name: "Allow once" }).waitFor();
  assert(await page.getByRole("group", { name: "Changes to s425.txt" }).locator('[data-diff="add"]').count(), "AGT-F-14/15/49: ask shows the diff");
  assert.match(await page.locator(".wa-status-clock").textContent() ?? "", /denied in/, "AGT-F-42: ask shows time left");
  await page.getByRole("button", { name: "Allow once" }).click();
  await page.getByText("S425 answer complete", { exact: false }).waitFor();
  await until("completed turn", async () => await page.locator(".wa-status-word").textContent() === "Idle");
  await page.reload();
  await page.getByText("S425 answer complete", { exact: false }).waitFor();
  console.log("PASS AGT-J6 AGT-F-8 AGT-F-10 AGT-F-14 AGT-F-15 AGT-F-42 AGT-F-47 AGT-F-49 served console on Watane 0.2.0");
} catch (error) {
  const notRun = error instanceof NotRun;
  console.error(`${notRun ? "NOT RUN" : "FAIL"} test:host:console: ${error.stack ?? error}`);
  if (page) console.error(`Console page: ${await page.locator("body").innerText().catch(String)}`);
  const fakeLog = preview?.home && join(dirname(preview.home), "claude", "fake-claude.log");
  if (fakeLog && existsSync(fakeLog)) console.error(`Fake Claude: ${readFileSync(fakeLog, "utf8").slice(-3000)}`);
  if (preview?.log && existsSync(preview.log)) console.error(readFileSync(preview.log, "utf8").split("\n").slice(-35).join("\n"));
  process.exitCode = notRun ? 2 : 1;
} finally {
  await browser?.close();
  if (preview) { try { dev("serve", "--stop"); } catch { /* report the first failure */ } }
  rmSync(temp, { recursive: true, force: true });
}
