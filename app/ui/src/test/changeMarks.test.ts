import { Chunk } from "@codemirror/merge";
import { Text } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { kindOf, linesOf, revertEdit } from "../editor/changeMarks";

const text = (s: string) => Text.of(s.split("\n"));
const chunks = (a: string, b: string) => Chunk.build(text(a), text(b));

describe("changes since the last commit", () => {
  it("tells added, changed and deleted lines", () => {
    const line = (n: number) => `the text of line number ${n}`;
    const lines = Array.from({ length: 12 }, (_, i) => line(i + 1));
    const old = lines.join("\n");
    const next = [...lines];
    next[1] = "another text altogether";
    next.splice(9, 1);
    next.splice(5, 0, "a new line");
    const now = next.join("\n");
    expect(chunks(old, now).map((c) => [kindOf(c), linesOf(text(now), c)])).toEqual([
      ["mod", { from: 2, to: 2 }],
      ["add", { from: 6, to: 6 }],
      ["del", { from: 11, to: 11 }],
    ]);
  });
  it("puts every kind of change back, also at both ends and in an empty file", () => {
    const cases: [string, string][] = [
      ["a\nb\nc", "a\nX\nc"],
      ["a\nb\nc", "b\nc"],
      ["a\nb\nc", "a\nb"],
      ["a\nb\nc", "a"],
      ["a\nb", "a\nb\nc\nd"],
      ["b", "a\nb"],
      ["a\nb\n", "a\nb"],
      ["a\nb", "a\nb\n"],
      ["", "a\nb"],
      ["a\nb", ""],
      ["a\nb\nc\nd\ne\nf\ng", "a\nc\nx\ny\nd\nE\nf"],
    ];
    for (const [old, now] of cases) {
      let s = now;
      for (const c of [...chunks(old, now)].reverse()) {
        const e = revertEdit(text(old), text(now), c);
        s = s.slice(0, e.from) + e.insert + s.slice(e.to);
      }
      expect(s, JSON.stringify([old, now])).toBe(old);
    }
  });
});
