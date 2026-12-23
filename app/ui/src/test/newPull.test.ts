import { describe, expect, it } from "vitest";
import { baseOf, branchOf, firstWords, titleOf } from "../core/newPull";
import type { Branches, Local } from "../editor/branches";
import { PRESETS } from "../editor/branchTree";

const local = (name: string, more: Partial<Local> = {}): Local => ({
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
const has = (...list: Local[]): Branches => ({ local: list, remote: [], default: "main" });

describe("a new pull request", () => {
  it("starts from the branch here, not from the default one", () => {
    const b = has(local("main"), local("a", { current: true }), local("b", { mine: true }));
    expect(branchOf(b)?.name).toBe("a");
    expect(branchOf(b, "b")?.name).toBe("b");
    const on = has(
      local("main", { current: true, mine: true }),
      local("done", { mine: true, merged: true }),
      local("work", { mine: true }),
    );
    expect(branchOf(on)?.name).toBe("work");
  });

  it("goes where the rules start its kind from, if the server has that", () => {
    const flow = PRESETS.find((p) => p.id === "gitflow")?.rules;
    if (!flow) throw new Error("no preset");
    expect(baseOf("feature/x", flow, ["main", "develop"], "main")).toBe("develop");
    expect(baseOf("feature/x", flow, ["main"], "main")).toBe("main");
    expect(baseOf("x", flow, ["main", "develop"], "main")).toBe("main");
  });

  it("finds its first words in the commit, or in the branch", () => {
    expect(titleOf("feature/abc-12-fix-the-price")).toBe("ABC-12 Fix the price");
    const one = firstWords("b", [{ subject: "Fix it" }], "Fix it\n\nBecause\n", "## Why\n");
    expect(one).toEqual({ title: "Fix it", body: "Because\n\n## Why" });
    const two = [{ subject: "second" }, { subject: "first" }];
    expect(firstWords("fix-it", two, "", "").body).toBe("- first\n- second");
    expect(firstWords("fix-it", two, "", "## Why")).toEqual({ title: "Fix it", body: "## Why" });
  });
});
