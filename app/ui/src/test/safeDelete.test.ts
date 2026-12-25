import { describe, expect, test } from "vitest";
import type { OutlineItem } from "../editor/doc";
import { targetAt, without } from "../editor/safeDelete";

const item = (
  name: string,
  kind: string,
  from: [number, number],
  to: [number, number],
  at: [number, number],
  children?: OutlineItem[],
): OutlineItem => ({
  name,
  kind,
  range: { start: { line: from[0], col: from[1] }, end: { line: to[0], col: to[1] } },
  selection: { start: { line: at[0], col: at[1] }, end: { line: at[0], col: at[1] + name.length } },
  children,
});

const code = `class Shop {
    int a, b;

    /** What it does. */
    @Deprecated
    void run() {
        go();
    }

    void go() {}
}`.split("\n");
const outline = [
  item(
    "Shop",
    "class",
    [0, 0],
    [10, 1],
    [0, 6],
    [
      item("a", "field", [1, 4], [1, 13], [1, 8]),
      item("b", "field", [1, 4], [1, 13], [1, 11]),
      item("run", "method", [4, 4], [7, 5], [5, 9]),
      item("go", "method", [9, 4], [9, 16], [9, 9]),
    ],
  ),
];
const cut = (first: number, last: number, lines = code) => {
  const { range } = without(lines, { first, last });
  const text = lines.join("\n");
  const at = (p: { line: number; col: number }) =>
    lines.slice(0, p.line).join("\n").length + (p.line ? 1 : 0) + p.col;
  return text.slice(0, at(range.start)) + text.slice(at(range.end));
};

describe("safe delete", () => {
  test("a method goes with its comment and annotation, and one empty line", () => {
    const t = targetAt(code, outline, { line: 5, col: 10 }, "Shop");
    expect(t).toMatchObject({ lines: { first: 4, last: 8 }, file: false });
    expect(cut(4, 8)).toBe("class Shop {\n    int a, b;\n\n    void go() {}\n}");
  });
  test("the last member leaves no empty line before the brace", () => {
    expect(cut(10, 10)).toBe(code.filter((_, i) => i !== 8 && i !== 9).join("\n"));
  });
  test("two on one line are left alone, and no name is no target", () => {
    expect(targetAt(code, outline, { line: 1, col: 8 }, "Shop")).toMatch(/shares its line/);
    expect(targetAt(code, outline, { line: 6, col: 8 }, "Shop")).toMatch(/Put the cursor/);
  });
  test("the only class of a file takes the file", () => {
    expect(targetAt(code, outline, { line: 0, col: 7 }, "Shop")).toMatchObject({ file: true });
    expect(targetAt(code, outline, { line: 0, col: 7 }, "Other")).toMatchObject({ file: false });
  });
  test("a property among the parameters stays", () => {
    const line = ["class A(private val limit: Int, b: String)"];
    const list = [
      item(
        "A",
        "class",
        [0, 0],
        [0, 42],
        [0, 6],
        [item("limit", "property", [0, 8], [0, 30], [0, 20])],
      ),
    ];
    expect(targetAt(line, list, { line: 0, col: 21 }, "A")).toMatch(/shares its line/);
  });
  test("a file without a last line end", () => {
    expect(cut(2, 2, ["a", "b"])).toBe("a");
    expect(cut(1, 1, ["a"])).toBe("");
  });
});
