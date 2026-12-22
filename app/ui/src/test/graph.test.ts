import { describe, expect, it } from "vitest";
import { fits, type RepoAt } from "../editor/branches";
import { byFolder, graphRows, type LogCommit, refsOf } from "../editor/graph";
import { tailOf } from "../kit/Mid";

const c = (sha: string, parents: string[], col: number, parent_cols: number[]): LogCommit => ({
  sha,
  parents,
  col,
  parent_cols,
  author: "",
  email: "",
  date: "",
  subject: sha,
});

describe("log graph", () => {
  it("draws a merge out and back in", () => {
    const g = graphRows([
      c("m", ["a", "b"], 0, [0, 1]),
      c("b", ["r"], 1, [1]),
      c("a", ["r"], 0, [1]),
      c("r", [], 1, []),
    ]);
    expect(g[0]).toEqual({
      up: [],
      down: [
        [0, 0],
        [0, 1],
      ],
      width: 2,
    });
    // `b` in column 1, `a` still waiting in column 0.
    expect(g[1]?.up).toEqual([
      [0, 0],
      [1, 1],
    ]);
    expect(g[2]?.down).toEqual([
      [1, 1],
      [0, 1],
    ]);
    expect(g[3]).toEqual({ up: [[1, 1]], down: [], width: 2 });
  });
  it("reads refs", () => {
    expect(refsOf(["HEAD -> feature/a", "origin/main", "origin/HEAD", "tag: v1", "fix/b"])).toEqual(
      [
        { name: "feature/a", kind: "head" },
        { name: "origin/main", kind: "remote" },
        { name: "v1", kind: "tag" },
        { name: "fix/b", kind: "branch" },
      ],
    );
  });
});

it("puts changed files under their folders", () => {
  const files = ["b/x/2.java", "README.md", "a/1.java", "b/x/1.java"].map((path) => ({ path }));
  expect(byFolder(files).map((g) => [g.dir, g.files.length])).toEqual([
    ["", 1],
    ["a", 1],
    ["b/x", 2],
  ]);
});

it("finds repositories by the words typed, loosely only when nothing holds them", () => {
  const r = (org: string, name: string): RepoAt => ({
    path: name,
    name,
    org,
    branch: "main",
    dirty: false,
  });
  const all = [r("git.example/payments", "job-front"), r("git.example/platform", "invoice-export")];
  expect(fits(all, "export").map((x) => x.name)).toEqual(["invoice-export"]);
  expect(fits(all, "payments").map((x) => x.name)).toEqual(["job-front"]);
  expect(fits(all, "invxp").map((x) => x.name)).toEqual(["invoice-export"]);
});

it("keeps the end of a long name, from a word border", () => {
  expect(tailOf("orders")).toBe("");
  expect(tailOf("CBS-platform-ordermicroservice-core-sql")).toBe("-core-sql");
  expect(tailOf("CBS-platform-ordermicroservice-invoice-export")).toBe("-invoice-export");
  expect(tailOf("a".repeat(40))).toBe("a".repeat(12));
});
