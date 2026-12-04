// S261 (TECHNICAL 18.4): every page of the mod is in Drift, watane's house style. One copy of watane's sheet and fonts per mod,
// served from its own ui/; one palette (each page token an alias of Drift's); Drift's contrast floors (watane dev/tests/it/drift.rs,
// F-LOOK-2) over the token pairs the pages use, in light and dark; no colour of a page's own; reduced motion and transparency.
import { describe, expect, it } from "vitest";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const repo = join(__dirname, "../..");
const read = (p: string) => readFileSync(join(repo, p), "utf8");
const sha = (p: string) => createHash("sha256").update(readFileSync(join(repo, p))).digest("hex");

/** watane cb28f194166cd9c9ada3a6c1ce77a019fbd729b0 (main, the merge of watane#322): dev/template/ui/drift.css and fonts/. */
const DRIFT: Record<string, string> = {
  "drift.css": "6b35e3a802453ed6d38fd7630850ad175a62d17b83fda98eb41f5fd22c0920bd",
  "fonts/Geist-OFL.txt": "1781d2806a07d91c4edf4740b88449fab7d0eadad53f7c351b94cd4d4eb8c00f",
  "fonts/Geist.woff2": "9b6f5ff45b278c744b5f379a2c4ecbaf858a842b8eaf82ac8d21b699ca16c608",
  "fonts/SpaceMono-Bold.woff2": "af7cf6d2b897ec453acdcdacde4e9bcc8410718af5914de865b453e09f10eebc",
  "fonts/SpaceMono-OFL.txt": "8e4ee42b2553e1e01504e61cb0d46d148cd8c9e5eacaa3622a7df2d4f2955b9f",
  "fonts/SpaceMono-Regular.woff2": "e0c8e616bda27642f4c3cebaecff6525d901e73afc8a227cbbb0f2af4810f300",
};
const walk = (d: string): string[] => readdirSync(d).flatMap((n) => (statSync(join(d, n)).isDirectory() ? walk(join(d, n)) : [join(d, n)]));

type RGB = [number, number, number];
type Theme = Map<string, string>;
const CSS = read("console/public/drift.css");

/** The `--name: value` declarations of the `{ ... }` block after `marker`, as drift.rs reads them. */
function block(css: string, marker: string): Theme {
  const at = css.indexOf(marker);
  if (at < 0) throw new Error(`no ${marker}`);
  const start = at + marker.length;
  const body = css.slice(start, css.indexOf("}", start));
  const t: Theme = new Map();
  for (const decl of body.split(";")) {
    const m = /^\s*--([\w-]+)\s*:\s*([\s\S]+?)\s*$/.exec(decl);
    if (m) t.set(m[1], m[2]);
  }
  return t;
}
const LIGHT = block(CSS, ":root {");
const DARK = new Map([...LIGHT, ...block(CSS, "@media (prefers-color-scheme: dark) {\n  :root {")]);

/** A page's own custom properties: every `--name: value` of the rules whose selector is in `scopes`. */
function aliases(css: string, scopes: string[]): Theme {
  const t: Theme = new Map();
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const m of text.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!scopes.includes(m[1].trim())) continue;
    for (const d of m[2].split(";")) {
      const x = /^\s*--([\w-]+)\s*:\s*([\s\S]+?)\s*$/.exec(d);
      if (x) t.set(x[1], x[2]);
    }
  }
  return t;
}

