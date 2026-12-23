import { describe, expect, it } from "vitest";
import { type ReviewFile, touched } from "./review";

const file = (path: string, status: ReviewFile["status"]): ReviewFile => ({
  path,
  old_path: null,
  status,
  viewed: false,
  since: false,
  risky: false,
});

describe("the files a pull request touches", () => {
  const t = touched("/w", [
    file("src/a/A.java", "modified"),
    file("src/b/New.java", "added"),
    file("src/old/deep/Gone.java", "deleted"),
  ]);

  it("marks them and the folders above", () => {
    expect(t.mark("src/b/New.java")).toBe("new");
    expect(t.mark("src/a/A.java")).toBe("changed");
    expect(t.mark("src")).toBe("changed");
    expect(t.mark("README.md")).toBeUndefined();
    expect(t.has("src/a")).toBe(true);
    expect(t.has("src/other")).toBe(false);
  });

  it("knows what is no longer on disk, folder by folder", () => {
    expect(t.gone.get("src")).toEqual([{ name: "old", dir: true }]);
    expect(t.gone.get("src/old/deep")).toEqual([{ name: "Gone.java", dir: false }]);
    expect(t.gone.get("src/a")).toBeUndefined();
    expect(t.folders).toContain("src/old/deep");
  });
});
