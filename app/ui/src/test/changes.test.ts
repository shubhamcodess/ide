import { expect, it } from "vitest";
import type { Changed } from "../editor/gitStatus";
import { changeWord, groupsOf } from "../views/changes";
import { staged } from "../views/commitBox";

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

it("groups files, with build output apart", () => {
  const f = (path: string, more: Partial<Changed> = {}): Changed => ({
    path,
    index: ".",
    worktree: "M",
    untracked: false,
    conflicted: false,
    ...more,
  });
  const got = groupsOf([
    f("src/A.java"),
    f("svc/target/classes/A.class", { untracked: true }),
    f("src/B.java", { untracked: true }),
    f("src/target.txt", { untracked: true }),
    f("build/tracked.txt"),
  ]);
  expect(got.map((g) => [g.id, g.files.map((x) => x.path)])).toEqual([
    ["changed", ["src/A.java", "build/tracked.txt"]],
    ["new", ["src/B.java", "src/target.txt"]],
    ["build", ["svc/target/classes/A.class"]],
  ]);
});
