import { describe, expect, test } from "vitest";
import {
  askFromSearch,
  closePalette,
  closeSearch,
  openPicker,
  openSearch,
  paletteOpen,
  picker,
  searchOpen,
  searchTab,
  searchText,
  setSearchPane,
  setSearchStays,
  setSearchText,
} from "../core/palette";
import { hintParts } from "../shell/hintText";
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
  test("what a command asks is shown in the search, and leads back to it", () => {
    const ask = { title: "Theme", placeholder: "", items: () => [] };
    openSearch("commands", "theme");
    setSearchPane(true);
    askFromSearch(true);
    openPicker(ask);
    expect([picker()?.inside, searchOpen()]).toEqual([true, true]);
    closePalette(true);
    expect([picker(), searchOpen()]).toEqual([null, true]);
    // Without room, or answered later: on its own, and no is a way back.
    askFromSearch(true);
    closeSearch();
    openPicker(ask);
    expect([picker()?.inside, searchOpen()]).toEqual([false, false]);
    closePalette(true);
    expect(searchOpen()).toBe(true);
    closeSearch();
    // Asked from elsewhere it has nothing to do with the search.
    openPicker(ask);
    closePalette(true);
    expect(searchOpen()).toBe(false);
  });
  test("a search that stays leaves the keys to the app", () => {
    openSearch();
    expect(paletteOpen()).toBe(true);
    setSearchStays(true);
    expect(paletteOpen()).toBe(false);
    setSearchStays(false);
    closeSearch();
  });
  test("a hint in its parts", () => {
    expect(hintParts("Run Shop (⌃R)")).toEqual({ name: "Run Shop", keys: "⌃R", more: "" });
    expect(hintParts("Drop (a frame)\nMore")).toEqual({
      name: "Drop (a frame)",
      keys: "",
      more: "More",
    });
  });
  test("letters of kinds", () => {
    expect(badge("interface").letter).toBe("I");
    expect(badge("method").letter).toBe("m");
    expect(badge("data_class").letter).toBe("C");
  });
});
