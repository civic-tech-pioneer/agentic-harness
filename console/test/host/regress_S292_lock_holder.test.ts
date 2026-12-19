import { afterEach, expect, test } from "vitest";
import { spawn } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
// @ts-expect-error The slow host test's plain Node helper has no TypeScript declaration.
import { storedRecordAfterUnlock } from "./stored_record.mjs";
const dirs: string[] = [];
afterEach(() => { for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true }); });
const holder = `import ctypes, fcntl, sys, threading, time
f = open(sys.argv[1], "a+"); fcntl.flock(f, fcntl.LOCK_EX)
threading.Thread(target=lambda: time.sleep(2)).start()
print("locked", flush=True)
ctypes.CDLL(None).pthread_exit(None)
`;
test("regress_S292_lock_holder: the diagnostic names the exited host whose own thread still holds the lock", async () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "s292-holder-"))); dirs.push(dir);
  mkdirSync(join(dir, "state"));
  const db = join(dir, "state", "state.redb");
  writeFileSync(join(dir, "holder.py"), holder);
  const child = spawn("python3", [join(dir, "holder.py"), db], { stdio: ["ignore", "pipe", "inherit"] });
  await new Promise<void>((resolve) => child.stdout.once("data", () => resolve()));
  await expect.poll(() => readFileSync(`/proc/${child.pid}/stat`, "utf8").split(" ")[2]).toBe("Z");
  const bin = join(dir, "seed-state");
  writeFileSync(bin, "#!/bin/sh\necho 'seed-state: open: Database already open. Cannot acquire lock.' >&2; exit 1\n");
  chmodSync(bin, 0o755);
  const exited = new Promise((resolve) => child.once("exit", resolve));
  try {
    await expect(storedRecordAfterUnlock(bin, dir, "s1", 100)).rejects.toThrow(new RegExp(`first holders: ${child.pid} `));
  } finally {
    // The holder's thread would hold on for 2 s; end it once the diagnostic is read (#250).
    child.kill("SIGKILL");
    await exited;
  }
});
