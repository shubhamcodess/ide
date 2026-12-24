import { describe, expect, test } from "vitest";
import { closeSearch, openSearch, searchTab, searchText, setSearchText } from "../core/palette";
import { badge, type Group, type Hit, mixed } from "../shell/searchRows";

const hit = (label: string, group: Group, path?: string): Hit => ({
  id: `${group}:${label}`,
  label,
  hits: [],
  group,
  file: group === "Files" ? path : undefined,
  at: path ? { root: "/w", path } : undefined,
  run: () => {},
});

describe("the search window", () => {
  test("a few of each, and a class is not its file again", () => {
    const g = mixed(
      [
        { group: "Classes", hits: [hit("Order", "Classes", "a/Order.java")] },
        {
          group: "Files",
          hits: [
            hit("Order.java", "Files", "a/Order.java"),
            hit("order.sql", "Files", "db/order.sql"),
            hit("orders.md", "Files", "orders.md"),
          ],
        },
        { group: "Text", hits: [] },
      ],
      "ord",
      { Files: 1 },
    );
    expect(g.map((x) => [x.group, x.hits.map((h) => h.label), x.more])).toEqual([
      ["Classes", ["Order"], 0],
      ["Files", ["order.sql"], 1],
    ]);
  });
  test("the group with the very name comes first", () => {
    const g = mixed(
      [
        { group: "Classes", hits: [hit("PomReader", "Classes", "a/PomReader.java")] },
        { group: "Files", hits: [hit("pom.xml", "Files", "pom.xml")] },
      ],
      "pom",
      {},
    );
    expect(g[0]?.group).toBe("Files");
  });
  test("it opens as it was left", () => {
    openSearch("text", "needle");
    closeSearch();
    openSearch();
    expect([searchTab(), searchText()]).toEqual(["text", "needle"]);
    setSearchText("");
    openSearch("files");
    expect(searchTab()).toBe("files");
    closeSearch();
  });
  test("letters of kinds", () => {
    expect(badge("interface").letter).toBe("I");
    expect(badge("method").letter).toBe("m");
    expect(badge("data_class").letter).toBe("C");
  });
});
