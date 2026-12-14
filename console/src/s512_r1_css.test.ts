import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";
const rule = (css: string, sel: string) => css.match(new RegExp(`${sel.replace(".", "\\.")}\\s*\\{([^}]*)\\}`))?.[1] ?? "";
it("regress_S512_sidebar_failed_glyph_is_a_triangle_like_the_status_line", () => {
  const failed = rule(readFileSync(join(process.cwd(), "src/theme.css"), "utf8"), ".g-failed");
  expect(failed).not.toMatch(/rotate\(45deg\)/);
  expect(failed).toMatch(/clip-path:\s*polygon\(50% 0, 100% 100%, 0 100%\)/);
});

it("s512_f1_4_disabled_message_field_looks_inactive", () => {
  const disabled = rule(readFileSync(join(process.cwd(), "src/theme.css"), "utf8"), ".wa-composer textarea:disabled");
  expect(disabled).toMatch(/background:\s*var\(--off-bg\)/);
  expect(disabled).toMatch(/cursor:\s*not-allowed/);
});
