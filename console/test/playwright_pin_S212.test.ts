// #204 P2.1: CI's installed-agent job and the cloud setup take Playwright from one exact pin,
// console/test/playwright-version, and name no version of their own.
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const repo = join(__dirname, "..", "..");
const read = (p: string) => readFileSync(join(repo, p), "utf8");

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
