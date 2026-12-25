import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { inlaysAsMarks } from "../editor/inlays";
import { leadOf } from "../editor/quickDefinition";

test("names and types stand at their place; one that is gone is left out", () => {
  const { doc } = EditorState.create({ doc: "send(1)\nval a = b" });
  const set = inlaysAsMarks(doc, [
    { line: 0, character: 5, kind: "name", text: "limit" },
    { line: 1, character: 5, kind: "type", text: "Int" },
    { line: 1, character: 50, kind: "type", text: "Int" },
    { line: 9, character: 0, kind: "type", text: "Int" },
  ]);
  const at: number[] = [];
  for (const i = set.iter(); i.value; i.next()) at.push(i.from);
  expect(at).toEqual([5, 13]);
});

test("a declaration starts with its comment and annotations", () => {
  const lines = ["class A {", "  /** a", "   * b */", "  @Test", "  void run() {}"];
  expect(leadOf(lines, 5)).toBe(2);
  expect(leadOf(lines, 1)).toBe(1);
});
