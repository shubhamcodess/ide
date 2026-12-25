import { expect, test } from "vitest";
import { type Label, rowsOf, type Version } from "../editor/localHistory";

const v = (id: number, at: number, cause: string, more: Partial<Version> = {}): Version => ({
  id,
  path: "/w/A.java",
  at,
  cause,
  gone: false,
  size: 1,
  ...more,
});
const min = 60_000;

test("saves in a row are one, until it is opened", () => {
  const list = [v(5, 100 * min, "saved"), v(4, 98 * min, "saved"), v(3, 50 * min, "saved")];
  const rows = rowsOf(list, [], true, new Set());
  expect(rows.map((r) => r.id)).toEqual(["g4", "v3"]);
  expect(rowsOf(list, [], true, new Set(["g4"])).map((r) => r.id)).toEqual([
    "g4",
    "v5",
    "v4",
    "v3",
  ]);
  // More saves do not close it.
  const more = [v(6, 101 * min, "saved"), ...list];
  expect(rowsOf(more, [], true, new Set(["g4"]))).toHaveLength(5);
});

test("files of one action are one, and a label stands at its time", () => {
  const act = { action: "x", what: "Rename order" };
  const list = [
    v(4, 9, "changed", { ...act, path: "/w/B.java" }),
    v(3, 8, "changed", act),
    v(2, 5, "outside"),
    v(1, 5, "outside", { path: "/w/C.java" }),
  ];
  const label: Label = { id: 7, path: "/w", at: 6, name: "good" };
  expect(rowsOf(list, [label], false, new Set()).map((r) => r.id)).toEqual(["gx", "l7", "g1"]);
  expect(rowsOf([], [label], false, new Set())).toHaveLength(1);
});
