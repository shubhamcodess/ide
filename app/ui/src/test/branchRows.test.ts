import { describe, expect, test, vi } from "vitest";
import { type Branches, branchRows, placesOf } from "../editor/branches";

const one = (name: string, more = {}) => ({
  name,
  upstream: null,
  ahead: 0,
  behind: 0,
  upstream_gone: false,
  date: "",
  subject: "",
  worktree: null,
  current: false,
  ...more,
});
const far = (name: string) => ({ name, date: "", subject: "" });
const b: Branches = {
  local: [
    one("main", { upstream: "origin/main", current: true }),
    one("cents", { upstream: "origin/feature/pay/cents" }),
  ],
  remote: ["origin/main", "origin/feature/pay/cents", "origin/feature/pay/tax", "fork/main"].map(
    far,
  ),
};
const rows = (
  q: string,
  go = (_: string) => {},
  x = b,
  open = (_: string, first: boolean) => first,
) => branchRows(placesOf(x), q, open, () => {}, go);

describe("the branches of a repository", () => {
  test("stand in folders, here first and then each server", () => {
    expect(rows("").map((r) => `${"  ".repeat(r.depth ?? 0)}${r.label}`)).toEqual([
      "Local",
      "  main",
      "  cents",
      "origin",
      "  main",
      "  feature",
      "    pay",
      "      cents",
      "      tax",
      "fork",
      "  main",
    ]);
  });
  test("are found in every place, whole names, words in any order", () => {
    expect(rows("tax feat").map((r) => [r.group, r.label])).toEqual([
      ["origin", "feature/pay/tax"],
    ]);
    expect(rows("main").map((r) => r.group)).toEqual(["Local", "origin", "fork"]);
  });
  test("what is here already is switched to, not made again", () => {
    const go = vi.fn();
    for (const r of rows("pay", go)) r.run();
    expect(go.mock.calls).toEqual([["cents"], ["origin/feature/pay/tax"]]);
    expect(rows("main").map((r) => !!r.disabled)).toEqual([true, true, true]);
  });
  test("a great many begin closed, and of one folder only so many are drawn", () => {
    const many = {
      ...b,
      remote: Array.from({ length: 900 }, (_, i) => far(`origin/${i < 500 ? `f/${i}` : i}`)),
    };
    const all = rows("", undefined, many);
    expect(all.find((r) => r.label === "f")?.open).toBe(false);
    expect(all.at(-1)?.label).toBe("200 more, type to find them");
    expect(all.length).toBeLessThan(220);
    expect(rows("f/499", undefined, many)[0]?.label).toBe("f/499");
  });
});
