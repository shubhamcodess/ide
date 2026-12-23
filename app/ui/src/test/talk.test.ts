import { describe, expect, it } from "vitest";
import { carry, lines, partsOf, quoteOf, turned } from "../core/talk";
import { diffLines } from "../editor/lineDiff";

describe("lines found again", () => {
  const a = lines("one\ntwo\nthree\nfour\nfive");
  const b = lines("zero\none\ntwo\nTHREE\nfive");
  const edits = diffLines(a, b);
  it("moves with what is above and is gone when changed", () => {
    expect([1, 2, 3, 5].map((n) => carry(edits, n))).toEqual([2, 3, null, 5]);
  });
  it("goes back the same way", () => {
    expect([1, 2, 3, 5].map((n) => carry(turned(edits), n))).toEqual([null, 1, 2, 5]);
  });
  it("finds the closest line when asked", () => {
    expect(carry(edits, 3, true)).toBe(4);
    expect(carry(diffLines(["x", "y"], ["y"]), 1, true)).toBe(1);
    expect(carry(diffLines(["x", "y"], ["x"]), 2, true)).toBe(1);
  });
  it("counts a line put in before the first", () => {
    expect(carry(diffLines(["x"], ["w", "x"]), 1)).toBe(2);
  });
});

describe("suggestions", () => {
  it("stand apart from the text, whatever they hold", () => {
    expect(partsOf("Better:\n\n````suggestion\na\n```\nb\n````\nok?")).toEqual([
      { kind: "text", text: "Better:\n" },
      { kind: "suggestion", text: "a\n```\nb" },
      { kind: "text", text: "ok?" },
    ]);
  });
  it("without an end is only text", () => {
    expect(partsOf("```suggestion\na")).toEqual([{ kind: "text", text: "```suggestion\na" }]);
  });
  it("know the lines they replace", () => {
    const hunk = "@@ -1,3 +1,3 @@\n a\n-b\n+B\n+C";
    expect(quoteOf({ hunk, side: "new", from: 2, to: 3 })).toBe("B\nC");
    expect(quoteOf({ hunk, side: "old", from: 2, to: 2 })).toBe("b");
  });
});