const hex = (h: string): RGB => [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as RGB;
/** A token's colour: a Drift hex, `var(--x)`, or `color-mix(in srgb, var(--a) N%, var(--b))` (sRGB, as the browser mixes it). */
function colour(theme: Theme, name: string, seen: string[] = []): RGB {
  if (seen.includes(name)) throw new Error(`alias loop at --${name}`);
  const v = theme.get(name);
  if (v === undefined) throw new Error(`no --${name}`);
  let m = /^#([0-9A-Fa-f]{6})$/.exec(v);
  if (m) return hex(m[1]);
  m = /^var\(--([\w-]+)\)$/.exec(v);
  if (m) return colour(theme, m[1], [...seen, name]);
  m = /^color-mix\(in srgb, var\(--([\w-]+)\) (\d+(?:\.\d+)?)%, var\(--([\w-]+)\)\)$/.exec(v);
  if (m) {
    const a = colour(theme, m[1], [...seen, name]), b = colour(theme, m[3], [...seen, name]), p = Number(m[2]) / 100;
    return a.map((x, i) => x * p + b[i] * (1 - p)) as RGB;
  }
  throw new Error(`--${name}: ${v} is not a Drift colour or an alias of one`);
}
const lum = (c: RGB) => {
  const lin = (v: number) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
};
const ratio = (a: RGB, b: RGB) => { const [x, y] = [lum(a), lum(b)]; return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };

/** Each pair a page draws: [foreground, background, floor]. Text 4.5:1; control edges, focus rings and state shapes 3:1. */
type Pair = [string, string, number];
const text = (fgs: string[], bgs: string[]): Pair[] => fgs.flatMap((f) => bgs.map((b): Pair => [f, b, 4.5]));
const edge = (fgs: string[], bgs: string[]): Pair[] => fgs.flatMap((f) => bgs.map((b): Pair => [f, b, 3]));
/** Text straight on the manager's ground: the aurora's brightest colours stand for it (the blurred ground is never stronger).
 * The console and the checked provider's page draw no aurora (their text sits on the bare ground): their ground is --bg. */
const AURORA = ["aur-1", "aur-2", "aur-3"];

const PAGES: { name: string; sheets: [string, string[]][]; pairs: Pair[] }[] = [
  {
    name: "console",
    sheets: [["console/src/theme.css", [":root"]], ["console/kit/styles/kit.css", [".wa-transcript"]]],
    pairs: [
      ...text(["ink", "muted"], ["bg", "panel", "off-bg", "amber-bg", "wa-code", "wa-add", "wa-del"]),
      ...text(["muted"], ["wa-off-bg"]),
      ...text(["accent"], ["bg", "panel"]),
      ...text(["accent-ink"], ["accent"]),
      ...text(["danger"], ["bg", "panel", "wa-bad-bg", "wa-del", "amber-bg"]),
      ...text(["ok"], ["panel", "bg"]), ...text(["wa-ok"], ["wa-ok-bg", "wa-add"]),
      ...text(["amber"], ["amber-bg", "panel"]), ...text(["warn"], ["warn-bg", "panel"]),
      // the session avatars: a letter in --surface on each of Sidebar.tsx's COLORS
      ...text(["surface"], ["ok", "muted", "accent", "warn", "ink"]),
      ...edge(["line-strong"], ["bg", "panel", "surface-2"]),
      ...edge(["accent"], ["bg", "panel", "off-bg", "amber-bg"]),
      ...edge(["warn", "muted", "danger"], ["bg", "panel"]),
    ],
  },
  {
    name: "manager",
    sheets: [["manager/src/style.css", [":root"]]],
    pairs: [
      ...text(["ink", "muted"], ["bg", "panel", "off-bg", ...AURORA]),
      ...text(["danger"], ["off-bg"]), ...text(["warn"], ["warn-bg"]), ...text(["accent-ink"], ["accent"]),
      ...edge(["line-strong", "accent"], ["bg", "panel"]),
    ],
  },
  {
    name: "checked provider",
    sheets: [["provider-checked/ui/app.css", [":root"]]],
    pairs: [
      ...text(["ink", "muted", "danger", "accent"], ["bg"]),
      ...text(["ink"], ["surface"]), ...text(["accent-ink"], ["accent"]),
      ...edge(["line-strong", "accent"], ["bg", "surface"]),
    ],
  },
];

function check(theme: Theme, pairs: Pair[]): string[] {
  return pairs.flatMap(([f, b, min]) => {
    const r = ratio(colour(theme, f), colour(theme, b));
    return r >= min ? [] : [`--${f} on --${b} is ${r.toFixed(2)}, needs ${min}`];
  });
}

describe("one copy of Drift per mod", () => {
  for (const dir of ["console/public", "provider-checked/ui"]) {
    it(`s261_1_${dir}_holds_watane_cb28f19_drift_byte_for_byte`, () => {
      for (const [f, h] of Object.entries(DRIFT)) expect(sha(`${dir}/${f}`), `${dir}/${f}`).toBe(h);
    });
  }

  it("s261_1_every_font_the_sheet_names_ships_and_is_woff2", () => {
    const urls = [...CSS.matchAll(/url\("([^"]+)"\)/g)].map((m) => m[1]);
    expect(urls).toEqual(["fonts/Geist.woff2", "fonts/SpaceMono-Regular.woff2", "fonts/SpaceMono-Bold.woff2"]);
    for (const u of urls) expect(readFileSync(join(repo, "console/public", u)).subarray(0, 4).toString("latin1")).toBe("wOF2");
  });

  it("s261_1_the_built_ui_has_one_sheet_and_one_set_of_fonts_and_both_pages_link_it_first", () => {
    const ui = join(repo, "ui");
    const files = walk(ui).map((f) => relative(ui, f).split("\\").join("/"));
    expect(files.filter((f) => f.endsWith("drift.css"))).toEqual(["drift.css"]);
    expect(files.filter((f) => /\.(woff2?|ttf|otf)$/.test(f)).sort()).toEqual(["fonts/Geist.woff2", "fonts/SpaceMono-Bold.woff2", "fonts/SpaceMono-Regular.woff2"]);
    for (const f of Object.keys(DRIFT)) expect(sha(`ui/${f}`), f).toBe(DRIFT[f]);
    for (const [page, href] of [["ui/index.html", "./drift.css"], ["ui/manager/index.html", "../drift.css"], ["provider-checked/ui/index.html", "drift.css"]]) {
      const html = read(page);
      const links = [...html.matchAll(/<link rel="stylesheet"[^>]*href="([^"]+)"/g)].map((m) => m[1]);
      expect(links[0], page).toBe(href);
      expect(links.length, page).toBe(2);
    }
  });

  it("s261_1_no_fontsource_face_remains", () => {
    const pkg = read("console/package.json");
    expect(pkg).not.toMatch(/@fontsource/);
    for (const f of ["console/src/theme.css", "manager/src/style.css", "console/kit/styles/kit.css", "provider-checked/ui/app.css"]) {
      expect(read(f)).not.toMatch(/@font-face|url\(/);
    }
    expect(existsSync(join(repo, "ui/assets")) && readdirSync(join(repo, "ui/assets")).some((f) => /inter|jetbrains/i.test(f))).toBe(false);
  });
});

describe("one palette", () => {
  /** Colour literals: in a sheet any (comments stripped); in a component, a quoted one (issue refs like #214 are not colours). */
  const LITERAL = /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(|(?<![\w-])(?:white|black|red|green|blue|gray|grey|orange|yellow|purple)(?![\w-])/;
  const QUOTED = /["'`]#[0-9a-fA-F]{3,8}["'`]|\b(?:rgba?|hsla?)\(/;

  it("s261_2_no_page_sheet_or_component_defines_a_colour_of_its_own", () => {
    const bad: string[] = [];
    for (const f of ["console/src/theme.css", "console/kit/styles/kit.css", "manager/src/style.css", "provider-checked/ui/app.css"]) {
      // `font: inherit; color: inherit` and Drift's `transparent` and `currentColor` are no colours of the page's own
      read(f).replace(/\/\*[\s\S]*?\*\//g, "").split("\n").forEach((l, n) => { if (LITERAL.test(l)) bad.push(`${f}:${n + 1}: ${l.trim()}`); });
    }
    const code = [
      ...walk(join(repo, "console/src")), ...walk(join(repo, "console/kit")).filter((f) => !f.includes("/fixtures/")),
      ...walk(join(repo, "manager/src")), join(repo, "provider-checked/ui/app.js"), join(repo, "provider-checked/ui/index.html"),
    ].filter((f) => /\.(tsx?|js|html)$/.test(f) && !/\.test\.tsx?$/.test(f));
    for (const f of code) readFileSync(f, "utf8").split("\n").forEach((l, n) => { if (QUOTED.test(l)) bad.push(`${relative(repo, f)}:${n + 1}: ${l.trim().slice(0, 120)}`); });
    expect(bad).toEqual([]);
  });

  it("s261_2_every_page_token_resolves_to_drift_in_both_themes", () => {
    for (const p of PAGES) for (const [f, scopes] of p.sheets) for (const [k, v] of aliases(read(f), scopes)) {
      if (/^var\(--f-|^var\(--r|^\d+px$/.test(v)) continue; // fonts and sizes are Drift's too, but no colours
      for (const t of [LIGHT, DARK]) expect(() => colour(new Map([...t, [k, v]]), k), `${f} --${k}`).not.toThrow();
    }
  });

  it("s261_2_the_seeded_bad_alias_is_caught", () => {
    expect(() => colour(new Map([...LIGHT, ["panel", "#FFFFFF"]]), "x")).toThrow();
    expect(() => colour(new Map([...LIGHT, ["x", "rgb(1 2 3)"]]), "x")).toThrow(/not a Drift colour/);
    expect(check(new Map([...LIGHT, ["x", "var(--line)"]]), [["x", "surface", 3]])).toHaveLength(1);
  });
});

describe("Drift's floors on every page (F-LOOK-2, WCAG 2.2 AA)", () => {
  for (const p of PAGES) {
    for (const [scheme, drift] of [["light", LIGHT], ["dark", DARK]] as const) {
      it(`s261_2_${p.name}_${scheme}_text_4_5_and_edges_and_rings_3`, () => {
        const theme = new Map(drift);
        for (const [f, scopes] of p.sheets) for (const [k, v] of aliases(read(f), scopes)) theme.set(k, v);
        expect(check(theme, p.pairs)).toEqual([]);
      });
    }
  }

  it("s261_2_drift_own_floors_hold_as_watane_tests_them", () => {
    // watane dev/tests/it/drift.rs's own pairs, so a changed sheet that breaks them fails here too
    const pairs: Pair[] = [...text(["ink", "muted"], ["bg", "surface", "surface-2"]), ...text(["accent"], ["surface", "bg"]),
      ...text(["accent-ink"], ["accent"]), ...text(["hl-ink"], ["hl"]), ...text(["ok", "warn", "danger"], ["surface"]),
      ...edge(["line-strong"], ["surface", "surface-2"]), ...edge(["accent-2"], ["surface"])];
    for (const t of [LIGHT, DARK]) expect(check(t, pairs)).toEqual([]);
  });
});

describe("Drift's rules on every page", () => {
  const SHEETS = ["console/src/theme.css", "console/kit/styles/kit.css", "manager/src/style.css", "provider-checked/ui/app.css"];

  it("s261_2_reduced_transparency_makes_the_ground_solid_and_no_sheet_draws_glass", () => {
    expect(read("manager/src/style.css")).toMatch(/@media \(prefers-reduced-transparency: reduce\) \{ body::before \{ display: none; \} \}/);
    // the console and the checked provider's page are solid in every setting (their text sits on the ground)
    for (const f of ["console/src/theme.css", "provider-checked/ui/app.css"]) expect(read(f), f).toMatch(/^body::before \{ display: none; \}$/m);
    for (const f of SHEETS) expect(read(f), f).not.toMatch(/backdrop-filter:\s*blur|opacity:\s*0?\.[0-2]\d*\s*;[^}]*background|color-mix\([^)]*transparent/);
  });

  it("s261_2_nothing_moves_on_its_own_under_reduced_motion", () => {
    for (const f of SHEETS) {
      const css = read(f);
      const motion = /@media \(prefers-reduced-motion: no-preference\) \{([\s\S]*?)\n\}/.exec(css)?.[1] ?? "";
      // AGT-F-52
      expect(css.replace(motion, ""), f).not.toMatch(/animation:/);
    }
    expect(CSS).toMatch(/@media \(prefers-reduced-motion: no-preference\) \{ body::before \{ animation:/);
  });

  it("s261_2_focus_rings_are_drawn_and_controls_are_at_least_32px", () => {
    for (const f of ["console/src/theme.css", "manager/src/style.css"]) expect(read(f), f).toMatch(/:focus-visible[^{]*\{[^}]*outline:\s*2px solid var\(--accent\)/);
    expect(CSS).toMatch(/:focus-visible \{ outline: 2px solid var\(--accent\)/);
    for (const f of SHEETS) {
      for (const m of read(f).matchAll(/([^{}]+)\{([^}]*)\}/g)) {
        if (!/button|\.btn|input|select|textarea|wa-seg|wa-needs|wa-chip\b|wa-send|wa-stop|wa-newbtn|wa-iconbtn|wa-queue-action/.test(m[1])) continue;
        for (const h of m[2].matchAll(/(?:^|;)\s*(?:min-)?height:\s*(\d+)(?:px)?\s*(?=;|$)/g)) expect(Number(h[1]), `${f} ${m[1].trim()}`).toBeGreaterThanOrEqual(32);
      }
    }
  });

  it("s261_2_no_page_draws_the_app_consent_treatment", () => {
    // F-LOOK-4: an ink double ring and a mono consent mark are the app's alone
    for (const f of SHEETS) expect(read(f), f).not.toMatch(/box-shadow:[^;]*var\(--ink\)[^;]*,[^;]*var\(--ink\)|border(?:-style)?:[^;]*\bdouble\b|outline:[^;]*\bdouble\b/);
  });
});
