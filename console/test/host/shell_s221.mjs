// Slow (S221): Alice's shell profile on `watane-dev serve` with dev's fake `claude` and fake
// profile answers (watane `4b9a31ca`, S220 merged, or later: `claude-code-shell.start` and the shell grant's
// `--settings=`). She saves a profile with Bash, WebFetch and WebSearch in the manager, allows it
// to the console, and starts a session on it: the provider starts it through the shell grant (the
// host's `--settings=` holds the sandbox and one `WebFetch(domain:)` allow per domain), and a
// `Bash` turn streams into the console as a tool row. A start the host refuses (a folder whose path
// holds a sandbox glob character) shows its cause under the composer. Exit 2: a prerequisite is
// missing. By hand, outside the gate: `npm run test:host:shell` in console/.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../slow-kit.mjs";
import { NotRun } from "./outcome.mjs";

const consoleDir = fileURLToPath(new URL("../..", import.meta.url));
const root = join(consoleDir, "..");
const temp = mkdtempSync(join(tmpdir(), "shell-s221-"));
const agent = join(temp, "agent");
const env = { ...process.env, WATANE_HOME: join(temp, "home"), WATANE_DEV_CACHE: join(temp, "cache") };
const SHELL = JSON.stringify({
  backend: "claude", tools: ["Read", "Bash", "WebFetch", "WebSearch"],
  sandbox: { enabled: true, network: { allowedDomains: ["docs.rs", "Example.com"] } },
});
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

