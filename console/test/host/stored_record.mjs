// Test-only reader of the host's private redb state. The preview PID can exit while the
// database lock is still held; wait for the read itself to succeed.
import { readFileSync, readlinkSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const lockError = /Database already open\. Cannot acquire lock\./;
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function holders(db) {
  let pids;
  try { pids = readdirSync("/proc").filter((x) => /^\d+$/.test(x)); }
  catch { return []; } // by-hand runs on hosts without /proc still wait on the lock
  const found = new Set();
  for (const pid of pids) {
    try {
      const name = readFileSync(`/proc/${pid}/comm`, "utf8").trim();
      const tids = readdirSync(`/proc/${pid}/task`).filter((x) => /^\d+$/.test(x));
      for (const tid of tids) {
        try {
          for (const fd of readdirSync(`/proc/${pid}/task/${tid}/fd`)) {
            try {
              if (readlinkSync(`/proc/${pid}/task/${tid}/fd/${fd}`) === db) found.add(`${pid} (${name})`);
            } catch { /* a descriptor can close during the scan */ }
          }
        } catch { /* a thread can exit during the scan */ }
      }
    } catch { /* a process can exit while /proc is scanned, or be inaccessible */ }
  }
  return [...found];
}

export async function storedRecordAfterUnlock(seedBin, homeDir, id, deadlineMs = 15_000) {
  const db = join(homeDir, "state", "state.redb");
  const deadline = Date.now() + deadlineMs;
  let observed = "";
  for (;;) {
    const r = spawnSync(seedBin, ["--get", homeDir, "local/agent", `session/${id}`], { encoding: "utf8" });
    if (r.status === 0) return JSON.parse(r.stdout);
    const detail = r.stderr || `exit ${r.status}`;
    if (!lockError.test(detail)) throw new Error(`no stored record of ${id} in ${homeDir}: ${detail}`);
    if (!observed) {
      observed = holders(db).join(", ") || "no visible holder";
      console.log(`state DB lock after preview pid exited: ${observed}`);
    }
    if (Date.now() >= deadline) throw new Error(`state DB lock still held after ${deadlineMs} ms for ${db}; first holders: ${observed}; current holders: ${holders(db).join(", ") || "none visible"}`);
    await pause(Math.min(50, deadline - Date.now()));
  }
}
