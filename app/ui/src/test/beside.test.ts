import { beforeEach, describe, expect, it } from "vitest";
import {
  agentsOpen,
  centreAway,
  hideFiles,
  showAgents,
  showWork,
  slim,
  workShown,
} from "../core/agentPrefs";
import {
  fillWindow,
  openFolder,
  openView,
  shutCentre,
  stacks,
  toggleStack,
  type Workspace,
  ws,
} from "../core/layout";
import { loadTools } from "../core/tools";
import { visible } from "../shell/Layout";

const here = () => ws() as Workspace;
const seen = () =>
  stacks(here().layout)
    .filter((s) => visible(s, here()))
    .map((s) => s.id);
const file = (path: string) => openView("editor", { props: { root: here().root ?? "", path } });

describe("a tool beside the agents", () => {
  beforeEach(() => {
    loadTools(null);
    showAgents(false);
    openFolder(`/pretend/${Math.random()}`);
    showAgents(true);
  });

  it("stands alone while no file is open", () => {
    expect(seen()).toEqual(["left"]);
    expect(slim(here())).toBe(true);
    file("A.java");
    expect(seen()).toEqual(["left", "main"]);
    expect(slim(here())).toBe(false);
  });

  it("without the agents the middle says what to do next", () => {
    showAgents(false);
    expect(seen()).toEqual(["left", "main"]);
  });

  it("files are put away, and come back with the next one or by the button", () => {
    file("A.java");
    hideFiles();
    expect(seen()).toEqual(["left"]);
    shutCentre(false);
    expect(seen()).toEqual(["left", "main"]);
    hideFiles();
    file("B.java");
    expect(seen()).toEqual(["left", "main"]);
    // The panel goes: the files are what is left, and nothing stays hidden.
    hideFiles();
    toggleStack("left");
    expect(seen()).toEqual(["main"]);
    toggleStack("left");
    expect(seen()).toEqual(["left", "main"]);
  });

  it("with nothing left the agents have the room, and the panel comes back", () => {
    toggleStack("left");
    expect([workShown(), agentsOpen()]).toEqual([false, true]);
    toggleStack("left");
    expect([workShown(), seen()]).toEqual([true, ["left"]]);
    file("A.java");
    toggleStack("left");
    expect(workShown()).toBe(true);
    hideFiles();
    expect(workShown()).toBe(false);
  });

  it("asked for with nothing open, the work begins with the project", () => {
    toggleStack("left");
    expect(workShown()).toBe(false);
    showWork(true);
    expect([workShown(), seen()]).toEqual([true, ["left"]]);
  });

  it("a panel below, or one that fills the window, has the room", () => {
    openView("terminal", { where: "bottom" });
    expect(centreAway(here())).toBe(true);
    expect(slim(here())).toBe(false);
    toggleStack("bottom");
    expect(slim(here())).toBe(true);
    fillWindow("left");
    expect(slim(here())).toBe(false);
  });
});
