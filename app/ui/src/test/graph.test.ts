import { describe, expect, it } from "vitest";
import { graphRows, type LogCommit, refsOf } from "../editor/graph";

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
