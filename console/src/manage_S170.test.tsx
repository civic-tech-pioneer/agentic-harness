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
    const hits: string[] = [];
    for (const f of walk(__dirname)) {
      if (f.endsWith("manage_S170.test.tsx")) continue; // this test names them to look for them
      const text = readFileSync(f, "utf8");
      for (const fn of FNS) if (text.includes(`manage.${fn}`)) hits.push(`${f}: manage.${fn}`);
      if (/["'`]manage\./.test(text)) hits.push(`${f}: a "manage." call name`);
    }
    expect(hits).toEqual([]);
  });
});
