// TECHNICAL 17, S39. Slow: only the desktop app can prove release consent,
// launcher wiring, the selected Claude binary, and persistence across app exits.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { once } from "node:events";
import { access, copyFile, cp, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve, sep } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { conformance, input, ok } from "./c5_conformance.mjs";

const bin = process.env.WATANE_BIN_DIR;
// Like the other host tests, a missing prerequisite is exit 2, "not run" (S39 P1.2); CI fails on it as on any non-zero exit.
const notRun = (why) => { console.log(`NOT RUN test:installed: ${why}`); process.exit(2); };
if (!bin) notRun("set WATANE_BIN_DIR to the Watane build directory with watane-app, watane-dev and fake-claude");
const missing = [];
for (const name of ["watane-app", "watane-dev", "fake-claude"]) await access(resolve(bin, name)).catch(() => missing.push(name));
if (missing.length) notRun(`${missing.join(", ")} not in WATANE_BIN_DIR (${bin})`);
const root = fileURLToPath(new URL("../../../", import.meta.url));
const work = await mkdtemp(join(tmpdir(), "s39-installed-"));
// watane-dev's own cache lives in `work`, so its default crate allowlist ($WATANE_DEV_CACHE/vendor) is empty there;
// point it at the allowlist CI vendors into ~/.cache/watane-dev/vendor, as the other host legs do.
const devEnv = { ...process.env, WATANE_DEV_CACHE: join(work, "dev-cache") };
const vendor = join(process.env.HOME ?? "", ".cache", "watane-dev", "vendor");
if (!devEnv.WATANE_DEV_VENDOR && existsSync(vendor)) devEnv.WATANE_DEV_VENDOR = vendor;
const publisherHome = join(work, "publisher");
const aliceHome = join(work, "alice");
const site = join(publisherHome, "dist", "site");

async function until(description, probe, timeout = 30_000) {
  const deadline = Date.now() + timeout;
  do {
    const result = await probe();
    if (result) return result;
    await delay(100);
  } while (Date.now() < deadline);
  throw new Error(`Timed out waiting for ${description}`);
}

function startApp(home) {
  // Keep the mod window mapped so WebKit schedules its animation frames.
  const child = spawn(resolve(bin, "watane-app"), ["--home", home, "--port", "0"], {
    env: { ...process.env, WATANE_DRIVER_SCREEN: "background" },
    stdio: ["pipe", "pipe", "inherit"],
  });
  const replies = new Map();
  let sequence = 0;
  const lines = createInterface({ input: child.stdout });
  const ready = once(lines, "line").then(([line]) => {
    const event = JSON.parse(line);
    assert.equal(event.event, "ready", line);
  });
  lines.on("line", (line) => {
    const message = JSON.parse(line);
    replies.get(message.id)?.(message);
  });
  const done = once(child, "exit");
  function request(op, fields = {}, timeout = 35_000) {
    const id = ++sequence;
    return new Promise((complete, reject) => {
      const timer = setTimeout(() => {
        replies.delete(id);
        reject(new Error(`App driver did not answer ${op}`));
      }, timeout);
      replies.set(id, ({ ok, err }) => {
        clearTimeout(timer);
        replies.delete(id);
        if (err) reject(new Error(err));
        else complete(ok);
      });
      child.stdin.write(JSON.stringify({ id, op, ...fields }) + "\n");
    });
  }
  return {
    ready,
    request,
    async eval(label, js, timeout) {
      const result = await request("eval", { label, js }, timeout);
      return result === "" ? null : JSON.parse(result);
    },
    wait: (label) => request("wait", { label, timeoutMs: 0 }),
    async quit() {
      child.stdin.end(JSON.stringify({ op: "quit" }) + "\n");
      const [code] = await done;
      assert.equal(code, 0);
    },
    kill: () => child.kill(),
  };
}

const server = createServer(async (req, res) => {
  try {
    const path = resolve(site, "." + new URL(req.url, "http://localhost").pathname);
    if (!path.startsWith(site + sep)) throw new Error("Outside site");
    const bytes = await readFile(path);
    res.writeHead(200, { "content-type": "application/octet-stream" }).end(bytes);
  } catch {
    res.writeHead(404).end();
  }
});

const main = "main";
const consolePage = "mod-agent";
const consent = "consent";

