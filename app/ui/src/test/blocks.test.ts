import { describe, expect, it } from "vitest";
import { type Hunk, linesOfBlock } from "../editor/blocks";

/** `" a"`, `"-b"`, `"+c"` lines into one hunk starting at line 1. */
const hunk = (...text: string[]): Hunk[] => {
  let o = 1;
  let n = 1;
  return [
    {
      index: 0,
      new_start: 1,
      lines: text.map((t) => {
        const kind = t[0] ?? " ";
        return {
          kind,
          ...(kind !== "+" ? { old: o++ } : {}),
          ...(kind !== "-" ? { new: n++ } : {}),
        };
      }),
    },
  ];
};
const lines = (l: { line: number }[]) => l.map((x) => x.line);

describe("blocks as git sees them", () => {
  it("takes one block of a hunk that holds two", () => {
    const h = hunk(" a", "-b", "+B", " c", " d", "+e");
    expect(lines(linesOfBlock({ from: 2, to: 2 }, h, []).unstaged)).toEqual([1, 2]);
    expect(lines(linesOfBlock({ from: 5, to: 5 }, h, []).unstaged)).toEqual([5]);
  });
  it("finds deletions by the line that follows", () => {
    const h = hunk(" a", "-b", "-c", " d", "+e");
    expect(lines(linesOfBlock({ from: 2, to: 1 }, h, []).unstaged)).toEqual([1, 2]);
    expect(lines(linesOfBlock({ from: 3, to: 3 }, h, []).unstaged)).toEqual([4]);
  });
  it("finds a staged block below lines that are not staged", () => {
    // Working copy: two new lines on top (not staged), line `c` changed (staged).
    const unstaged = hunk("+x", "+y", " a", " b", " C");
    const staged = hunk(" a", " b", "-c", "+C");
    const got = linesOfBlock({ from: 5, to: 5 }, unstaged, staged);
    expect(got.unstaged).toEqual([]);
    expect(lines(got.staged)).toEqual([2, 3]);
    expect(linesOfBlock({ from: 1, to: 2 }, unstaged, staged).staged).toEqual([]);
  });
});
