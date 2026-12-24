import { EditorState } from "@codemirror/state";
import { describe, expect, test } from "vitest";
import {
  type Coverage,
  coverField,
  kindOf,
  percent,
  picks,
  setCoverLines,
  spans,
  wordsOf,
} from "../editor/coverage";
import { rowsOf } from "../views/coverage";

const line = (n: number, ran: number, missed = 0, bm = 0, b = 0) => ({
  line: n,
  ran,
  missed,
  branches_missed: bm,
  branches: b,
});

describe("coverage", () => {
  test("a line is run, run in part, or not run", () => {
    expect(kindOf(line(1, 3))).toBe("full");
    expect(kindOf(line(1, 3, 0, 1, 2))).toBe("part");
    expect(kindOf(line(1, 0, 4))).toBe("none");
    expect(wordsOf(line(1, 3, 0, 1, 2))).toBe("Tests take 1 of 2 branches here");
  });

  test("percentages do not flatter", () => {
    expect(percent([999, 1000])).toBe("99 %");
    expect(percent([1, 1000])).toBe("< 1 %");
    expect(percent([5, 5])).toBe("100 %");
    expect(percent([0, 0])).toBe("");
    expect(spans([4, 5, 6, 9])).toBe("4–6, 9");
  });

  test("marks move with edits, and a line that is typed in loses its mark", () => {
    let s = EditorState.create({ doc: "a\nb\nc\nd", extensions: [coverField] });
    s = s.update({ effects: setCoverLines.of([line(1, 1), line(2, 0, 1), line(4, 1)]) }).state;
    const marked = () => {
      const out: number[] = [];
      s.field(coverField).between(0, s.doc.length, (from) => {
        out.push(s.doc.lineAt(from).number);
      });
      return out;
    };
    expect(marked()).toEqual([1, 2, 4]);
    s = s.update({ changes: { from: 0, insert: "new\n" } }).state;
    expect(marked()).toEqual([2, 3, 5]);
    s = s.update({ changes: { from: s.doc.line(3).to, insert: "!" } }).state;
    expect(marked()).toEqual([2, 5]);
    s = s.update({ changes: { from: s.doc.line(2).to, insert: "\nmore" } }).state;
    expect(marked()).toEqual([2, 6]);
    s = s.update({ changes: { from: s.doc.line(2).from, insert: "x" } }).state;
    expect(marked()).toEqual([6]);
  });

  test("names made for people run their class", () => {
    expect(
      picks([
        { class: "a.B", method: "finds it" },
        { class: "a.C", method: "costs €5!" },
        { class: "a.C", method: "really?" },
      ]),
    ).toEqual([
      { class: "a.B", method: "finds it" },
      { class: "a.C", method: null },
    ]);
  });

  test("rows: worst first, and totals of what is shown", () => {
    const k = (name: string, some: number, all: number) => ({
      name,
      file: "x",
      line: 1,
      lines: [some, all] as [number, number],
      branches: [0, 0] as [number, number],
    });
    const c: Coverage = {
      root: "/w",
      at_ms: 1,
      tests: [],
      lines: [0, 0],
      branches: [0, 0],
      notes: [],
      packages: [
        {
          name: "a",
          module: null,
          lines: [9, 20],
          branches: [0, 0],
          classes: [k("a.Good", 9, 10), k("a.None", 0, 10)],
        },
        {
          name: "b",
          module: null,
          lines: [1, 10],
          branches: [0, 0],
          classes: [k("b.Bad$In", 1, 10)],
        },
      ],
    };
    const o = {
      sort: "lines" as const,
      touched: false,
      find: "",
      open: new Set([":a"]),
      methods: {},
    };
    expect(rowsOf(c, o).map((r) => r.name)).toEqual(["b", "a", "None", "Good"]);
    const near = rowsOf(c, { ...o, touched: true });
    expect(near.map((r) => r.name)).toEqual(["b", "a", "Good"]);
    expect(near[1]?.lines).toEqual([9, 10]);
    expect(rowsOf(c, { ...o, find: "bad" }).map((r) => r.name)).toEqual(["b", "Bad › In"]);
  });
});
