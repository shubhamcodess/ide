import { describe, expect, it } from "vitest";
import { kindStands, reaches, sayWhom, ticked } from "../core/whom";

const all = [
  { id: "claude", vendor: "claude" },
  { id: "work", vendor: "claude" },
  { id: "copilot", vendor: "copilot" },
];
describe("for which agents something is", () => {
  it("is everyone, a kind, or single accounts", () => {
    expect(reaches([], "work", "claude")).toBe(true);
    expect(reaches(["kind:claude"], "work", "claude")).toBe(true);
    expect(reaches(["claude"], "work", "claude")).toBe(false);
    expect(kindStands(["claude"], "claude", all)).toBe("some");
    expect(kindStands(["claude"], "copilot", all)).toBe("none");
  });
  it("keeps a whole kind as one, and never becomes nobody", () => {
    expect(ticked([], { kind: "claude" }, false, all)).toEqual(["kind:copilot"]);
    expect(ticked([], { kind: "claude", id: "work" }, false, all)).toEqual([
      "kind:copilot",
      "claude",
    ]);
    expect(ticked(["claude"], { kind: "claude", id: "work" }, true, all)).toEqual(["kind:claude"]);
    expect(ticked(["kind:copilot"], { kind: "claude" }, true, all)).toEqual([]);
    expect(ticked(["kind:copilot"], { kind: "copilot" }, false, all)).toBeNull();
    // An account that is not here now is not forgotten.
    expect(ticked(["gone", "claude"], { kind: "copilot" }, true, all)).toEqual([
      "kind:copilot",
      "claude",
      "gone",
    ]);
  });
  it("is said in a few words", () => {
    const say = (w: object) =>
      sayWhom(
        w,
        (k) => k.toUpperCase(),
        (a) => a,
        (p) => p.slice(1),
      );
    expect(say({})).toBe("");
    expect(say({ agents: ["kind:copilot", "work"], projects: ["/shop"] })).toBe(
      "Only COPILOT, work, only in shop",
    );
    expect(say({ projects: ["/shop"] })).toBe("Only in shop");
  });
});
