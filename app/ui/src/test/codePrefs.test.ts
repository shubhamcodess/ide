import { expect, test } from "vitest";
import { checked, codePref, loadCodePrefs, trimmed } from "../core/codePrefs";
import { detectIndent } from "../editor/surface";
import { onPages, SECTIONS } from "../views/settingsIndex";

const after = (text: string, c: { from: number; to: number; insert: string }[]) =>
  c.reduce((t, x) => t.slice(0, x.from) + x.insert + t.slice(x.to), text);

test("a value of the wrong kind or out of bounds does no harm", () => {
  expect(checked("editor.font.size", 200)).toBe(32);
  expect(checked("editor.font.size", "big")).toBe(12);
  expect(checked("editor.whitespace", null)).toBe(false);
  expect(checked("editor.margin", 119.6)).toBe(120);
});

test("the font reaches all code, and the usual one takes itself back", () => {
  const css = document.documentElement.style;
  loadCodePrefs(
    (k) => ({ "editor.font.family": 'Hack"; x', "editor.font.size": 14 })[k] as unknown,
  );
  expect(css.getPropertyValue("--font-mono")).toMatch(/^"Hack x", /);
  expect(css.getPropertyValue("--fs-code")).toBe("14px");
  loadCodePrefs(() => undefined);
  expect(css.getPropertyValue("--fs-code")).toBe("");
});

test("a new file is indented as chosen, one with code as it is", () => {
  loadCodePrefs((k) => (k === "code.indent" ? "2" : undefined));
  expect(codePref("code.indent")).toBe("2");
  expect(detectIndent("class A {}\n")).toBe("  ");
  expect(detectIndent("class A {\n    int a;\n}\n")).toBe("    ");
  loadCodePrefs((k) => (k === "code.indent" ? "tab" : undefined));
  expect(detectIndent("")).toBe("\t");
  loadCodePrefs(() => undefined);
});

test("saving takes blanks away but not where one types", () => {
  const text = "a  \n  b\t\nc ";
  const both = { trim: true, newline: true };
  expect(after(text, trimmed(text, both))).toBe("a\n  b\nc\n");
  expect(after(text, trimmed(text, both, text.length))).toBe("a\n  b\nc \n");
  expect(trimmed("a\n", both)).toEqual([]);
  expect(trimmed("", both)).toEqual([]);
});

test("every page the search names is there", () => {
  const all = SECTIONS.flatMap((g) => g.items);
  for (const p of onPages(() => true)) expect(all).toContain(p.section);
  expect(onPages((t) => t.includes("star imports")).map((p) => p.section)).toEqual(["Code style"]);
});
