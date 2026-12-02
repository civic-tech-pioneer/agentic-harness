// S287 (#231): the mock page's install and clear feedback, run in a vm with a fake DOM.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const source = readFileSync(new URL("./page.js", import.meta.url), "utf8");

function load(answer, fields = { profile: "r", subject: "s", answer: "[]" }) {
  const listeners = {};
  const el = (id) => ({ textContent: "", addEventListener: (type, f) => { listeners[`${id}:${type}`] = f; } });
  const nodes = { status: el("status"), install: el("install"), clear: el("clear") };
  const calls = [];
  class FormData {
    constructor() { this.map = new Map(Object.entries(fields)); }
    get(k) { return this.map.get(k) ?? null; }
    has(k) { return this.map.has(k); }
  }
  const window = { watane: { call: async (fn, args) => { calls.push(JSON.parse(JSON.stringify([fn, args]))); return answer(fn, args); } } };
  vm.runInNewContext(source, { window, FormData, document: { getElementById: (id) => nodes[id] } });
  return {
    calls,
    status: () => nodes.status.textContent,
    submit: () => listeners["install:submit"]({ preventDefault() {} }),
    clear: () => listeners["clear:click"](),
  };
}

test("install ok names the role and subject", async () => {
  const page = load(() => ({ ok: null }));
  await page.submit();
  assert.deepEqual(page.calls, [["script.install", { profile: "r", subject: "s", answer: "[]", failed: false }]]);
  assert.equal(page.status(), "Installed role r for subject s");
});

test("install with failed ticked says the turn fails", async () => {
  const page = load(() => ({ ok: null }), { profile: "r", subject: "s", answer: "[]", failed: "on" });
  await page.submit();
  assert.equal(page.calls[0][1].failed, true);
  assert.equal(page.status(), "Installed role r for subject s (the turn fails)");
});

test("install error shows its message, not JSON", async () => {
  const page = load(() => ({ err: "role must not be empty" }));
  await page.submit();
  assert.equal(page.status(), "Install failed: role must not be empty");
});

test("a non-string error shows as JSON", async () => {
  const page = load(() => ({ err: { code: 7 } }));
  await page.submit();
  assert.equal(page.status(), 'Install failed: {"code":7}');
});

test("a thrown install error shows its message", async () => {
  const page = load(() => { throw new Error("host gone"); });
  await page.submit();
  assert.equal(page.status(), "Install failed: host gone");
});

test("clear ok and clear error", async () => {
  const ok = load(() => ({ ok: null }));
  await ok.clear();
  assert.deepEqual(ok.calls, [["script.clear", {}]]);
  assert.equal(ok.status(), "Cleared installed scripts and sessions");
  const err = load(() => ({ err: "only the mock page clears scripts" }));
  await err.clear();
  assert.equal(err.status(), "Clear failed: only the mock page clears scripts");
  const thrown = load(() => { throw new Error("host gone"); });
  await thrown.clear();
  assert.equal(thrown.status(), "Clear failed: host gone");
});
