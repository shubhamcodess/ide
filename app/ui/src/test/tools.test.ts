import { beforeEach, describe, expect, it } from "vitest";
import {
  closeView,
  fillWindow,
  findStack,
  openFolder,
  openView,
  shows,
  stacks,
  toggleStack,
  type Workspace,
  ws,
} from "../core/layout";
import {
  choiceFrom,
  frontOf,
  GROUPS,
  groupOf,
  loadTools,
  placeOf,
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
    expect(ids()).toEqual([
      ...[
        "agents",
        "project",
        "git",
        "run",
        "services",
        "log",
        "activity",
        "mcp",
        "checks",
        "shell",
      ],
      ...["structure", "spring", "build", "database", "request"],
    ]);
    loadTools({ off: ["containers", "kube", "kafka", "database", "request"], own: ["tests"] });
    expect(ids()).toEqual([
      ...["agents", "project", "git", "run", "tests", "log", "activity", "mcp", "checks", "shell"],
      ...["structure", "spring", "build"],
    ]);
    expect(groupOf("tests")?.tools).toEqual(["tests"]);
    expect(toolsOf(group("run"))).not.toContain("tests");
  });

  it("have the agents first, wherever one moves them", () => {
    loadTools({ places: { agents: { side: "left", group: "bottom" } } });
    expect(ids()[0]).toBe("agents");
    expect(placeOf(group("agents"))).toEqual({ side: "left", group: "top" });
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
    expect(GROUPS.flatMap((g) => new Set(g.tools.map(stackFor)).size)).toEqual(GROUPS.map(() => 1));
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

  it("fill the window and give it back as it was", () => {
    const seen = () =>
      stacks(here().layout)
        .filter((x) => x.views.length > 0 && shows(here(), x))
        .map((x) => x.id);
    openView("editor", { props: { root: "/pretend", path: "A.java" }, where: "main" });
    openView("kube", { singleton: true });
    openView("structure", { singleton: true });
    const all = seen();
    expect(all).toEqual(["left", "main", "right", "bottom"]);
    // The centre: the panels go, and the same ones come back.
    toggleStack("right");
    fillWindow("main");
    expect(seen()).toEqual(["main"]);
    fillWindow("main");
    expect(seen()).toEqual(["left", "main", "bottom"]);
    // A panel covers everything until something else is asked for.
    fillWindow("bottom");
    expect(seen()).toEqual(["bottom"]);
    openView("kafka", { singleton: true });
    expect(seen()).toEqual(["bottom"]);
    openView("editor", { props: { root: "/pretend", path: "B.kt" }, where: "main" });
    expect(seen()).toEqual(["left", "main", "bottom"]);
    // Put away while it fills the window, the window is not empty.
    fillWindow("bottom");
    toggleStack("bottom");
    expect(seen()).toEqual(["left", "main"]);
    toggleStack("bottom");
    expect(seen()).toEqual(["left", "main", "bottom"]);
    fillWindow("bottom");
    toggleStack("left");
    expect(seen()).toEqual(["left", "main", "bottom"]);
  });

  it("bring back only what filling the window sent away", () => {
    const seen = () =>
      stacks(here().layout)
        .filter((x) => x.views.length > 0 && shows(here(), x))
        .map((x) => x.id);
    openView("editor", { props: { root: "/pretend", path: "A.java" }, where: "main" });
    openView("kube", { singleton: true });
    for (const id of seen()) if (id !== "main") toggleStack(id);
    // With nothing beside it, a panel that was open long ago stays closed.
    fillWindow("main");
    fillWindow("main");
    expect(seen()).toEqual(["main"]);
    toggleStack("bottom");
    for (const id of ["main", "bottom"]) {
      fillWindow(id);
      expect(seen()).toEqual([id]);
      fillWindow(id);
      expect(seen()).toEqual(["main", "bottom"]);
    }
    toggleStack("bottom");
    toggleStack("left");
    fillWindow("main");
    fillWindow("main");
    expect(seen()).toEqual(["left", "main"]);
    toggleStack("left");
    fillWindow("main");
    expect(seen()).toEqual(["main"]);
  });

  it("read only what makes sense of what is stored", () => {
    expect(choiceFrom({ off: ["kube", "nothing", 3], own: "x" })).toEqual({
      off: ["kube"],
      own: [],
      places: {},
    });
  });
});