let browser, preview, started = false, con, claudeDir;
try {
  for (const bin of ["watane-dev", "cargo"]) {
    if (spawnSync(bin, ["--version"]).error?.code === "ENOENT") throw new NotRun(`${bin} is missing from PATH`);
  }
  browser = await launch().catch((e) => { throw new NotRun(`Chromium cannot start: ${e.message.split("\n")[0]}`); });
  const vendor = join(process.env.HOME ?? "", ".cache", "watane-dev", "vendor");
  if (!env.WATANE_DEV_VENDOR && existsSync(vendor)) env.WATANE_DEV_VENDOR = vendor;
  stage(join(root, "kernel", "wasm"), agent);
  run("cargo", ["build", "--release", "--target", "wasm32-wasip2", "-p", "agent-mod"], join(root, "kernel"));
  const { target_directory } = JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version", "1"], join(root, "kernel")));
  cpSync(join(target_directory, "wasm32-wasip2", "release", "agent_mod.wasm"), join(agent, "logic.wasm"));
  run("npm", ["run", "build"], consoleDir);
  rmSync(join(agent, "ui"), { recursive: true, force: true });
  cpSync(join(root, "ui"), join(agent, "ui"), { recursive: true });
  // a copy: `add` refreshes the provider's staged host world (wit/deps) to the host it runs on
  stage(join(root, "provider"), join(temp, "provider"));
  dev(agent, "add", join(temp, "provider"));

  preview = dev(agent, "serve", "--profile-manager-answer", "allow", "--profile-change-answer", "allow", "--profile-access-answer", "allow");
  started = true;
  const page = preview.pages.find((p) => p.slug === "agent" || p.local === "agent")?.url;
  assert.ok(page, `serve gave no page for the kernel: ${JSON.stringify(preview.pages)}`);
  claudeDir = join(dirname(preview.home), "claude");
  const fake = join(claudeDir, "fake-claude.json");
  if (!existsSync(fake)) throw new NotRun("the preview could not find fake-claude");
  // watane S220 starts a shell session only on Claude Code 2.1.330 or later; dev's fake says 2.1.295 unless told
  writeFileSync(fake, JSON.stringify({ version: "2.1.330", steps: [
    { do: "expect-user", contains: "list" },
    { do: "message", text: "Listing.", tool_use: [{ id: "tu1", name: "Bash", input: { command: "ls", description: "List files" } }] },
    // a tool result without a UUID session_id is no Claude Code line to the kernel (S221 r2 P2.1)
    { do: "raw", line: JSON.stringify({ type: "user", session_id: "5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b11", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "tu1", content: "Cargo.toml\nsrc" }] } }) },
    { do: "message", text: "Two entries." },
    { do: "result" }, { do: "idle" },
  ] }));

  // The console registers as a client; she saves the shell profile in the manager and allows it to the console.
  con = await browser.newPage({ viewport: { width: 1200, height: 900 } });
  await con.goto(page);
  await con.waitForFunction(() => window.watane);
  const call = (fn, args) => con.evaluate(([fn, args]) => window.watane.call(fn, args), [fn, args]);
  await call("sessions.profiles", null);
  const manager = await browser.newPage({ viewport: { width: 1100, height: 1400 } });
  await manager.goto(new URL("manager/index.html", page).href);
  await manager.getByRole("button", { name: "Open" }).click();
  await manager.getByRole("heading", { name: "Stored profiles" }).waitFor({ timeout: 15_000 });
  const refresh = () => manager.getByRole("button", { name: "Refresh" }).click();
  // Outcome 2: a shell profile the host would refuse is refused before any question.
  const put = (name, text) => manager.evaluate(([name, text]) => window.watane.call("manage.put-profile", { name, profile: text }), [name, text]);
  for (const bad of [
    { backend: "claude", tools: ["Bash"] },
    { backend: "claude", tools: ["Bash"], sandbox: { enabled: true, allowUnsandboxedCommands: true } },
    { backend: "claude", tools: ["Bash"], sandbox: { enabled: true, excludedCommands: ["git"] } },
    { backend: "claude", tools: ["Bash"], sandbox: { enabled: true, network: { allowedDomains: ["*.example.com"] } } },
  ]) {
    const r = await put("bad", JSON.stringify(bad));
    assert.ok(r?.err?.refused, `refused before any question: ${JSON.stringify(bad)} -> ${JSON.stringify(r)}`);
  }
  console.log("PASS S221 2: shell profiles the host would refuse are refused before any question");
  const saved = await put("shell", SHELL);
  assert.ok(saved && "ok" in saved, `put-profile shell: ${JSON.stringify(saved)}`);
  const card = manager.locator('[data-client="page"]');
  await until("the console's card and the stored profile", async () => {
    await refresh();
    return (await card.count()) === 1 && (await manager.locator('li[data-profile="shell"]').count()) === 1;
  });
  await card.getByRole("combobox").selectOption("shell");
  await card.getByRole("button", { name: "Allow" }).click();
  await until("shell allowed to the console", async () => ((await call("sessions.profiles", null)) ?? []).some((p) => p.name === "shell"));

  await con.reload();
  await con.waitForFunction(() => window.watane);
  const pick = () => con.getByRole("radio", { name: /shell/ }).check();
  // Outcome 4: a start the host refuses shows its cause under the composer, the text kept.
  const glob = join(temp, "work[1]");
  mkdirSync(glob);
  await con.getByRole("radio", { name: /shell/ }).waitFor({ timeout: 15_000 });
  await pick();
  const folder = con.getByLabel("Folder path");
  await folder.fill(glob);
  await con.getByRole("textbox").last().fill("list again");
  await con.getByRole("button", { name: "Start session" }).click();
  await con.getByRole("alert").filter({ hasText: "sandbox glob character" }).waitFor({ timeout: 15_000 });
  assert.equal(await con.getByRole("textbox").last().inputValue(), "list again");
  console.log("PASS S221 4: a start the host refuses shows its cause, the message kept");
  // Outcome 1 and 4: the session starts through the shell grant and its Bash turn streams as a tool row.
  await con.reload();
  await con.waitForFunction(() => window.watane);
  await con.getByRole("radio", { name: /shell/ }).waitFor({ timeout: 15_000 });
  await pick();
  await con.getByLabel("Folder path").fill("");
  await con.getByRole("textbox").last().fill("list the files");
  await con.getByRole("button", { name: "Start session" }).click();
  const said = await Promise.race([
    con.getByText("Two entries.").waitFor({ timeout: 20_000 }).then(() => ""),
    con.getByRole("alert").filter({ hasText: "input: not-yours" }).waitFor({ timeout: 20_000 }).then(() => "not-yours"),
  ]);
  // The provider says the first input before it hands the stream off, in the same call (TECHNICAL 10
  // "Unchecked"); a host that answers that `say` `not-yours` for a shell stream breaks every shell start
  // (the question to watane S220 in S221's PR).
  assert.equal(said, "", "the host refused the first say on a shell stream started in the same call (not-yours): see S221's question to watane S220");
  // S221-3 AC2 (r2 F2.1): the completed Bash row, which has no ask, shows its command.
  await con.locator("section.wa-tool code.wa-tool-arg").filter({ hasText: /^ls$/ }).first().waitFor({ timeout: 5_000 });
  const log = readFileSync(join(claudeDir, "fake-claude.log"), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
  const args = log.filter((l) => l.args).at(-1)?.args ?? [];
  const settings = JSON.parse(args.find((a) => a.startsWith("--settings="))?.slice("--settings=".length) ?? "{}");
  // AGT-F-22 partial: launch settings check tools and sandbox; workspace confinement is unchecked here.
  assert.ok(args.includes("--tools=Read,Bash,WebFetch,WebSearch"), `tools: ${args.join(" ")}`);
  assert.equal(settings.sandbox?.enabled, true, JSON.stringify(settings));
  assert.deepEqual(settings.sandbox?.network?.allowedDomains, ["docs.rs", "example.com"], JSON.stringify(settings.sandbox));
  const allows = settings.permissions?.allow ?? [];
  for (const d of ["docs.rs", "example.com"]) assert.ok(allows.includes(`WebFetch(domain:${d})`), JSON.stringify(allows));
  assert.ok(!allows.includes("WebFetch"), "no bare WebFetch allow");
  console.log("PASS S221 1, 4: the shell profile starts through the shell grant (sandbox, WebFetch domain allows) and its Bash turn streams");

} catch (e) {
  const notRun = e instanceof NotRun;
  console.error(`${notRun ? "NOT RUN" : "FAIL"} test:host:shell: ${e.stack ?? e}`);
  if (con) console.error(`the console shows: ${(await con.locator("body").innerText().catch(() => "")).slice(0, 2000)}`);
  const fakeLog = claudeDir && join(claudeDir, "fake-claude.log");
  if (fakeLog && existsSync(fakeLog)) console.error(readFileSync(fakeLog, "utf8").split("\n").filter((l) => !l.includes('"env"')).slice(-12).join("\n"));
  if (preview?.log && existsSync(preview.log)) console.error(readFileSync(preview.log, "utf8").split("\n").slice(-30).join("\n"));
  process.exitCode = notRun ? 2 : 1;
} finally {
  await browser?.close();
  if (started) {
    try { dev(agent, "serve", "--stop"); } catch (e) { console.error(e.message); process.exitCode ||= 1; }
  }
  rmSync(temp, { recursive: true, force: true });
}
