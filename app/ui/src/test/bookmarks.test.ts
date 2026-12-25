import { expect, it } from "vitest";
import { type Bookmark, bookmarksFrom, refind, stepFrom, toggled } from "../core/bookmarks";
import { withSpot } from "../core/recent";

const at = (line: number, more: Partial<Bookmark> = {}): Bookmark => ({
  root: "/r",
  path: "A.java",
  line,
  text: `line ${line}`,
  ...more,
});

it("is put on a line and taken away again", () => {
  const one = toggled([], at(3));
  expect(one).toHaveLength(1);
  expect(toggled(one, at(3))).toEqual([]);
  // A key moves to where it is given last.
  const keyed = toggled(toggled([], at(3, { key: "1" })), at(9, { key: "1" }));
  expect(keyed.map((b) => b.line)).toEqual([9]);
  expect(toggled(one, at(3, { key: "2" }))[0]?.key).toBe("2");
});

it("finds its line again in a file that changed", () => {
  expect(refind(["a", "b", "", "line 2"], at(2))).toBe(4);
  expect(refind(["a", "line 2"], at(2))).toBe(2);
  expect(refind(["a"], at(2))).toBe(1);
});

it("goes from one to the next, around the end", () => {
  const list = [at(9), at(3), at(1, { path: "B.java" })];
  const from = { root: "/r", path: "A.java", line: 5 };
  expect(stepFrom(list, from, 1)?.line).toBe(9);
  expect(stepFrom(list, from, -1)?.line).toBe(3);
  expect(stepFrom(list, { ...from, path: "B.java" }, 1)?.line).toBe(3);
  expect(stepFrom(list, { ...from, line: 3 }, 1)?.line).toBe(9);
  expect(stepFrom([], from, 1)).toBeNull();
});

it("reads only what is one", () => {
  expect(bookmarksFrom([at(1, { key: "x" }), { root: "/r" }, null, 3])).toEqual([at(1)]);
  expect(bookmarksFrom("no")).toEqual([]);
});

it("places close to each other are one", () => {
  const s = (line: number, edited = false) => ({ root: "/r", path: "A", line, text: "x", edited });
  const list = withSpot(withSpot(withSpot([], s(10, true)), s(100)), s(12));
  expect(list.map((x) => [x.line, x.edited])).toEqual([
    [12, true],
    [100, false],
  ]);
});
