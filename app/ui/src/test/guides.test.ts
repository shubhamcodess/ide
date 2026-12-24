import { describe, expect, it } from "vitest";
import { blockAt, blocksOf } from "../editor/guides";

const of = (text: string, closed = true) =>
  blocksOf(text.split("\n"), 4, closed).map((b) => `${b.col}:${b.from}-${b.to}`);

describe("indent guides", () => {
  it("run down a closed block, empty lines included", () => {
    expect(of("class A {\n    void b() {\n\n        c();\n    }\n}")).toEqual(["4:3-4"]);
  });
  it("know a head over two lines and leave a long statement alone", () => {
    expect(of("class A {\n  B c(int d,\n      int e) {\n    f\n      .g();\n  }\n}")).toEqual([
      "2:3-5",
    ]);
  });
  it("are not cut by code commented out at the left edge", () => {
    expect(of("a {\n  b {\n    c\n//    d\n    e\n  }\n}")).toEqual(["2:3-5"]);
  });
  it("follow the indent alone where nothing closes a block", () => {
    expect(of("a:\n  b:\n    - c\n    - d\n\n  e: 1", false)).toEqual(["2:3-4"]);
  });
  it("count tabs", () => {
    expect(of("a {\n\tb {\n\t\tc\n\t}\n}")).toEqual(["4:3-3"]);
  });
  it("find the innermost block around a line, its head and end too", () => {
    const all = blocksOf("a {\n  b {\n    c {\n      d\n    }\n  }\n}".split("\n"), 4, true);
    expect([1, 2, 3, 4, 5, 6, 7].map((n) => blockAt(all, n)?.col ?? 0)).toEqual([
      0, 2, 4, 4, 4, 2, 0,
    ]);
  });
});
