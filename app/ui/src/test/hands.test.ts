import { EditorSelection, EditorState, type StateCommand } from "@codemirror/state";
import { expect, it } from "vitest";
import type { OutlineItem } from "../editor/doc";
import {
  dropOccurrence,
  duplicate,
  fitPaste,
  joinLines,
  memberAt,
  plainStep,
  toggleCase,
} from "../editor/hands";

const stateOf = (doc: string, ...at: [number, number][]) =>
  EditorState.create({
    doc,
    selection: EditorSelection.create(at.map(([a, h]) => EditorSelection.range(a, h))),
    extensions: EditorState.allowMultipleSelections.of(true),
  });
const run = (c: StateCommand, s: EditorState) => {
  let out = s;
  c({
    state: s,
    dispatch: (t) => {
      out = t.state;
    },
  });
  return out;
};

it("doubles the line, or only what is selected", () => {
  expect(run(duplicate, stateOf("a\nb", [0, 0])).doc.toString()).toBe("a\na\nb");
  const s = run(duplicate, stateOf("say hi", [4, 6]));
  expect(s.doc.toString()).toBe("say hihi");
  expect([s.selection.main.from, s.selection.main.to]).toEqual([6, 8]);
});

it("joins lines as the code wants it", () => {
  const joined = (t: string) => run(joinLines, stateOf(t, [0, 0])).doc.toString();
  expect(joined("if (a)\n    b();")).toBe("if (a) b();");
  expect(joined("call(\n    x)")).toBe("call(x)");
  expect(joined("list\n    .map()")).toBe("list.map()");
  expect(joined("// one\n// two")).toBe("// one two");
  expect(joined('"one " +\n    "two"')).toBe('"one two"');
  expect(joined("last")).toBe("last");
});

it("turns the case, and turns it back", () => {
  const up = run(toggleCase, stateOf("some word", [1, 1]));
  expect(up.doc.toString()).toBe("SOME word");
  expect(run(toggleCase, up).doc.toString()).toBe("some word");
});

it("lets go of the last one that was taken", () => {
  const s = stateOf("a a a", [0, 1], [2, 3], [4, 5]);
  const main = s.update({ selection: EditorSelection.create(s.selection.ranges, 2) }).state;
  const one = run(dropOccurrence, main);
  expect(one.selection.ranges.map((r) => r.from)).toEqual([0, 2]);
  expect(one.selection.main.from).toBe(2);
});

it("grows in a text without a grammar", () => {
  const s = stateOf('say "one two" now', [6, 6]);
  const steps: string[] = [];
  let r = { from: 6, to: 6 };
  for (let i = 0; i < 4; i++) {
    r = plainStep(s, r);
    steps.push(s.sliceDoc(r.from, r.to));
  }
  expect(steps).toEqual(["one", "one two", '"one two"', 'say "one two" now']);
});

it("pastes lines as far in as the place they come to", () => {
  expect(fitPaste("a {\n  b\n}", "    ", "    ")).toBe("a {\n      b\n    }");
  expect(fitPaste("        a {\n          b\n        }", "", "  ")).toBe("  a {\n    b\n  }");
  // Copied from the middle of its first line.
  expect(fitPaste("a {\n          b\n        }", "  ", "  ")).toBe("a {\n    b\n  }");
  expect(fitPaste("one", "", "  ")).toBe("one");
});

const item = (name: string, from: number, to: number, children?: OutlineItem[]) =>
  ({
    name,
    kind: children ? "class" : "method",
    range: { start: { line: from, col: 0 }, end: { line: to, col: 1 } },
    selection: { start: { line: from, col: 0 }, end: { line: from, col: 1 } },
    children,
  }) as unknown as OutlineItem;

it("knows a member with its comment, and its neighbours", () => {
  const s = stateOf(
    "class A {\n  void a() {\n  }\n\n  // why\n  @Test\n  void b() {\n  }\n}",
    [0, 0],
  );
  const list = [item("A", 0, 8, [item("a", 1, 2), item("in a", 2, 2), item("b", 6, 7)])];
  expect(memberAt(s, list, 2)).toEqual({
    own: { first: 2, last: 3 },
    above: undefined,
    below: { first: 5, last: 8 },
  });
  expect(memberAt(s, list, 5)?.above).toEqual({ first: 2, last: 3 });
  // Inside a body it is a statement that moves.
  expect(memberAt(s, list, 8)).toBeNull();
});
