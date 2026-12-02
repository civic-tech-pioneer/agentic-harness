// S261: light and dark screenshots of each view of the mod (console: session, new session, needs-you; the manager; the checked
// provider's page), for the PR's compare with Drift (TECHNICAL 18.4). Not a test: `node test/screens_S261.mjs [out dir]`
// (default factory/runs/S261/screens). It fails if a page requests anything from another origin.
import { mkdirSync } from "node:fs";
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { buildOnce, launch, serveUi } from "./slow-kit.mjs";

const out = process.argv[2] ?? fileURLToPath(new URL("../../factory/runs/S261/screens", import.meta.url));
mkdirSync(out, { recursive: true });

/** A page-side fake `window.watane` for the console: `sessions` lists `list`; an attach replays `events`. */
function consoleFake({ list, events, profiles, refusals }) {
  const listeners = new Set();
  let seq = 0;
  window.watane = {
    on(listener) { listeners.add(listener); return () => listeners.delete(listener); },
    async call(fn) {
      if (fn === "sessions.list") return { ok: list };
      if (fn === "sessions.profiles") return { ok: profiles };
      if (fn === "sessions.check") return { ok: refusals };
      if (fn === "sessions.attach") {
        const items = events.map((w) => ({ seq: ++seq, body: JSON.stringify(w.sessionUpdate ? w : { _meta: { watane: w } }) }));
        setTimeout(() => { for (const l of listeners) l({ type: "stream", stream: "st1", items }); }, 0);
        return { ok: "st1" };
      }
      return { ok: null };
    },
  };
}

/** The manager's fake: a lease is granted at once, with two profiles, an offer and a client. */
function managerFake() {
  const sp = (name, extra = {}) => ({ name, digest: "a3f1".repeat(16), rev: 2, bytes: 412, offer: null, stale: false, gone: false, ...extra });
  const replies = {
    "manage.open": { ok: "K7P2QM" },
    "manage.profiles": { ok: [sp("notes"), sp("reviewer", { offer: "careful-review", stale: true })] },
    "manage.offers": { ok: [{ name: "careful-review", description: "Reads every diff before it edits", digest: "b9c2".repeat(16), bytes: 380, "adopted-as": ["reviewer"] }] },
    "manage.clients": { ok: [{ identity: "reading-list", allowed: [{ profile: "notes", digest: "a3f1".repeat(16), standing: "current" }], asking: [] }] },
  };
  window.watane = { on() {}, async call(fn) { return replies[fn] ?? { ok: [] }; } };
}

/** The checked provider's fake: its settings. */
function providerFake() {
  window.watane = { on(l) { setTimeout(() => l({ type: "changed" }), 0); }, async call(fn) { return fn === "settings.get" ? { origin: "https://api.typesafe.ai", "unsafe-at": 0.7, "safe-at": 0.2 } : { ok: null }; } };
}

const now = Date.now();
const entry = (i, kind, body) => ({ type: "entry", entry: { v: 1, i, kind, at: now, body } });
const user = (i, text) => entry(i, "message", { role: "user", content: [{ type: "text", text }] });
const agent = (i, text) => entry(i, "message", { role: "agent", content: [{ type: "text", text }] });
const session = { id: "s1", title: "Tidy the reading notes", backend: "claude", profile: "notes", workspace: "~/notes" };
const diff = { type: "diff", path: "reading-list.md", oldText: "# Reading\n- Dune\n- Solaris\n", newText: "# Reading\n- Dune (Herbert)\n- Solaris (Lem)\n- The Dispossessed (Le Guin)\n" };
const done = (id, title, kind, content = []) => ({ sessionUpdate: "tool_call", toolCallId: id, title, kind, status: "completed", content, locations: [] });
const editCall = (id, path) => ({ toolCallId: id, title: `Edit ${path}`, kind: "edit", status: "pending", content: [diff], locations: [{ path }] });

