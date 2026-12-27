import { describe, expect, it } from "vitest";
import { barFrom, barShows, loadBar } from "../core/statusBar";
import { beyondFile, crumbsOf, hideFor } from "../shell/wayTo";

describe("the way to a file", () => {
  it("goes from the repository over its folders to the file", () => {
    expect(crumbsOf("/work/shop/", "src/main/A.java").map((c) => [c.name, c.path, c.kind])).toEqual(
      [
        ["shop", "", "root"],
        ["src", "src", "folder"],
        ["main", "src/main", "folder"],
        ["A.java", "src/main/A.java", "file"],
      ],
    );
    expect(crumbsOf("C:\\work\\shop", "Till.kt")[0]?.name).toBe("shop");
  });
  it("says a class with the name of its file once", () => {
    const names = (file: string) => beyondFile(file, [{ name: "Till" }, { name: "pay" }]);
    expect(names("Till.kt")).toEqual([{ name: "pay" }]);
    expect(names("Shop.kt").length).toBe(2);
  });
  it("hides only as many folders as it must", () => {
    expect(hideFor([30, 40, 50], 0, 20)).toBe(0);
    expect(hideFor([30, 40, 50], 10, 20)).toBe(1);
    expect(hideFor([30, 40, 50], 30, 20)).toBe(2);
    expect(hideFor([30, 40, 50], 500, 20)).toBe(3);
  });
});

describe("what the bottom bar shows", () => {
  it("keeps what makes sense and has a default for the rest", () => {
    expect(barFrom({ author: true, path: "yes", other: true })).toEqual({ author: true });
    loadBar({ author: true, bell: false });
    expect([barShows("author"), barShows("bell"), barShows("path")]).toEqual([true, false, true]);
    loadBar(null);
    expect(barShows("author")).toBe(false);
  });
});
