// The shape and the status words must start on the same line at phone width.
import assert from "node:assert/strict";
import { buildOnce, launch, serveUi } from "./slow-kit.mjs";

// The status separator as a sighted user gets it: the `::before` must have the dot as content, be
// rendered (`display` not `none`) and be visible (`visibility: visible`). Reading `content` alone
// passes a `::before` hidden either way (#204 P2.2).
async function separatorOf(page) {
  return page.evaluate(() => {
    const style = getComputedStyle(document.querySelector(".wa-status-live .wa-status-subject"), "::before");
    return { content: style.content, display: style.display, visibility: style.visibility };
  });
}
function assertSeparatorShown(separator, width) {
  assert.match(separator.content, /·/, `at ${width}px sighted users should see the status separator: ${JSON.stringify(separator)}`);
  assert.notEqual(separator.display, "none", `at ${width}px the status separator should be rendered: ${JSON.stringify(separator)}`);
  assert.equal(separator.visibility, "visible", `at ${width}px the status separator should be visible: ${JSON.stringify(separator)}`);
}

function fixture() {
  let receive;
  window.watane = {
    on(handler) { receive = handler; return () => {}; },
    async call(fn) {
      if (fn === "sessions.list") return { ok: [{ id: "s1", title: "Notes", backend: "claude", profile: "scratch" }] };
      if (fn === "sessions.attach" || fn === "owner-reader.attach") {
        const events = [
          { type: "synced", through: 0 },
          { type: "turn", state: { state: "running", since: Date.now(),
            activity: { kind: "consent", what: "workspace:/home/alice/notes/2026/meeting-notes" } } },
        ];
        receive({ type: "stream", stream: "st1", items: events.map((watane, i) => ({
          seq: i + 1, body: JSON.stringify({ _meta: { watane } }),
        })) });
        return { ok: "st1" };
      }
      return { ok: null };
    },
  };
}

buildOnce();
const { url, close } = await serveUi(`(${fixture.toString()})()`);
const browser = await launch();
try {
  for (const width of [390, 1280]) {
    const page = await browser.newPage({ viewport: { width, height: 800 } });
    await page.goto(url);
    const shape = page.getByRole("img", { name: "Waiting for you" });
    await shape.waitFor();
    await page.evaluate(() => document.fonts.ready);
    const live = page.locator(".wa-status-live");
    const announcement = await live.ariaSnapshot();
    assert.ok(announcement.includes("Waiting for your answer in watane") && announcement.includes("asking you whether this session may use /home/alice/notes/2026/meeting-notes"),
      `at ${width}px the word and folder should be announced together: ${announcement}`);
    assert.ok(!announcement.includes("·"), `at ${width}px the decorative dot should not be announced: ${announcement}`);
    const { word, subject } = await shape.evaluate((node) => {
      const live = node.parentElement.querySelector(".wa-status-live");
      const rects = (sel) => { const r = document.createRange(); r.selectNodeContents(live.querySelector(sel)); return [...r.getClientRects()].map((x) => x.toJSON()); };
      return { word: rects(".wa-status-word"), subject: rects(".wa-status-subject") };
    });
    assertSeparatorShown(await separatorOf(page), width);
    // The check must fail on a separator hidden either way: hide it, see the check refuse, unhide.
    for (const hide of ["display: none", "visibility: hidden"]) {
      const sheet = await page.addStyleTag({ content: `.wa-status-live .wa-status-subject::before { ${hide} !important; }` });
      const hidden = await separatorOf(page);
      assert.throws(() => assertSeparatorShown(hidden, width), assert.AssertionError,
        `at ${width}px a separator hidden by ${hide} should fail the check: ${JSON.stringify(hidden)}`);
      await sheet.evaluate((node) => node.remove());
    }
    assertSeparatorShown(await separatorOf(page), width);
    const last = word.at(-1), first = subject[0];
    assert.ok(Math.abs(first.top - last.top) < 1 && first.left >= last.right,
      `at ${width}px the subject should continue the word's line`);
    if (width === 390) assert.ok(subject.length > 1, "at 390px the subject should wrap");
    if (subject.length > 1) assert.ok(Math.abs(subject[1].left - word[0].left) < 1,
      `at ${width}px the subject's next line should start under the word`);
    const { diamond, words } = await shape.evaluate((node) => {
      const word = node.parentElement.querySelector(".wa-status-word");
      const range = document.createRange();
      range.selectNodeContents(word);
      return { diamond: node.getBoundingClientRect().toJSON(), words: range.getClientRects()[0].toJSON() };
    });
    assert.ok(diamond.right <= words.left && diamond.top < words.bottom && diamond.bottom > words.top,
      `at ${width}px the consent diamond should sit beside the first line: ${JSON.stringify({ diamond, words })}`);
    await page.close();
  }
} finally {
  await browser.close();
  await close();
}
