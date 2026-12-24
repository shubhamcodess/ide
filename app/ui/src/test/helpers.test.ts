import { describe, expect, it } from "vitest";
import { conflicts, presetBindings } from "../core/keymap";
import { byPrefix, lineIn, match, matchWords } from "../core/palette";
import type { OutlineItem } from "../editor/doc";
import { applyOne, offsetOf, segments, ticked } from "../editor/preview";
import { enclosing, scopeChain } from "../editor/sticky";
import { detectIndent } from "../editor/surface";
import { hexToOklch, palette } from "../kit/theme";

const pos = (line: number, col = 0) => ({ line, col });
const item = (
  name: string,
  kind: string,
  from: number,
  to: number,
  children: OutlineItem[] = [],
): OutlineItem => ({
  name,
  kind,
  range: { start: pos(from), end: pos(to) },
  selection: { start: pos(from, 4), end: pos(from, 4 + name.length) },
  children,
});

describe("palette", () => {
  it("picks the mode by prefix", () => {
    expect(byPrefix(">run")).toEqual({ tab: "commands", text: "run" });
    expect(byPrefix("#Caller")).toEqual({ tab: "symbols", text: "Caller" });
    expect(byPrefix("#12")).toBeNull();
    expect(byPrefix("Main.java")).toBeNull();
    expect(lineIn(":12:4")).toEqual({ line: 12, col: 4 });
    expect(lineIn(":0")).toBeNull();
    expect(matchWords("theme col", "Preferences: Colour theme")?.hits.length).toBe(8);
    expect(matchWords("shop", "View: Show packages")).toBeNull();
  });
  it("matches letters in order and marks them", () => {
    const m = match("fxj", "Fixes.java");
    expect(m?.hits).toEqual([0, 2, 6]);
    expect(match("zz", "Fixes.java")).toBeNull();
  });
});

describe("refactoring preview", () => {
  const text = "ab\ncdef\ng";
  it("finds offsets, clamping columns at the line end", () => {
    expect(offsetOf(text, 1, 2)).toBe(5);
    expect(offsetOf(text, 1, 99)).toBe(7);
    expect(offsetOf(text, 9, 0)).toBe(text.length);
  });
  it("applies one edit", () => {
    const e = { range: { start: pos(1, 1), end: pos(1, 3) }, text: "XY" };
    expect(applyOne(text, e)).toBe("ab\ncXYf\ng");
  });
  it("diffs by words", () => {
    const s = segments("return a + b;", "return plus(a, b);");
    const side = (k: string) =>
      s
        .filter((x) => x.kind === "same" || x.kind === k)
        .map((x) => x.text)
        .join("");
    expect(side("del")).toBe("return a + b;");
    expect(side("ins")).toBe("return plus(a, b);");
    expect(s[0]).toEqual({ kind: "same", text: "return " });
    expect(s.some((x) => x.kind === "ins" && x.text.includes("plus"))).toBe(true);
  });
  it("keeps only ticked edits and every file operation", () => {
    const edit = (l: number) => ({ range: { start: pos(l), end: pos(l) }, text: "x" });
    const set = ticked(
      [
        { kind: "text", path: "/a", edits: [edit(1), edit(2)] },
        { kind: "rename", from: "/b", to: "/c" },
        { kind: "text", path: "/d", edits: [edit(3)] },
      ],
      { "0:1": true, "2:0": true },
    );
    expect(set.changes).toHaveLength(2);
    expect(set.edits).toBe(2);
  });
});

describe("scopes", () => {
  const outline = [
    item("Fixes", "class", 2, 30, [item("run", "method", 5, 12), item("add", "method", 14, 16)]),
  ];
  it("pins the scopes declared above a line", () => {
    expect(enclosing(outline, 8).map((x) => x.name)).toEqual(["Fixes", "run"]);
    expect(enclosing(outline, 5).map((x) => x.name)).toEqual(["Fixes"]);
  });
  it("lists breadcrumbs including the declaration line", () => {
    expect(scopeChain(outline, 5).map((x) => x.name)).toEqual(["Fixes", "run"]);
    expect(scopeChain(outline, 13).map((x) => x.name)).toEqual(["Fixes"]);
    expect(scopeChain(outline, 40)).toEqual([]);
  });
});

describe("editor", () => {
  it("detects the indent unit", () => {
    expect(detectIndent("class A {\n  int a;\n  void b() {\n    c();\n  }\n}\n")).toBe("  ");
    expect(detectIndent("class A {\n\tint a;\n}\n")).toBe("\t");
  });
});

describe("theme", () => {
  it("reads a seed colour", () => {
    const [l, c] = hexToOklch("#ffffff");
    expect(l).toBeCloseTo(1, 2);
    expect(c).toBeCloseTo(0, 2);
  });
  it("has every colour of a theme in the IntelliJ ones, and no other", () => {
    for (const mode of ["dark", "light", "contrast"] as const)
      expect(Object.keys(palette("intellij", mode)).sort()).toEqual(
        Object.keys(palette("#7f9cc0", mode)).sort(),
      );
    expect(palette("intellij", "dark").canvas).toBe("#1e1f22");
  });
  it("gives the terminal all sixteen colours in every mode", () => {
    for (const mode of ["dark", "light", "contrast"] as const) {
      const p = palette("#7f9cc0", mode);
      for (const n of ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"]) {
        expect(p[`ansi-${n}`]).toMatch(/^oklch\(/);
        expect(p[`ansi-bright-${n}`]).toMatch(/^oklch\(/);
      }
    }
  });
});

describe("keymaps", () => {
  for (const id of ["intellij", "vscode"] as const) {
    for (const mac of [true, false]) {
      it(`${id} (${mac ? "macOS" : "others"}) binds no key twice`, () => {
        expect(conflicts(presetBindings(id, mac))).toEqual([]);
      });
    }
  }
});