const views = {
  session: {
    list: [session], profiles: [], refusals: [],
    events: [
      user(1, "Find my notes about books and tidy them into one list"),
      done("t1", "Read notes/books.md", "read"), done("t2", "Search “book”", "search"),
      agent(2, "I found two lists. Here is the plan:\n\n```sh\ncat notes/books.md notes/to-read.md | sort -u\n```\n\nI will merge them and keep your comments."),
      done("t3", "Edit reading-list.md", "edit", [diff]),
      { sessionUpdate: "plan", entries: [{ content: "Read both lists", status: "completed", priority: "medium" }, { content: "Merge them", status: "in_progress", priority: "medium" }, { content: "Sort by author", status: "pending", priority: "medium" }] },
      { type: "synced", through: 2 }, { type: "turn", state: { state: "running", since: now - 12_000 } },
    ],
  },
  "new-session": {
    list: [], profiles: [{ name: "scratch", backend: "claude" }, { name: "notes", backend: "claude", model: "claude-sonnet" }, { name: "chat", backend: "openai" }], refusals: [],
    events: [],
  },
  "needs-you": {
    list: [session], profiles: [], refusals: [],
    events: [
      user(1, "Add the authors to my reading list"),
      agent(2, "I will add the authors next to each title."),
      entry(3, "ask", { id: "a1", kind: "ask", toolCallId: "t9", input: { file_path: "reading-list.md" }, "expires-at": now + 600_000, toolCall: editCall("t9", "reading-list.md") }),
      { type: "synced", through: 3 }, { type: "turn", state: { state: "waiting", since: now - 4_000 } },
    ],
  },
};

/** Serves `dir` with `fake` as /watane.js (the provider's page lives in its own mod's ui/). */
async function serveDir(dir, fake) {
  const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2" };
  const server = createServer(async (req, res) => {
    const p = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
    if (p === "/watane.js") return void res.writeHead(200, { "content-type": "text/javascript" }).end(fake);
    try {
      const f = p.endsWith("/") ? p + "index.html" : p;
      res.writeHead(200, { "content-type": types[extname(f)] ?? "application/octet-stream" }).end(await readFile(join(dir, f)));
    } catch { res.writeHead(404).end(); }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { url: `http://127.0.0.1:${server.address().port}/`, close: () => new Promise((r) => server.close(() => r())) };
}

buildOnce();
const browser = await launch();
const outside = [];
async function shoot(name, url, ready) {
  for (const scheme of ["light", "dark"]) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2, colorScheme: scheme, reducedMotion: "reduce" });
    const origin = new URL(url).origin;
    page.on("request", (r) => { if (!r.url().startsWith(origin) && !r.url().startsWith("data:")) outside.push(`${name}: ${r.url()}`); });
    await page.goto(url);
    await ready(page);
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(300);
    await page.screenshot({ path: join(out, `${name}-${scheme}.png`) });
    await page.close();
  }
}
try {
  for (const [name, v] of Object.entries(views)) {
    const { url, close } = await serveUi(`(${consoleFake.toString()})(${JSON.stringify(v)})`);
    await shoot(name, url, (p) => p.locator(".wa-composer").waitFor());
    await close();
  }
  {
    const { url, close } = await serveUi(`(${managerFake.toString()})()`);
    await shoot("manager", url + "manager/", async (p) => { await p.getByRole("button", { name: "Open" }).click(); await p.getByText("Stored profiles").waitFor(); });
    await close();
  }
  {
    const dir = fileURLToPath(new URL("../../provider-checked/ui/", import.meta.url));
    const { url, close } = await serveDir(dir, `(${providerFake.toString()})()`);
    await shoot("checked-provider", url, (p) => p.locator("#origin").getByText("https://api.typesafe.ai").waitFor());
    await close();
  }
} finally {
  await browser.close();
}
if (outside.length) { console.error(`requests to another origin:\n${outside.join("\n")}`); process.exit(1); }
console.log(`screens in ${out}`);
