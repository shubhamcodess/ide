import { expect, it } from "vitest";
import {
  type Action,
  changedFrom,
  comingOf,
  moveRow,
  type PlanRow,
  problemOf,
  todoOf,
} from "../editor/rebasePlan";

const row = (sha: string, action: Action = "pick", message?: string): PlanRow => ({
  sha,
  subject: `do ${sha}`,
  author: "",
  date: "",
  action,
  message,
});

it("gives git the oldest first and joins into the one below", () => {
  const rows = [
    row("d", "squash"),
    row("c", "fixup"),
    row("b", "reword", "Better\n\nWhy."),
    row("a"),
  ];
  expect(todoOf(rows).map((t) => `${t.action} ${t.sha}`)).toEqual([
    "pick a",
    "reword b",
    "fixup c",
    "squash d",
  ]);
  expect(comingOf(rows)).toEqual([
    { sha: "b", subject: "Better", of: 3, stops: false },
    { sha: "a", subject: "do a", of: 1, stops: false },
  ]);
});

it("joins over a commit that is left out", () => {
  expect(comingOf([row("c", "fixup"), row("b", "drop"), row("a")])).toEqual([
    { sha: "a", subject: "do a", of: 2, stops: false },
  ]);
});

it("says what is in the way", () => {
  expect(problemOf([row("b"), row("a", "squash")])).toContain("oldest");
  expect(problemOf([row("b", "fixup"), row("a", "drop")])).toContain("oldest");
  expect(problemOf([row("a", "drop")])).toContain("left out");
  expect(problemOf([row("a", "reword", " ")])).toContain("no message");
  expect(problemOf([row("b", "fixup"), row("a")])).toBe("");
});

it("moves rows and knows whether anything changed", () => {
  const rows = [row("c"), row("b"), row("a")];
  expect(moveRow(rows, 0, 2).map((r) => r.sha)).toEqual(["b", "a", "c"]);
  expect(moveRow(rows, 0, -1)).toBe(rows);
  expect(changedFrom(rows, ["c", "b", "a"])).toBe(false);
  expect(changedFrom(moveRow(rows, 0, 1), ["c", "b", "a"])).toBe(true);
});
