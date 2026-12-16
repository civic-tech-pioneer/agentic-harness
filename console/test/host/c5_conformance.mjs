import assert from "node:assert/strict";

export const input = "item-1";
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export async function bounded(what, read, ms) {
  let timer;
  try {
    return await Promise.race([
      read(),
      new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(`timed out: ${what}`)), ms); }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}
async function until(what, read, ms = 20_000) {
  const end = Date.now() + ms; let last;
  while (Date.now() < end) {
    try { last = await bounded(what, read, Math.max(1, end - Date.now())); if (last) return last; } catch (error) { last = String(error); }
    await sleep(100);
  }
  throw new Error(`timed out: ${what} (last ${JSON.stringify(last)})`);
}
async function call(page, fn, args = {}) {
  const name = `${fn}${args.key ? ` key=${args.key}` : ""}${args.session ? ` session=${args.session}` : ""}`;
  return bounded(`C5 served call ${name}`, () => page.evaluate(([method, value]) => window.watane.call(method, value), [fn, args]), 30_000);
}
const api = (page, fn, args = {}) => call(page, `api.${fn}`, args);

export const ok = (result, what) => {
  assert.ok(result && Object.hasOwn(result, "ok"), `${what}: ${JSON.stringify(result)}`);
  return result.ok;
};
const errorKind = (result) => {
  assert.ok(result && Object.hasOwn(result, "err"), `typed refusal: ${JSON.stringify(result)}`);
  const error = result.err;
  const kind = typeof error === "string" ? error : Object.keys(error)[0];
  return kind.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
};
const roleCause = (result) => {
  assert.equal(errorKind(result), "unavailable");
  return result.err.unavailable ?? result.err.Unavailable;
};

// Watane's page transport may deliver stream items before the call returns its stream id.
async function capture(page) {
  await page.evaluate(() => {
    if (window.__c5streams) return;
    window.__c5streams = new Map();
    window.watane.on((message) => {
      if (message.type !== "stream" && message.type !== "stream-end") return;
      const items = window.__c5streams.get(message.stream) ?? [];
      if (message.type === "stream") {
        const event = JSON.parse(new TextDecoder().decode(new Uint8Array(message.value)));
        items.push(event);
      } else {
        items.push({ type: "stream-end" });
      }
      window.__c5streams.set(message.stream, items);
    });
  });
}
const streamItems = async (page, id) => {
  const items = await page.evaluate((stream) => window.__c5streams.get(stream) ?? [], id);
  return items.map((event) => {
    if (event.type === "stream-end") return event;
    assert.ok(event._meta?.watane && typeof event._meta.watane.type === "string",
      `C5 attach item lacks _meta.watane envelope: ${JSON.stringify(event)}`);
    return event._meta.watane;
  });
};
async function attached(page, fn, args) {
  const result = await call(page, fn, args);
  assert.equal(typeof result?.stream, "string", `${fn}: direct byte stream id`);
  return result.stream;
}

