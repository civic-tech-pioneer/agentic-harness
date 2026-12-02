import { afterEach, expect, test } from "vitest";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
// @ts-expect-error The slow host test's plain Node helper has no TypeScript declaration.
import { storedRecordAfterUnlock } from "./stored_record.mjs";

const dirs: string[] = [];
afterEach(() => { for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true }); });

function reader(script: string) {
  const dir = mkdtempSync(join(tmpdir(), "s292-lock-"));
  dirs.push(dir);
  const bin = join(dir, "seed-state");
  writeFileSync(bin, `#!/bin/sh\n${script}\n`);
  chmodSync(bin, 0o755);
  return { dir, bin };
}

test("ac2 waits for the redb lock before reading the refused record", async () => {
  const { dir, bin } = reader(`count_file="$2/count"\nif [ ! -e "$count_file" ]; then touch "$count_file"; echo 'seed-state: open: Database already open. Cannot acquire lock.' >&2; exit 1; fi\necho '{"turn":{"state":"idle"}}'`);
  await expect(storedRecordAfterUnlock(bin, dir, "s1", 1000)).resolves.toEqual({ turn: { state: "idle" } });
});

test("ac2 a lock held through the deadline has its own error", async () => {
  const { dir, bin } = reader("echo 'seed-state: open: Database already open. Cannot acquire lock.' >&2; exit 1");
  await expect(storedRecordAfterUnlock(bin, dir, "s1", 60)).rejects.toThrow(/state DB lock still held after 60 ms/);
});

test("ac2 a missing record fails immediately", async () => {
  const { dir, bin } = reader("exit 3");
  await expect(storedRecordAfterUnlock(bin, dir, "s1", 1000)).rejects.toThrow(/no stored record of s1/);
});
