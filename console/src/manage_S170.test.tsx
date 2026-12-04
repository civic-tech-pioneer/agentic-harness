// TECHNICAL 18.1, case 86 (first clause): the console links to the profile manager and calls no `manage` function.
import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { Sidebar } from "./Sidebar";
import { storyInfo } from "../fake/page";

const FNS = ["open", "close", "profiles", "profile", "put-profile", "delete-profile", "clients", "forget", "allow", "withdraw", "offers", "offer-text", "adopt"];
const walk = (d: string): string[] => readdirSync(d).flatMap((n) => (statSync(join(d, n)).isDirectory() ? walk(join(d, n)) : [join(d, n)]));

describe("S170-3: the console and the manager", () => {
  it("ac1_the_sidebar_links_to_the_manager_document", () => {
    render(<Sidebar info={storyInfo} turn="idle" needs={false} sessions={[]} />);
    const a = screen.getByRole("link", { name: "Profiles" });
    expect(a.getAttribute("href")).toBe("manager/index.html");
  });
  it("ac2_no_file_of_console_src_names_a_manage_function", () => {
    // The needle is built from parts, so this file is scanned too and names no call itself (S170 r1 P1.2).
    const prefix = ["manage", "."].join("");
    const quoted = new RegExp(`["'\`]${prefix.replace(".", "\\.")}`);
    const hits: string[] = [];
    for (const f of walk(__dirname)) {
      const text = readFileSync(f, "utf8");
      for (const fn of FNS) if (text.includes(prefix + fn)) hits.push(`${f}: ${prefix}${fn}`);
      if (quoted.test(text)) hits.push(`${f}: a quoted ${prefix} call name`);
    }
    // AGT-F-45
    expect(hits).toEqual([]);
  });
});
