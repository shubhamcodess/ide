import { describe, expect, it } from "vitest";
import { branchName, folders, PRESETS, readWork, rulesFrom } from "../editor/branchTree";

const rows = (names: string[], open: string[] | true = true) =>
  folders(
    names.map((name) => ({ name })),
    (k) => open === true || open.includes(k),
  ).map((r) => `${"  ".repeat(r.depth)}${r.label}${r.item ? "" : ` (${r.count})`}`);

describe("branches as folders", () => {
  it("groups by each part of the name and keeps the order", () => {
    expect(rows(["main", "feature/a", "fix/x", "feature/pay/b", "feature/pay/c"])).toEqual([
      "main",
      "feature (3)",
      "  a",
      "  pay (2)",
      "    b",
      "    c",
      "fix/x",
    ]);
    expect(rows(["feature/a", "feature/b"], [])).toEqual(["feature (2)"]);
  });
});

describe("branch names", () => {
  const rules = rulesFrom(null);
  it("reads the ticket and makes a plain name", () => {
    expect(readWork("abc-12: Fix the price!")).toEqual({
      ticket: "ABC-12",
      title: "Fix the price!",
    });
    expect(branchName(rules, "fix", "abc-12: Fix the price!")).toBe("fix/ABC-12-fix-the-price");
    expect(branchName(rules, "feature", "#42 Größe")).toBe("feature/42-grosse");
  });
  it("leaves no stray dashes when a part is missing", () => {
    expect(branchName(rules, "feature", "just words")).toBe("feature/just-words");
    expect(branchName(rules, "feature", "ABC-9")).toBe("feature/ABC-9");
    expect(branchName(rules, "feature", "  ")).toBe("");
    const trunk = PRESETS.find((p) => p.id === "trunk");
    expect(trunk && branchName(trunk.rules, "change", "ABC-9 a b")).toBe("ABC-9-a-b");
  });
});