async function approve(app) {
  await until("consent to render", () => app.eval(consent, "document.body.dataset.ready === 'true'"));
  // This driver test exercises the consent contents and the commit. Watane's
  // own foreground tests exercise the focus gate.
  await app.eval(consent, "document.querySelector('#approve').disabled = false; document.querySelector('#approve').click(); null");
  await until("consent to close", async () => !await app.wait(consent));
}

// The `installed-agent` flake, 'Timed out waiting for Claude Code settings' just after AC1 (S40 at 890caad and 10ed0a3,
// S127 at ebeb2a3, all on 2026-11-25): a race in this test, not in the console. The launcher refresh renders both tiles
// before the install action finishes; its completion then routes the manager to #mods, after this test had already asked
// for Settings, so the chooser never showed. The wait for #mods and the installed notice above (S128) removes the race:
// every red run here predates it, and no run since has failed at this step (to S139, 26 Nov; one S138 run failed
// earlier, while publishing). What is left is a bound that measures (S139): one 30 s budget for the menu request and the
// probe together, a probe that reads each element with `?.` so an element not yet in the page is a retry (not a throw),
// and the elapsed time and the last route and chooser state on both pass and fail, so a new failure says where Settings
// stopped.
async function openClaudeSettings(app) {
  const started = performance.now();
  const timeout = 30_000;
  const remaining = () => Math.max(0, Math.ceil(timeout - (performance.now() - started)));
  const elapsed = () => Math.round(performance.now() - started);
  let lastState = null;
  const diagnostic = () => `Claude Code Settings after ${elapsed()} ms, last manager state ${JSON.stringify(lastState)}`;
  try {
    await app.request("menu", { item: "settings" }, remaining());
    while (remaining() > 0) {
      lastState = await app.eval(main, `(() => {
        const settings = document.querySelector('#settings');
        const chooser = document.querySelector('#claude-choose');
        return {
          route: location.hash,
          settingsHidden: settings?.hidden ?? null,
          chooserHidden: chooser?.hidden ?? null,
          chooserDisabled: chooser?.disabled ?? null,
        };
      })()`, remaining());
      if (lastState?.route === "#settings" && lastState.settingsHidden === false &&
          lastState.chooserHidden === false && lastState.chooserDisabled === false) {
        console.log(`AC1 ${diagnostic()}`);
        return;
      }
      await delay(Math.min(100, remaining()));
    }
    throw new Error(`Timed out waiting for usable Settings (${timeout} ms budget)`);
  } catch (error) {
    throw new Error(`FAIL AC1 ${diagnostic()} (${error.message})`, { cause: error });
  }
}

async function publish(app, channel) {
  const child = spawn(join(root, "factory", "publish-test-mods.sh"), [publisherHome, channel], {
    env: { ...devEnv, PATH: resolve(bin) + ":" + process.env.PATH },
    stdio: ["ignore", "pipe", "inherit"],
  });
  let link = "";
  child.stdout.setEncoding("utf8").on("data", (chunk) => { link += chunk; });
  const closed = once(child, "close");
  let finished = false;
  void closed.then(() => { finished = true; });
  try {
    for (const slug of ["claude-code", "agent"]) {
      await until(`publish consent for ${slug}`, () => {
        assert(!finished, `Publishing exited before the ${slug} consent`);
        return app.wait(consent);
      }, 600_000);
      await until("publish consent to render", () => app.eval(consent, "document.body.dataset.ready === 'true'"));
      const body = await app.eval(consent, "document.body.textContent");
      assert.match(body, /Sign a release/i);
      assert(body.includes(slug), body);
      await approve(app);
    }
    const [code] = await closed;
    assert.equal(code, 0);
    assert.equal(link.trim(), channel + "#agent");
    return link.trim();
  } finally {
    if (!finished) child.kill();
  }
}

async function openConsole(app) {
  await until("agent launcher tile", () => app.eval(main, "!!document.querySelector('[data-tile=agent]')"));
  await app.eval(main, "document.querySelector('[data-tile=agent]').click(); document.querySelector('[data-local=agent] .open').click(); null");
  await until("agent console window", () => app.wait(consolePage));
}

async function send(app, message) {
  await until("message composer", () => app.eval(consolePage, "!!document.querySelector('textarea[aria-label=Message]:enabled')"));
  await app.eval(consolePage, `(() => {
    const field = document.querySelector('textarea[aria-label=Message]');
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(field, ${JSON.stringify(message)});
    field.dispatchEvent(new Event('input', { bubbles: true }));
    return null;
  })()`);
  await until("Send to become available", () => app.eval(consolePage, "!!document.querySelector('.wa-send:enabled')"));
  await app.eval(consolePage, "document.querySelector('.wa-send').click(); null");
}

