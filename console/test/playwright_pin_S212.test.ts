// #204 P2.1: CI's installed-agent job and the cloud setup take Playwright from one exact pin,
// console/test/playwright-version, and name no version of their own.
import { describe, expect, it } from "vitest";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";

const repo = join(__dirname, "..", "..");
const read = (p: string) => readFileSync(join(repo, p), "utf8");
const pinnedVersion = read("console/test/playwright-version").trim();

describe("one Playwright pin", () => {
  it("is one exact version", () => {
    expect(read("console/test/playwright-version")).toMatch(/^\d+\.\d+\.\d+\n?$/);
  });
  for (const file of [".github/workflows/installed-agent.yml", "factory/cloud-setup.sh"]) {
    it(`${file} installs the pinned version and names none of its own`, () => {
      const text = read(file);
      expect(text).toContain("console/test/playwright-version");
      expect(text).toContain('"playwright@$playwright_version"');
      expect(text).not.toMatch(/playwright@\d/);
      expect(text).not.toMatch(/playwright_version=\d/);
    });
  }
});

// S212 r1 F1.1: the cloud setup installs the pin when the global Playwright is missing or another
// version, and leaves a matching one alone. Runs the hook on a fake project, npm and apt.
describe("cloud setup installs the pinned Playwright", () => {
  const run = (installed: string | null) => {
    const dir = mkdtempSync(join(tmpdir(), "s212-setup-"));
    try {
      const project = join(dir, "project");
      mkdirSync(join(project, "console", "test"), { recursive: true });
      writeFileSync(join(project, "console", "test", "playwright-version"), `${pinnedVersion}\n`);
      const groot = join(dir, "groot");
      mkdirSync(groot);
      if (installed !== null) {
        mkdirSync(join(groot, "playwright"));
        writeFileSync(
          join(groot, "playwright", "package.json"),
          JSON.stringify({ name: "playwright", version: installed }, null, 2),
        );
        writeFileSync(join(groot, "playwright", "cli.js"), "");
      }
      const home = join(dir, "home");
      mkdirSync(join(home, ".cache", "ms-playwright", "chromium-1"), { recursive: true });
      const bin = join(dir, "bin");
      mkdirSync(bin);
      const log = join(dir, "npm.log");
      const stub = (name: string, body: string) => {
        writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
        chmodSync(join(bin, name), 0o755);
      };
      stub("npm", `if [ "$1 $2" = "root -g" ]; then echo "${groot}"; else echo "$*" >>"${log}"; fi`);
      stub("dpkg-query", "printf 'install ok installed'");
      for (const name of ["apt-get", "gh", "sudo", "node"]) stub(name, "exit 0");
      execFileSync("sh", [join(repo, "factory", "cloud-setup.sh")], {
        env: {
          PATH: `${bin}:/usr/bin:/bin`,
          HOME: home,
          CLAUDE_CODE_REMOTE: "true",
          CLAUDE_PROJECT_DIR: project,
        },
      });
      let calls = "";
      try {
        calls = readFileSync(log, "utf8");
      } catch {
        calls = "";
      }
      return calls;
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  };
  it("installs the pin when none is installed", () => {
    expect(run(null)).toContain(`install -g --silent playwright@${pinnedVersion}`);
  });
  it("installs the pin over another version", () => {
    expect(run("0.0.0")).toContain(`install -g --silent playwright@${pinnedVersion}`);
  });
  it("leaves the pinned version alone", () => {
    expect(run(pinnedVersion)).toBe("");
  });
});
