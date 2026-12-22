import { ChangeSet, RangeSet, Text } from "@codemirror/state";
import { GutterMarker } from "@codemirror/view";
import { expect, it } from "vitest";
import { moveNotes, notesOf } from "../editor/annotate";

it("names a commit once per run and skips lines not committed", () => {
  const l = ["a", "a", "0000", "a", "b"].map((sha, i) => ({ line: i + 1, sha }));
  expect(notesOf(l).map((n) => [n.line, n.sha, n.first])).toEqual([
    [1, "a", true],
    [2, "a", false],
    [4, "a", true],
    [5, "b", true],
  ]);
});

it("keeps each note with its line when lines come and go", () => {
  const doc = Text.of(["aa", "bb", "cc"]);
  const m = new (class extends GutterMarker {})();
  const set = RangeSet.of([m.range(0), m.range(3), m.range(6)]);
  const after = (from: number, to: number, insert: string) => {
    const by = ChangeSet.of({ from, to, insert: Text.of(insert.split("\n")) }, doc.length);
    const now = by.apply(doc);
    const lines: string[] = [];
    for (const i = moveNotes(set, by, now).iter(); i.value; i.next())
      lines.push(now.lineAt(i.from).text);
    return lines;
  };
  expect(after(0, 0, "top\n")).toEqual(["aa", "bb", "cc"]);
  expect(after(3, 3, "new\n")).toEqual(["aa", "bb", "cc"]);
  expect(after(2, 2, "\nnew")).toEqual(["aa", "bb", "cc"]);
  expect(after(3, 6, "")).toEqual(["aa", "cc"]);
});
