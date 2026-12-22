import { describe, expect, it } from "vitest";
import { findRows, matchLine } from "../editor/findRows";

const m = (text: string, hit: string) => {
  const col = text.indexOf(hit);
  return { line: 0, col, end_col: col + hit.length, text };
};
const join = (l: { text: string }[]) => l.map((t) => t.text).join("");

describe("find rows", () => {
  it("folds a file's matches", () => {
    const f = { root: "/r", path: "a/B.java", matches: [m("x", "x"), m("yx", "x")] };
    expect(findRows([f], new Set()).map((r) => r.kind)).toEqual(["file", "match", "match"]);
    expect(findRows([f], new Set(["/r/a/B.java"])).map((r) => r.kind)).toEqual(["file"]);
  });
  it("cuts a match out of the middle of a word and drops the indent", () => {
    const l = matchLine(m('    return orderPrice("a");', "Price"));
    expect([join(l.before), l.hit, join(l.after)]).toEqual(["return order", "Price", '("a");']);
    expect(l.before[0]?.cls).toBe("t-keyword");
  });
  it("keeps a far match in view", () => {
    const l = matchLine(m(`${"a".repeat(500)} needle ${"b".repeat(500)}`, "needle"));
    expect(join(l.before)).toHaveLength(25);
    expect(join(l.after).length).toBeLessThanOrEqual(200);
  });
});
