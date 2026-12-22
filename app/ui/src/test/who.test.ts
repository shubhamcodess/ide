import { RangeSet, Text } from "@codemirror/state";
import { GutterMarker } from "@codemirror/view";
import { expect, it } from "vitest";
import { carryNotes } from "../editor/annotate";
import { compares, dropCompare, keepCompare } from "../editor/compares";
import { linesBefore, methodAt } from "../editor/history";
import { niceTop, startOf, stepsOf } from "../editor/timeline";
import { ages, authorsOf, pageOf, refsIn, ticketPage } from "../editor/whoText";

it("finds pull requests and tickets in a message", () => {
  expect(refsIn("PAY-12: fix the total (#34)\n\nUTF-8 and SHA-256, see x-PAY-9")).toEqual({
    pulls: [34],
    tickets: ["PAY-12"],
  });
  expect(refsIn("Merge pull request #7 from a/b").pulls).toEqual([7]);
  expect(refsIn("See merge request pay/core!9").pulls).toEqual([9]);
  expect(refsIn("Closes #5").pulls).toEqual([]);
});

it("knows where a server shows a pull request, and opens tickets on the web only", () => {
  expect(pageOf("https://github.com/a/b", "pull", 3)).toBe("https://github.com/a/b/pull/3");
  expect(pageOf("https://gitlab.x.example/a/b", "pull", 3)).toBe(
    "https://gitlab.x.example/a/b/-/merge_requests/3",
  );
  expect(ticketPage("https://t.example/browse/{ticket}", "PAY-1")).toBe(
    "https://t.example/browse/PAY-1",
  );
  expect(ticketPage("javascript:{ticket}", "PAY-1")).toBeNull();
  expect(ticketPage(undefined, "PAY-1")).toBeNull();
});

it("tints by age among the file's commits and names authors by lines", () => {
  expect([...ages([30, 10, 20, 10])]).toEqual([
    [10, 0],
    [20, 3],
    [30, 5],
  ]);
  expect(ages([5]).get(5)).toBe(0);
  const line = (who: string, time: number) => ({ who, time, sha: `${who}${time}` });
  const a = authorsOf([line("a", 9), line("b", 1), line("b", 2)]);
  expect([a.names, a.last?.sha]).toEqual([["b", "a"], "a9"]);
});

it("keeps notes on lines that stayed, wherever they went", () => {
  const m = new (class extends GutterMarker {})();
  const old = Text.of(["a", "b", "c", "d"]);
  const set = RangeSet.of([0, 1, 2, 3].map((i) => m.range(old.line(i + 1).from)));
  const now = Text.of(["new", "a", "B", "d", "e"]);
  const lines: string[] = [];
  for (const i = carryNotes(set, old, now).iter(); i.value; i.next())
    lines.push(now.lineAt(i.from).text);
  expect(lines).toEqual(["a", "d"]);
});

it("asks for lines as they are in the last commit", () => {
  const old = "a\nb\nc\nd\n";
  expect(linesBefore(old, old, 2, 3)).toEqual({ from: 2, to: 3 });
  // Two lines typed above.
  expect(linesBefore(old, `x\ny\n${old}`, 4, 5)).toEqual({ from: 2, to: 3 });
  // A changed line stands for the one it was.
  expect(linesBefore(old, "a\nB\nc\nd\n", 2, 2)).toEqual({ from: 2, to: 2 });
  // Only new lines.
  expect(linesBefore(old, "a\nx\nb\nc\nd\n", 2, 2)).toBeNull();
  // A line taken out inside the selection.
  expect(linesBefore(old, "a\nc\nd\n", 1, 2)).toEqual({ from: 1, to: 3 });
  // What changed after the selection is none of its business.
  expect(linesBefore(old, "a\nb\nc\nD\n", 1, 2)).toEqual({ from: 1, to: 2 });
  expect(linesBefore(old, old, 4, 5)).toEqual({ from: 4, to: 4 });
});

it("finds the innermost method", () => {
  const at = (kind: string, name: string, from: number, to: number, children = []) =>
    ({
      kind,
      name,
      range: { start: { line: from, col: 0 }, end: { line: to, col: 0 } },
      children,
    }) as never;
  const tree = [
    at("class", "A", 0, 20, [at("method", "m", 2, 9), at("field", "f", 11, 11)] as never),
  ];
  expect(methodAt(tree, 5)?.name).toBe("m");
  expect(methodAt(tree, 11)).toBeNull();
});

it("fills the time between commits with empty steps", () => {
  const at = (y: number, m: number, d: number) => new Date(y, m, d, 12).getTime();
  const c = (ms: number) => ({ time: ms / 1000, added: 2, removed: 1 });
  const days = stepsOf([c(at(2026, 2, 27)), c(at(2026, 2, 30))], at(2026, 2, 31));
  expect([days.size, days.steps.map((s) => s.commits)]).toEqual(["day", [1, 0, 0, 1, 0]]);
  const months = stepsOf([c(at(2024, 0, 31)), c(at(2026, 2, 1))], at(2026, 2, 31));
  expect([months.size, months.steps.length, months.steps.at(-1)?.commits]).toEqual([
    "month",
    27,
    1,
  ]);
  expect(startOf("week", at(2026, 11, 20)).getDate()).toBe(14);
  expect(stepsOf([]).steps).toEqual([]);
  expect([3, 17, 41, 1000, 1001].map(niceTop)).toEqual([4, 20, 50, 1000, 2000]);
});

it("keeps each comparison once", () => {
  keepCompare("/r", { from: "main", to: "x" });
  keepCompare("/r", { from: "main", to: "" });
  keepCompare("/r", { from: "main", to: "x" });
  expect(compares()["/r"]?.map((c) => c.to)).toEqual(["", "x"]);
  dropCompare("/r", { from: "main", to: "x" });
  dropCompare("/r", { from: "main", to: "" });
  expect(compares()["/r"]).toBeUndefined();
});
