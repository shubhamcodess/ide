import { beforeEach, describe, expect, it } from "vitest";
import { closeView, findStack, openFolder, openView, type Workspace, ws } from "../core/layout";
import {
  choiceFrom,
  frontOf,
  GROUPS,
  groupOf,
  loadTools,
  stackFor,
  strip,
  type ToolGroup,
  toolsOf,
} from "../core/tools";
import { VIEW_TYPES } from "../views/registry";

const ids = () => strip().map((g) => g.id);
const group = (id: string) => GROUPS.find((g) => g.id === id) as ToolGroup;
const here = () => ws() as Workspace;
const typesIn = (stack: string) => {
  const w = here();
  return findStack(w.layout, stack)?.views.map((v) => w.views[v]?.type) ?? [];
};

describe("tools in their groups", () => {
  beforeEach(() => {
    loadTools(null);
    openFolder(`/pretend/${Math.random()}`);
  });

  it("have a home each, and only one", () => {
    const all = GROUPS.flatMap((g) => g.tools);
    expect(all.filter((t) => !VIEW_TYPES[t])).toEqual([]);
    expect(new Set(all).size).toBe(all.length);
  });

  it("are few icons, whatever there is", () => {
    expect(ids()).toEqual(["project", "git", "run", "checks", "shell", "code", "services"]);
    loadTools({ off: ["containers", "kube", "database", "kafka", "request"], own: ["tests"] });
    expect(ids()).toEqual(["project", "git", "run", "tests", "checks", "shell", "code"]);
    expect(groupOf("tests")?.tools).toEqual(["tests"]);
    expect(toolsOf(group("run"))).not.toContain("tests");
  });

  it("open where their group is, also when it was moved", () => {
    expect([stackFor("files"), stackFor("kube"), stackFor("log")]).toEqual([
      "left",
      "bottom",
      "bottom",
    ]);
    loadTools({ places: { services: { side: "right", group: "top" }, git: { side: "up" } } });
    openView("kafka", { singleton: true, where: "bottom" });
    expect(typesIn(stackFor("kafka") ?? "")).toContain("kafka");
    // A place that is none is not taken.
    expect(stackFor("changes")).toBe("left");
  });

  it("show up by themselves when there is something in them, and the panel folds after the last", () => {
    expect(toolsOf(group("checks"))).not.toContain("references");
    openView("references", { singleton: true, where: "bottom" });
    openView("run", { singleton: true, where: "bottom" });
    expect(toolsOf(group("checks"))).toContain("references");
    expect(frontOf(group("run"))).toBe("run");
    const run = Object.values(here().views).find((v) => v.type === "run");
    closeView(run?.id ?? "");
    // The other one is of another group: it does not jump in.
    expect(findStack(here().layout, "bottom")?.hidden).toBe(true);
  });

  it("read only what makes sense of what is stored", () => {
    expect(choiceFrom({ off: ["kube", "nothing", 3], own: "x" })).toEqual({
      off: ["kube"],
      own: [],
      places: {},
    });
  });
});
