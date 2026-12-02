// Slow: jsdom computes no layout, so this builds ui/, serves it, and measures it in Chromium at two widths.
// Playwright is not a dependency: it is resolved from the machine's global install (NODE_PATH).
import assert from "node:assert/strict";
import { buildOnce, serveUi, launch } from "./slow-kit.mjs";

buildOnce();
const { url, close } = await serveUi();

const browser = await launch();
try {
  for (const [width, height] of [[1280, 800], [700, 800]]) {
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on("pageerror", (e) => errors.push(String(e)));
    await page.goto(url);
    await page.getByRole("button", { name: "Needs you (1)" }).waitFor();
    const m = await page.evaluate(() => {
      const box = (s) => { const e = document.querySelector(s); return e ? { w: e.getBoundingClientRect().width, display: getComputedStyle(e).display } : null; };
      const d = document.documentElement;
      return { sidebar: box(".wa-sidebar"), column: box(".wa-column"), scrollW: d.scrollWidth, clientW: d.clientWidth, bodyScrollW: document.body.scrollWidth };
    });
    assert.deepEqual(errors, [], `page errors at ${width}`);
    if (width === 1280) {
      assert.equal(m.sidebar.w, 260, "sidebar is 260 px wide at 1280");
      assert.ok(m.column.w <= 780, `transcript column at most 780 px, got ${m.column.w}`);
    } else {
      assert.equal(m.sidebar.display, "none", "sidebar is not displayed at 700");
    }
    assert.ok(m.scrollW <= m.clientW && m.bodyScrollW <= m.clientW, `no horizontal scroll at ${width}: ${JSON.stringify(m)}`);
    console.log(`ok ${width} x ${height}`, JSON.stringify(m));
    await page.close();
  }
  // S9-fix6: after Needs you, the asking card's header and its ask bar are both inside the transcript area.
  for (const [width, height] of [[1440, 900], [1280, 800], [760, 900]]) {
    const page = await browser.newPage({ viewport: { width, height } });
    await page.goto(url);
    await page.getByRole("button", { name: "Needs you (1)" }).click();
    await page.waitForTimeout(800);
    const m = await page.evaluate(() => {
      const area = document.querySelector(".wa-scroll").getBoundingClientRect();
      const card = document.querySelector('[data-asking="true"]');
      const inside = (s) => { const b = card.querySelector(s).getBoundingClientRect(); return b.top >= area.top - 0.5 && b.bottom <= area.bottom + 0.5; };
      return { head: inside(".wa-tool-head"), bar: inside(".wa-askbar") };
    });
    assert.deepEqual(m, { head: true, bar: true }, `asking card header and ask bar in view at ${width}x${height}`);
    console.log(`ok needs you ${width} x ${height}`);
    await page.close();
  }
  // S261 r1 F1.1: every control of the new-session view is at least 32 px high in the built styles (a radio counts by its card,
  // the label it sits in), in light and dark; the folder path field was 26.75 px.
  const fake = `window.watane = { on() { return () => {}; }, async call(fn) { return { ok: fn === "sessions.profiles" ? [{ name: "scratch", backend: "claude" }, { name: "chat", backend: "openai" }] : [] }; } };`;
  const ns = await serveUi(fake);
  try {
    for (const colorScheme of ["light", "dark"]) {
      const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, colorScheme });
      await page.goto(ns.url);
      await page.locator(".wa-folder-path input").waitFor();
      await page.locator(".wa-pcard").first().waitFor();
      const short = await page.evaluate(() => [...document.querySelectorAll("button, input, select, textarea, [role=button]")]
        .filter((e) => e.getClientRects().length)
        .map((e) => { const t = e.type === "radio" || e.type === "checkbox" ? e.closest("label") ?? e : e; return { c: `${e.tagName.toLowerCase()}.${e.className}[${e.type ?? ""}]`, h: t.getBoundingClientRect().height }; })
        .filter((x) => x.h < 32));
      const folder = await page.evaluate(() => document.querySelector(".wa-folder-path input").getBoundingClientRect().height);
      assert.ok(folder >= 32, `folder path field at least 32 px high in ${colorScheme}, got ${folder}`);
      assert.deepEqual(short, [], `controls under 32 px high in ${colorScheme}`);
      console.log(`ok new session controls >= 32 px in ${colorScheme} (folder field ${folder})`);
      await page.close();
    }
  } finally { await ns.close(); }
} finally {
  await browser.close();
  await close();
}