const includes = (app, text) => app.eval(consolePage, `document.body.textContent.includes(${JSON.stringify(text)})`);
const idle = (app) => app.eval(consolePage, "document.querySelector('.wa-status-word')?.textContent === 'Idle'");
let publisher;
let alice;
try {
  await Promise.all([mkdir(publisherHome), mkdir(aliceHome)]);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const url = `http://127.0.0.1:${server.address().port}/`;
  publisher = startApp(publisherHome);
  await publisher.ready;
  await publisher.eval(main, `window.__site = null;
    window.__TAURI_INTERNALS__.invoke('site_set_url', {url: ${JSON.stringify(url)}})
      .then(value => { window.__site = value; }, error => { window.__site = {error}; });
    null`);
  const status = await until("publisher site configuration", () => publisher.eval(main, "window.__site"));
  assert(!status.error, JSON.stringify(status.error));
  assert(status.site?.link, JSON.stringify(status));
  const link = await publish(publisher, status.site.link);
  const key = link.match(/^watane:([^@]+)@/)?.[1];
  // A2 outcome 3 (C5 against the installed releases) runs only when INSTALLED_C5=1, as
  // factory/c5-installed-mac.sh sets it: a nightly best-effort check on a Mac, not required CI.
  const runC5 = process.env.INSTALLED_C5 === "1";
  const c5client = join(work, "c5client");
  if (runC5) {
    // Prepare the tool-less C5 caller against the signed kernel dependency. The
    // app host, not a dev preview, will install and run it below.
    await cp(join(root, "console/test/host/c5client"), c5client, {
      recursive: true, filter: (path) => !path.split("/").some((part) => ["target", "logic.wasm", "node_modules"].includes(part)),
    });
    const dev = (...args) => JSON.parse(execFileSync(resolve(bin, "watane-dev"), [...args, "--json", "--dir", c5client], {
      env: { ...devEnv, PATH: resolve(bin) + ":" + process.env.PATH }, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], timeout: 900_000,
    })).result;
    const added = dev("add", "--release", link, "--home", publisherHome);
    assert.equal(added.publisher, key, "C5 binds to the published kernel key");
    assert.equal(added.release, `${key}/agent@${added.version}`, "C5 binds to the signed kernel release");
    const built = dev("test");
    assert.equal(built.contract.failed, 0, "C5 client contract");
  }
  await publisher.quit();

  alice = startApp(aliceHome);
  await alice.ready;
  await until("fresh app manager to initialise", () => alice.eval(main, "document.body.dataset.ready === 'true'"));
  await alice.eval(main, `document.querySelector('#first-link').value = ${JSON.stringify(link)}; document.querySelector('#first-link-go').click(); null`);
  await until("install consent", async () => {
    const error = await alice.eval(main, "document.querySelector('#error').textContent");
    assert(!error, error);
    return alice.wait(consent);
  });
  await until("install consent to render", () => alice.eval(consent, "document.body.dataset.ready === 'true'"));
  // Each section's whole grant list, in order, and the publisher its Call is bound to (S39 P1.3): an extra grant, a
  // missing one, or a Call bound to another provider fails here. Watane's consent window shows each grant as a label
  // "Allow: <words>[ · new]" and the release as "<slug> <version> by <publisher> · signature verified — <release>".
  // The publisher check compares displayed labels: watane may shorten a fingerprint to ten characters, so two labels
  // that match do not prove the same full key. That proof is elsewhere: `publish-test-mods.sh` checks each release's
  // full link against the channel, and the provider pins the kernel's full identity (its `ac2_` test, before the build).
  const sections = await alice.eval(consent, `Array.from(document.querySelectorAll('main section'), s => ({
    name: s.querySelector('h2').textContent,
    release: Array.from(s.querySelectorAll(':scope > p'), p => p.textContent).find(t => t.includes(' · signature verified')) ?? null,
    grants: Array.from(s.querySelectorAll('label span'), g => g.textContent.replace(/^Allow: /, '').replace(/ · new$/, '')),
  }))`);
  assert.deepEqual(sections.map(({ name }) => name).sort(), ["Agentic harness", "Claude Code, unchecked"]);
  const section = (name) => sections.find((x) => x.name === name);
  const by = (slug) => section(slug === "agent" ? "Agentic harness" : "Claude Code, unchecked").release
    ?.match(new RegExp(`^${slug} 0\\.2\\.0 by (.+) · signature verified — `))?.[1];
  const providerPublisher = by("claude-code");
  assert(providerPublisher, JSON.stringify(sections));
  assert.equal(by("agent"), providerPublisher, JSON.stringify(sections));
  assert.deepEqual(section("Agentic harness").grants, [
    "Keep its own data on this device",
    "Send data to api.openai.com and receive from it; requests can carry your data there",
    `Call mods:claude-code/sessions@0.2.0 of claude-code by ${providerPublisher} · Call sessions of claude-code by ${providerPublisher}`,
  ], JSON.stringify(sections));
  assert.deepEqual(section("Claude Code, unchecked").grants, [
    "Can start Claude Code with your Claude account, to read and change files in folders you choose. Not checked by watane.",
    "Can start Claude Code with your stored Claude login and let it run programs in the workspace folders, inside Claude's sandbox. Shell reads stay in those folders, needed system files and Claude's own folders in ~/.claude. Programs and WebFetch reach only domains you allow, and WebFetch also asks claude.ai whether a domain is safe; those domains may lead to local network addresses. WebSearch runs on Anthropic's servers. Not checked by watane.",
  ], JSON.stringify(sections));
  await approve(alice);
  await until("both installed launcher tiles", () => alice.eval(main, "!!document.querySelector('[data-tile=agent]') && !!document.querySelector('[data-tile=claude-code]')"));
  // The launcher refresh can render the tiles before the install action finishes.
  // Its completion routes the manager to #mods and then shows this notice.
  await until("the install action to finish routing to Mods", () => alice.eval(main,
    "location.hash === '#mods' && !document.querySelector('#installed-note').hidden"));
  await alice.eval(main, "window.__c5mods = null; window.__TAURI_INTERNALS__.invoke('mods_list').then(mods => { window.__c5mods = mods; }); null");
  const signedMods = await until("signed installed mods", () => alice.eval(main, "window.__c5mods"));
  for (const slug of ["agent", "claude-code"]) {
    const installed = signedMods.find((mod) => mod.slug === slug);
    assert.match(installed?.release ?? "", new RegExp(`^${key}/${slug}@`), `${slug} runs under its signed publisher identity`);
  }

  const fake = join(work, "fake-claude");
  await copyFile(resolve(bin, "fake-claude"), fake);
  // The fake's default `fake-session` is not a UUID, so the kernel cannot resume it after
  // the installed host releases the first provider resource (TECHNICAL 4.1, 9.3).
  const fakeSession = "5b1f0a52-3c1e-4c53-9d0e-7a1d3f6c2b11";
  const longTurn = [
    { do: "expect-user", contains: "start the long turn" },
    // A generous finite cap keeps the fake alive for Stop even on a slow installed runner.
    { do: "long-turn", entries: 1200, "every-ms": 100 },
  ];
  await writeFile(join(work, "fake-claude.json"), JSON.stringify({ init: { session_id: fakeSession }, steps: [
    { do: "expect-user", contains: "hello from the installed console" },
    { do: "sleep", ms: 1500 },
    { do: "delta", text: "A live fragment" },
    // A reader may attach after the delta; the completed message makes the fragment durable before the ask.
    { do: "message", text: "A live fragment" },
    { do: "sleep", ms: 2000 },
    { do: "ask", tool: "Edit", input: { file_path: "s39.txt", old_string: "before", new_string: "after" }, await: true },
    { do: "message", text: "The tool answer arrived." },
    { do: "result" },
    { do: "idle" },
    ...longTurn,
  ] }));
  await openClaudeSettings(alice);
  await alice.request("pick", { paths: [fake] });
  await alice.eval(main, "document.querySelector('#claude-choose').click(); null");
  await until("Claude Code setting to show the selected binary", () => alice.eval(main, "document.querySelector('#claude-status').textContent === 'Claude Code 2.1.295'"));
  console.log("PASS AC1 one consent installs the agent and provider and Settings shows the selected Claude Code binary");
  // S480: run the installed owner-present journey explicitly and in installed-agent CI on Watane rc.10.
  if (process.env.INSTALLED_OWNER_PRESENCE === "1") {
    await alice.request("menu", { item: "mods" });
    await openConsole(alice);
    await until("scratch session composer", () => includes(alice, "A new scratch folder"));
    await send(alice, "hello from the installed console");
    try {
      await until("streamed delta before the finished reply", async () => await includes(alice, "A live fragment") && !await idle(alice));
    } catch (error) {
      const page = await alice.eval(consolePage, "document.body.innerText");
      const log = await readFile(join(work, "fake-claude.log"), "utf8").catch(() => "Fake Claude did not log a launch");
      throw new Error(`${error.message}\n${page}\n${log.slice(-3000)}`, { cause: error });
    }
    const allowOnce = "Array.from(document.querySelectorAll('button')).find(b => b.textContent.trim() === 'Allow once')";
    await until("tool ask", () => alice.eval(consolePage, `!!(${allowOnce})`));
    const askView = await alice.eval(consolePage, `({
      diff: !!document.querySelector('[role="group"][aria-label="Changes to s39.txt"] [data-diff="add"]'),
      timeLeft: document.querySelector('.wa-status')?.textContent?.includes('denied in') ?? false,
      input: document.body.textContent.includes('old_string') && document.body.textContent.includes('new_string'),
    })`);
    assert(askView.diff && askView.timeLeft && askView.input, `AGT-F-14/15/42/49: the ask shows its diff, input and time left: ${JSON.stringify(askView)}`);
    await alice.eval(consolePage, `(${allowOnce}).click(); null`);
    await until("reply after tool approval", async () => await includes(alice, "The tool answer arrived.") && await idle(alice));
    // The transcript windows old rows out of the DOM. Observe the first entry before it can scroll away.
    await alice.eval(consolePage, `window.__s480FirstEntrySeen = false;
      window.__s480FirstEntryObserver?.disconnect();
      window.__s480FirstEntryObserver = new MutationObserver(() => {
        if (document.body.textContent.includes("entry 1 ")) window.__s480FirstEntrySeen = true;
      });
      window.__s480FirstEntryObserver.observe(document.body, { childList: true, subtree: true, characterData: true }); null`);
    // A fake process started for a resumed turn reads its script anew. Keep the same-process
    // steps above too: either route must check the second input and emit the long turn.
    await writeFile(join(work, "fake-claude.json"), JSON.stringify({ init: { session_id: fakeSession }, steps: longTurn }));
    await send(alice, "start the long turn");
    try {
      await until("first part of the long turn", () => alice.eval(consolePage,
        'window.__s480FirstEntrySeen || document.body.textContent.includes("entry 1 ")'));
      await alice.eval(consolePage, "window.__s480FirstEntryObserver.disconnect(); null");
    } catch (error) {
      const page = await alice.eval(consolePage, "document.body.innerText").catch((e) => `page unavailable: ${e}`);
      const firstSeen = await alice.eval(consolePage, "window.__s480FirstEntrySeen").catch((e) => `observer unavailable: ${e}`);
      // The app driver evaluates JavaScript synchronously. Store the async calls' result for a later probe.
      await alice.eval(consolePage, `window.__s480diagnostic = null;
        (async () => {
          const call = (fn, args) => window.watane.call(fn, args).catch(e => ({ error: String(e) }));
          const listed = await call("sessions.list", { after: null, max: 64 });
          const sessions = Array.isArray(listed?.ok) ? listed.ok : Array.isArray(listed) ? listed : [];
          const session = sessions.find(s => s.title?.includes("hello from the installed console"))?.id ?? sessions[0]?.id;
          return { listed, session,
            read: session ? await call("sessions.read", { session, after: 0, before: null, max: 32 }) : null,
            queued: session ? await call("sessions.queued", { session }) : null };
        })().then(value => { window.__s480diagnostic = { value }; },
          e => { window.__s480diagnostic = { error: String(e) }; }); null`)
        .catch(() => {});
      const state = await until("diagnostic reads", () => alice.eval(consolePage, "window.__s480diagnostic"), 3000)
        .catch((e) => ({ error: String(e) }));
      const wire = await readFile(join(work, "fake-claude.log"), "utf8").catch(() => "");
      const log = wire.split("\n").flatMap((line) => { try { return [JSON.parse(line)]; } catch { return []; } });
      const fakeInput = log.flatMap(({ stdin }) => {
        if (!stdin) return [];
        try {
          const item = JSON.parse(stdin);
          return [{ type: item.type, user: item.type === "user" ? item.message?.content : undefined,
            control: item.request?.subtype, decision: item.response?.response?.behavior }];
        } catch { return [{ type: "unreadable stdin" }]; }
      }).slice(-16);
      throw new Error(`${error.message}\nFIRST ENTRY OBSERVED ${firstSeen}\nPAGE ${page}\nSTATE ${JSON.stringify(state)?.slice(-8000)}\nFAKE launches=${JSON.stringify(log.filter((row) => row.args).map((row) => row.args))} errors=${JSON.stringify(log.filter((row) => row.error).map((row) => row.error))} stdin=${JSON.stringify(fakeInput)}`, { cause: error });
    }
    const launches = (await readFile(join(work, "fake-claude.log"), "utf8")).trim().split("\n")
      .map(JSON.parse).filter(({ args }) => Array.isArray(args)).map(({ args }) => args);
    for (const args of launches.slice(1)) {
      assert(args.includes(`--resume=${fakeSession}`), `later Claude launch must resume the first session: ${JSON.stringify(args)}`);
    }
    // The page can show Idle before the live drive has sent Claude's interrupt. Check that
    // Stop was clicked during a running turn, then await the separate provider-side effect.
    const beforeStop = await alice.eval(consolePage, `(() => {
      const state = document.querySelector('.wa-status')?.dataset.state;
      const button = document.querySelector('.wa-stop');
      if (state !== 'running' || !button || button.disabled) return { state, clicked: false };
      button.click(); return { state, clicked: true };
    })()`);
    const fakeRows = async () => (await readFile(join(work, "fake-claude.log"), "utf8").catch(() => ""))
      .split("\n").flatMap((line) => { try { return [JSON.parse(line)]; } catch { return []; } });
    try {
      assert.deepEqual(beforeStop, { state: "running", clicked: true }, "Stop must be clicked during the long turn");
      await until("interrupted turn back at Idle", () => idle(alice));
      await until("Claude to receive Stop", async () => (await fakeRows()).some(({ stdin }) => {
        if (!stdin) return false;
        try { return JSON.parse(stdin).request?.subtype === "interrupt"; } catch { return false; }
      }));
      const received = (await fakeRows()).filter(({ stdin }) => stdin).map(({ stdin }) => JSON.parse(stdin));
      assert(received.some(({ request }) => request?.subtype === "interrupt"), "Claude must receive Stop");
      assert.equal(received.filter(({ response }) => response?.response?.behavior === "allow").length, 1,
        "AGT-F-15: Claude must receive exactly one tool approval");
    } catch (error) {
      const log = (await fakeRows()).filter(({ args, stdin, error }) => args || stdin || error);
      await alice.eval(consolePage, `window.__s480StopDiagnostic = null;
        (async () => {
          const call = (fn, args) => window.watane.call(fn, args).catch(e => ({ error: String(e) }));
          const listed = await call('sessions.list', { after: null, max: 64 });
          const session = listed?.ok?.[0]?.id;
          if (!session) return { listed };
          const first = await call('sessions.read', { session, after: 0, before: null, max: 1 });
          const last = first?.ok?.last ?? 0;
          return { session, last, tail: await call('sessions.read', { session, after: Math.max(0, last - 20), before: null, max: 20 }) };
        })().then(value => { window.__s480StopDiagnostic = { value }; },
          e => { window.__s480StopDiagnostic = { error: String(e) }; }); null`).catch(() => {});
      const session = await until("Stop diagnostic reads", () => alice.eval(consolePage, "window.__s480StopDiagnostic"), 3000)
        .catch((e) => ({ error: String(e) }));
      throw new Error(`${error.message}\nBEFORE STOP ${JSON.stringify(beforeStop)}\nFAKE LAUNCH AND FULL STDIN LOG ${JSON.stringify(log)}\nSESSION LAST ENTRIES ${JSON.stringify(session)}`, { cause: error });
    }

    await alice.quit();
    alice = startApp(aliceHome);
    await alice.ready;
    await openConsole(alice);
    await until("restored transcript after app restart", () => includes(alice, "The tool answer arrived."));
    assert(!await alice.eval(consolePage, "Array.from(document.querySelectorAll('button')).some(b => b.textContent.trim() === 'Allow once')"),
      "AGT-F-15/47: the answered ask stays closed after app restart");
    console.log("PASS AC2 launcher, live reply, tool ask, Stop, and transcript after restart");
  } else {
    console.log("SKIP AGT-J6 AGT-F-8 AGT-F-10 AGT-F-14 AGT-F-15 AGT-F-42 AGT-F-47 AGT-F-49: run test:installed:owner for the owner-present journey");
  }
  if (runC5) {
    // A2-AC5: C5 runs in the app host with both signed releases installed.
    await writeFile(join(work, "fake-claude.json"), JSON.stringify({ steps: [
      { do: "expect-user", contains: "item-1" }, { do: "message", text: "rated" }, { do: "result" }, { do: "idle" },
    ] }));
    await alice.eval(main, `window.__c5install = null; window.__TAURI_INTERNALS__.invoke('install_paths', {paths:[${JSON.stringify(c5client)}]})
      .then(ok => { window.__c5install = {ok}; }, err => { window.__c5install = {err:String(err)}; }); null`);
    await until("C5 client install consent", () => alice.wait(consent));
    await approve(alice);
    const c5installed = await until("C5 client installed", () => alice.eval(main, "window.__c5install"));
    assert.deepEqual(c5installed.ok?.installed, ["c5client"], JSON.stringify(c5installed));
    await alice.eval(main, "window.__TAURI_INTERNALS__.invoke('mod_open', {local:'c5client'}); null");
    await until("C5 client page", () => alice.wait("mod-c5client"));
    const c5page = { async evaluate(_fn, [fn, args]) {
      await alice.eval("mod-c5client", `window.__c5call = null; window.watane.call(${JSON.stringify(fn)}, ${JSON.stringify(args)})
        .then(value => { window.__c5call = {value}; }, error => { window.__c5call = {error:String(error)}; }); null`);
      const result = await until(`C5 ${fn}`, () => alice.eval("mod-c5client", "window.__c5call"));
      assert(!result.error, `${fn}: ${JSON.stringify(result)}`);
      return result.value;
    } };
    await until("C5 client bridge", () => alice.eval("mod-c5client", "!!window.watane"));
    await c5page.evaluate(null, ["api.profiles", {}]); // register this local caller
    await alice.eval(main, "window.__TAURI_INTERNALS__.invoke('mod_open', {local:'agent'}); null");
    await until("kernel manager page", () => alice.wait(consolePage));
    await alice.eval(consolePage, "location.assign(new URL('manager/index.html', location.href)); null");
    // Wait for the manager's own Open button: until the navigation lands, the console page (which has buttons and
    // window.watane too) still answers, and a click looked up there finds no Open and does nothing.
    const managerOpen = "Array.from(document.querySelectorAll('button')).find(b => b.textContent.trim() === 'Open')";
    await until("manager page loaded", () => alice.eval(consolePage,
      `location.pathname.endsWith('/manager/index.html') && !!window.watane && !!${managerOpen}`));
    await alice.eval(consolePage, `${managerOpen}.click(); null`);
    await until("manager pairing consent", () => alice.wait(consent));
    await approve(alice);
    await until("manager lease", () => alice.eval(consolePage, "!!document.querySelector('.wm-code')?.textContent?.trim()"));
    const manage = async (fn, args, label) => {
      await alice.eval(consolePage, `window.__c5manage = null; window.watane.call(${JSON.stringify(fn)}, ${JSON.stringify(args)})
        .then(ok => { window.__c5manage = {ok}; }, err => { window.__c5manage = {err:String(err)}; }); null`);
      await until(`${label} consent`, () => alice.wait(consent));
      await approve(alice);
      const result = await until(label, () => alice.eval(consolePage, "window.__c5manage"));
      assert(!result.err, `${label}: ${JSON.stringify(result)}`);
      ok(result.ok, label);
    };
    await manage("manage.put-profile", { name: "rater", profile: '{"backend":"claude","tools":[]}' }, "store rater");
    await manage("manage.allow", { client: "local/c5client", profile: "rater" }, "allow C5 client");
    await until("C5 profile visible", async () => (await c5page.evaluate(null, ["api.profiles", {}])).includes("rater"));
    await conformance(c5page, "installed releases");
    console.log("PASS A2-AC5 C5 on the installed releases");
  }
  await alice.quit();
} finally {
  publisher?.kill();
  alice?.kill();
  server.closeAllConnections();
  server.close();
  await rm(work, { recursive: true, force: true });
}
