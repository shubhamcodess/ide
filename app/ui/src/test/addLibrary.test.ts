import { describe, expect, it, vi } from "vitest";
import { versionRows } from "../editor/addLibrary";
import { isBuildFile } from "../editor/buildFile";

const v = {
  versions: [
    { version: "7.0-RC1", finished: false, here: false },
    { version: "6.1", finished: true, here: true },
    { version: "6.0", finished: true, here: false },
  ],
  managed: { version: "6.0", by: "boot-parent 3.1" },
};

describe("the versions of a library", () => {
  it("puts what a parent gives first, then releases, then previews", () => {
    const pick = vi.fn();
    const rows = versionRows(v, true, "", pick);
    expect(rows.map((r) => r.label)).toEqual([
      "6.0, given by boot-parent 3.1",
      "6.1",
      "6.0",
      "7.0-RC1",
    ]);
    rows[0]?.run();
    expect(pick).toHaveBeenCalledWith(null);
    rows[1]?.run();
    expect(pick).toHaveBeenLastCalledWith("6.1");
  });
  it("takes a typed version, and none in Gradle", () => {
    expect(versionRows({ versions: [], managed: null }, true, "1.2", () => {})[0]?.label).toBe(
      "Use version 1.2",
    );
    expect(versionRows(v, false, "", () => {}).at(-1)?.label).toBe("No version");
  });
  it("knows a pom", () => {
    expect([
      isBuildFile("pom.xml"),
      isBuildFile("a/pom.xml"),
      isBuildFile("web-6.0.pom"),
      isBuildFile("a.xml"),
    ]).toEqual([true, true, true, false]);
  });
});