// AGT-F-58 and AGT-F-59: these assertions run unchanged against kernel and mock.
// The optional owner page is a second identity; another tab of client would be the same identity.
export async function conformance(client, label, ownerPage = null, sparePage = null, prepareCase = async () => {}) {
  console.log(`C5 ${label}: checking profile and first role turn`);
  if (ownerPage) assert.equal(await api(client, "identity"), "page", `${label}: page enters the fixture`);
  assert.ok((await api(client, "profiles")).includes("rater"), `${label}: profile visible`);
  assert.deepEqual(await api(client, "check", { profile: "rater", overlay: "{}" }), [], `${label}: profile checks`);
  const request = { key: "c5-role-1", profile: "rater", text: input };
  const answer = ok(await api(client, "role-turn", request), `${label}: awaited role turn`);
  assert.equal(answer.answer, "rated", `${label}: final text returned by awaited call`);
  assert.equal(typeof answer.session, "string", `${label}: session id`);
  assert.equal(answer.turn, 1, `${label}: first turn id`);
  assert.deepEqual(ok(await api(client, "role-turn", request), `${label}: repeated role turn`), answer, `${label}: key is idempotent`);
  console.log(`C5 ${label}: checking transcript and streams`);
  assert.deepEqual(ok(await api(client, "list"), `${label}: list`), [answer.session], `${label}: no second session`);

  const page = ok(await api(client, "read", { session: answer.session, after: 0, before: null, max: 256 }), `${label}: read`);
  const entries = page.entries.map((entry) => JSON.parse(entry));
  assert.equal(entries[0].kind, "message", `${label}: first entry is an input`);
  assert.equal(entries[0].body.role, "user", `${label}: input belongs to user`);
  assert.deepEqual(entries.filter((entry) => entry.kind === "message" && entry.body?.role === "user").map((entry) => entry.body.content), [[{ type: "text", text: input }]], `${label}: caller text reaches the transcript once`);
  assert.ok(entries.some((entry) => entry.kind === "message" && entry.body?.role === "agent" && entry.body.content.some((block) => block.text === "rated")), `${label}: completed answer stored`);
  assert.ok(entries.some((entry) => entry.kind === "turn" && entry.body?.stop?.kind === "completed"), `${label}: completed turn stored`);

  if (ownerPage) {
    await capture(client); await capture(ownerPage);
    // The first reader only verifies replay. Close it before the live reader below:
    // The snapshot closes before the next reader, keeping this replay assertion independent of live attachment.
    const first = await attached(client, "api.attach", { session: answer.session, after: 0, caps: '{"snapshot":true}' });
    const replay = await until(`${label}: replay then synced`, async () => {
      const items = await streamItems(client, first);
      return items.some((item) => item.type === "synced") ? items : null;
    });
    assert.deepEqual(replay.filter((item) => item.type === "entry").map((item) => item.entry.i), entries.map((entry) => entry.i), `${label}: replay exactly once`);
    assert.equal(replay.find((item) => item.type === "synced")?.through, entries.at(-1).i, `${label}: synced after replay`);
    await until(`${label}: replay snapshot closes`, async () =>
      (await streamItems(client, first)).some((item) => item.type === "stream-end"));

    const deniedRead = await call(ownerPage, "sessions.read", { session: answer.session, after: 0, before: null, max: 10 });
    assert.equal(errorKind(deniedRead), "not-owner", `${label}: another identity cannot read`);
    const deniedStream = await attached(ownerPage, "sessions.attach", { session: answer.session, after: 0, caps: "{}" });
    const deniedItems = await until(`${label}: attach refuses another identity`, async () => {
      const items = await streamItems(ownerPage, deniedStream);
      return items.some((item) => item.type === "error") ? items : null;
    });
    assert.equal(deniedItems[0].code, "not-owner", `${label}: attach refusal code`);

    const second = await attached(client, "api.attach", { session: answer.session, after: entries.at(-1).i, caps: "{}" });
    const synced = await until(`${label}: second attach synced`, async () => {
      const items = await streamItems(client, second);
      return items.some((item) => item.type === "synced") ? items : null;
    });
    assert.deepEqual(synced.filter((item) => item.type === "entry"), [], `${label}: no duplicate replay`);
    await prepareCase("item-2");
    ok(await api(client, "say", { session: answer.session, key: "c5-live-2", input: "item-2" }), `${label}: second input`);
    ok(await api(client, "drive", { session: answer.session }), `${label}: drive second turn`);
    const live = await until(`${label}: live idle turn`, async () => {
      const items = await streamItems(client, second);
      return items.some((item) => item.type === "entry" && item.entry.kind === "turn" && item.entry.body?.state === "idle") ? items : null;
    }).catch(async (error) => {
      const stored = await api(client, "read", { session: answer.session, after: entries.at(-1).i, before: null, max: 256 }).catch(String);
      throw new Error(`${error.message}; stream=${JSON.stringify(await streamItems(client, second))}; stored=${JSON.stringify(stored)}`);
    });
    const liveIndices = live.filter((item) => item.type === "entry").map((item) => item.entry.i);
    assert.deepEqual(liveIndices, [...new Set(liveIndices)], `${label}: live indices never duplicate`);
    assert.ok(liveIndices.every((index) => index > entries.at(-1).i), `${label}: live follows synced`);

    const notAllowed = await call(ownerPage, "sessions.role-turn", { key: "c5-other", profile: "rater", text: input });
    assert.equal(errorKind(notAllowed), "not-allowed", `${label}: another identity is not allowed`);
    const tooLarge = await api(client, "role-turn", { key: "c5-large", profile: "rater", text: "x".repeat(262145) });
    assert.equal(errorKind(tooLarge), "refused", `${label}: oversize input is refused`);

    for (const [subject, expected] of [["item-failed", "failed"], ["item-unreadable", "unreadable"], ["item-outage", "unavailable"]]) {
      console.log(`C5 ${label}: checking ${subject}`);
      const runs = subject === "item-failed" && label === "kernel" ? Number(process.env.C5_FAILED_RUNS ?? 1) : 1;
      assert.ok(Number.isInteger(runs) && runs >= 1 && runs <= 20, "C5_FAILED_RUNS must be 1..20");
      for (let run = 1; run <= runs; run++) {
        const key = run === 1 ? `c5-${subject}` : `c5-${subject}-${run}`;
        console.log(`C5 ${label}: ${subject} run ${run}/${runs} key=${key}`);
        await prepareCase(subject);
        const result = await api(client, "role-turn", { key, profile: "rater", text: subject });
        assert.equal(errorKind(result), expected, `${label}: ${subject} run ${run}/${runs} key=${key} has a typed failure: ${JSON.stringify(result)}`);
      }
    }

    if (sparePage) {
      console.log(`C5 ${label}: checking dropped caller`);
      await prepareCase("item-cancel");
      if (label === "mock") {
        const beforeDelete = ok(await api(client, "list"), `${label}: list before held delete`);
        await sparePage.evaluate(() => { window.__c5deleted = window.watane.call("api.role-turn", { key: "c5-delete-held", profile: "rater", text: "item-cancel" }); });
        const deletedId = await until(`${label}: held role session before delete`, async () => {
          const ids = ok(await api(client, "list"), `${label}: list held`);
          return ids.find((id) => !beforeDelete.includes(id));
        });
        ok(await api(client, "delete", { session: deletedId }), `${label}: delete held session`);
        const original = await bounded(`${label}: deleted held caller result`, () => sparePage.evaluate(() => window.__c5deleted), 10_000);
        assert.equal(errorKind(original), "failed", `${label}: original held caller sees deletion`);
        assert.match(original.err.failed ?? original.err.Failed, /^deleted: /, `${label}: original caller sees stored deletion cause`);
        const repeatDelete = await api(client, "role-turn", { key: "c5-delete-held", profile: "rater", text: "item-cancel" });
        assert.deepEqual(repeatDelete, original, `${label}: deleted held key replays identical failure`);
        assert.deepEqual(ok(await api(client, "list"), `${label}: list after held replay`), beforeDelete, `${label}: replay starts no session`);
      }
      const before = ok(await api(client, "list"), `${label}: list before cancellation`);
      await sparePage.evaluate(() => { window.__c5pending = window.watane.call("api.role-turn", { key: "c5-cancel", profile: "rater", text: "item-cancel" }); });
      const pendingId = await until(`${label}: pending role session`, async () => {
        const ids = ok(await api(client, "list"), `${label}: list pending`);
        return ids.find((id) => !before.includes(id));
      });
      await sparePage.close();
      const interrupted = await until(`${label}: dropped call stops turn`, async () => {
        const p = ok(await api(client, "read", { session: pendingId, after: 0, before: null, max: 256 }), `${label}: read cancelled`);
        return p.entries.map((entry) => JSON.parse(entry)).find((entry) => entry.kind === "turn" && entry.body?.state === "idle" && entry.body?.stop?.kind === "interrupted");
      }).catch(async (error) => {
        const stored = await api(client, "read", { session: pendingId, after: 0, before: null, max: 256 }).catch(String);
        throw new Error(`${error.message}; stored=${JSON.stringify(stored)}`);
      });
      assert.ok(interrupted, `${label}: dropped caller recorded interruption`);
      const repeat = await api(client, "role-turn", { key: "c5-cancel", profile: "rater", text: "item-cancel" });
      assert.equal(errorKind(repeat), "failed", `${label}: cancelled key replays failure`);
    }
  }

  // ac4_role_turn (AGT-F-58): the stored-session cap has one stable leading
  // code on both linked providers. This served check is slow because only
  // Watane proves the code crosses the async client/mod boundary unchanged.
  if (["kernel", "mock"].includes(label)) {
    await prepareCase("item-outage");
    const outage = await api(client, "role-turn", { key: "c5-cap-other", profile: "rater", text: "item-outage" });
    assert.ok(!roleCause(outage).startsWith("session-limit:"), `${label}: backend outage has no session-limit code`);
    const ids = ok(await api(client, "list"), `${label}: count stored sessions`);
    const filled = [];
    for (let n = ids.length; n < 64; n++) {
      const session = ok(await api(client, "start", {
        key: `c5-cap-fill-${n}`, profile: "rater", overlay: "{}",
        input: label === "mock" ? input : JSON.stringify([{ type: "text", text: input }]),
      }), `${label}: fill stored session ${n + 1}`);
      filled.push(session);
    }
    const capped = await api(client, "role-turn", { key: "c5-cap-refused", profile: "rater", text: input });
    assert.match(roleCause(capped), /^session-limit: /, `${label}: ac4_role_turn owner cap code`);
    ok(await api(client, "delete", { session: filled.pop() }), `${label}: free stored session slot`);
    const replacement = ok(await api(client, "start", {
      key: "c5-cap-replacement", profile: "rater", overlay: "{}",
      input: label === "mock" ? input : JSON.stringify([{ type: "text", text: input }]),
    }), `${label}: deleted session frees cap`);
    filled.push(replacement);
    for (const session of filled) ok(await api(client, "delete", { session }), `${label}: clear cap fixture`);
  }
  ok(await api(client, "delete", { session: answer.session }), `${label}: delete`);
  assert.ok(!ok(await api(client, "list"), `${label}: list after delete`).includes(answer.session), `${label}: deleted`);
  console.log(`PASS C5 ${label}: awaited role turn, idempotency, transcript, ownership, direct attach, live delivery`);
}
