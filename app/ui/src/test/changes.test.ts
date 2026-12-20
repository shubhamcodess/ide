import { expect, it } from "vitest";
import { type Changed, changeWord, staged } from "../views/changes";

it("tells what is staged and what happened to a file", () => {
  const f = (index: string, worktree: string, more: Partial<Changed> = {}): Changed => ({
    path: "a",
    index,
    worktree,
    untracked: false,
    conflicted: false,
    ...more,
  });
  expect(
    [f("M", "."), f("M", "M"), f(".", "M"), f("?", "?", { untracked: true })].map(staged),
  ).toEqual(["all", "part", "none", "none"]);
  expect(
    [
      f("A", "."),
      f(".", "D"),
      f("?", "?", { untracked: true }),
      f("U", "U", { conflicted: true }),
    ].map(changeWord),
  ).toEqual(["added", "deleted", "new", "in conflict"]);
});
