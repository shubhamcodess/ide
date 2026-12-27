import { expect, it } from "vitest";
import { due } from "../core/gitNews";
import { hint, inTheWay, nextStep, standing } from "../core/gitNext";
import type { Status } from "../editor/gitStatus";

const at = (more: Partial<Status> = {}): Status => ({
  root: "/w/shop",
  branch: "main",
  upstream: "origin/main",
  ahead: 0,
  behind: 0,
  files: [],
  ...more,
});
const file = { path: "a", index: ".", worktree: "M", untracked: false, conflicted: false };

it("knows the one next step with the server", () => {
  const step = (more: Partial<Status>) => {
    const s = nextStep(at(more));
    return s && `${s.do}: ${s.label}`;
  };
  expect(step({})).toBeUndefined();
  expect(step({ ahead: 2 })).toBe("push: Push 2");
  expect(step({ behind: 1 })).toBe("pull: Pull 1");
  expect(step({ ahead: 2, behind: 1 })).toBe("sync: Sync ↓1 ↑2");
  expect(step({ upstream: null })).toBe("publish: Publish");
  // One's own changed commits are not pulled back in.
  expect(step({ ahead: 1, behind: 1, rewritten: true })).toBe("replace: Replace…");
  // Nothing to press where nothing can be done.
  for (const s of [
    { upstream: null, remote: false },
    { gone: true },
    { branch: null, ahead: 3 },
    { state: "rebase", ahead: 1, behind: 1 },
  ])
    expect(step(s)).toBeUndefined();
});

it("says where a branch stands in words", () => {
  expect(standing(at())).toBe("in step with the server");
  expect(standing(at({ ahead: 2, behind: 1 }))).toBe("1 newer, 2 to push");
  expect(standing(at({ upstream: null }))).toBe("only on this computer");
  expect(standing(at({ upstream: null, remote: false }))).toBe("has no server");
  expect(standing(at({ gone: true }))).toBe("its branch on the server was removed");
  expect(standing(at({ state: "merge" }))).toBe("merge half way");
});

it("tells what to do from here", () => {
  const say = (s: Partial<Status>, ticked = 0, message = false) =>
    hint(at(s), { ticked, message, amend: false });
  expect(say({})).toBe("Nothing to commit or to push.");
  expect(say({ ahead: 2 })).toBe("Everything is committed: 2 to push.");
  expect(say({ files: [file] })).toBe("Tick files for this commit.");
  expect(say({ files: [file] }, 1)).toBe("1 file ticked: say what changed.");
  expect(say({ files: [file] }, 1, true)).toBe("1 file ready to commit.");
  expect(say({ files: [file], behind: 2 }, 1, true)).toContain("2 commits more");
  expect(say({ files: [{ ...file, conflicted: true }] })).toContain("conflict");
});

it("reads which files are in the way of a pull", () => {
  expect(
    inTheWay(
      "error: Your local changes to the following files would be overwritten by merge:\n\tsrc/A.java\n\tB.kt\nPlease commit your changes or stash them before you merge.\nAborting",
    ),
  ).toEqual(["src/A.java", "B.kt"]);
  expect(inTheWay("fatal: no such remote")).toEqual([]);
});

it("asks a server again after a while, a silent one later", () => {
  const now = 100 * 60_000;
  const ago = (min: number, failed = false) => ({ at: now - min * 60_000, failed });
  expect(due(undefined, 10, now)).toBe(true);
  expect(due(undefined, 0, now)).toBe(false);
  expect(due(ago(9), 10, now)).toBe(false);
  expect(due(ago(10), 10, now)).toBe(true);
  expect(due(ago(20, true), 10, now)).toBe(false);
  expect(due(ago(30, true), 10, now)).toBe(true);
});
