/**
 * Where the tools live (D-249). Each belongs to a group, and a group is one
 * icon at a window edge: its tools are the tabs of its panel. The person can
 * switch tools off, give one an icon of its own, and move a group elsewhere.
 * A new tool joins a group here and needs no room on the strips.
 */
import { createSignal } from "solid-js";
import type { IconName } from "../kit/icons";
import { VIEW_TYPES } from "../views/registry";
import { agentsOpen, showAgents } from "./agentPrefs";
import { type DockPlace, moveView, openView, placing, ws } from "./layout";
import { savePref } from "./prefs";

export interface ToolGroup {
  id: string;
  title: string;
  icon: IconName;
  place: DockPlace;
  tools: string[];
}
export const GROUPS: ToolGroup[] = [
  {
    id: "agents",
    title: "Agents",
    icon: "agent",
    place: { side: "left", group: "top" },
    tools: ["agents"],
  },
  {
    id: "project",
    title: "Project",
    icon: "folder",
    place: { side: "left", group: "top" },
    tools: ["files", "find", "bookmarks"],
  },
  {
    id: "git",
    title: "Git",
    icon: "branch",
    place: { side: "left", group: "top" },
    tools: ["changes", "pulls", "review"],
  },
  {
    id: "run",
    title: "Run and test",
    icon: "play",
    place: { side: "left", group: "bottom" },
    tools: ["run", "debugger", "tests", "coverage", "performance"],
  },
  {
    id: "services",
    title: "Services",
    icon: "services",
    place: { side: "left", group: "bottom" },
    tools: ["containers", "kube", "kafka"],
  },
  {
    id: "log",
    title: "Git log",
    icon: "commit",
    place: { side: "left", group: "bottom" },
    tools: ["log"],
  },
  {
    id: "activity",
    title: "Agent activity",
    icon: "activity",
    place: { side: "left", group: "bottom" },
    tools: ["activity"],
  },
  {
    id: "mcp",
    title: "MCP servers",
    icon: "cable",
    place: { side: "left", group: "bottom" },
    tools: ["mcp"],
  },
  {
    id: "checks",
    title: "Problems",
    icon: "alert",
    place: { side: "left", group: "bottom" },
    tools: ["problems", "todo", "holes", "references", "hierarchy", "refactoring"],
  },
  {
    id: "shell",
    title: "Terminal",
    icon: "terminal",
    place: { side: "left", group: "bottom" },
    tools: ["terminal"],
  },
  {
    id: "structure",
    title: "Structure",
    icon: "outline",
    place: { side: "right", group: "top" },
    tools: ["structure"],
  },
  {
    id: "spring",
    title: "Spring",
    icon: "bean",
    place: { side: "right", group: "bottom" },
    tools: ["spring"],
  },
  {
    id: "build",
    title: "Maven and Gradle",
    icon: "hammer",
    place: { side: "right", group: "top" },
    tools: ["build"],
  },
  {
    id: "database",
    title: "Database",
    icon: "database",
    place: { side: "right", group: "bottom" },
    tools: ["database"],
  },
  {
    id: "request",
    title: "HTTP requests",
    icon: "send",
    place: { side: "right", group: "bottom" },
    tools: ["request"],
  },
];
/** These show themselves when there is something in them. */
const LATER = new Set(["coverage", "references", "refactoring", "hierarchy", "review"]);

export interface ToolChoice {
  /** Tools that are switched off. */
  off: string[];
  /** Tools with an icon of their own. */
  own: string[];
  /** Groups, and tools with their own icon, that were moved. */
  places: Record<string, DockPlace>;
}
const NONE: ToolChoice = { off: [], own: [], places: {} };
/** Kept here as well, so that the strips do not change after the first paint. */
const KEPT = "ui.tools";

const known = (x: unknown) =>
  Array.isArray(x) ? x.filter((t): t is string => typeof t === "string" && t in VIEW_TYPES) : [];
const isPlace = (p: unknown): p is DockPlace => {
  const at = p as Partial<DockPlace> | null;
  return /^(left|right)$/.test(at?.side ?? "") && /^(top|bottom)$/.test(at?.group ?? "");
};
/** What is stored, as far as it makes sense. */
export function choiceFrom(v: unknown): ToolChoice {
  const x = (v ?? {}) as Partial<Record<keyof ToolChoice, unknown>>;
  const places = Object.entries((x.places ?? {}) as object).filter(([, p]) => isPlace(p));
  return { off: known(x.off), own: known(x.own), places: Object.fromEntries(places) };
}
function kept(): unknown {
  try {
    return JSON.parse(localStorage.getItem(KEPT) ?? "null");
  } catch {
    return null;
  }
}
const [choice, setChoice] = createSignal<ToolChoice>(choiceFrom(kept()));

export { choice };
export function loadTools(v: unknown) {
  const next = choiceFrom(v);
  localStorage.setItem(KEPT, JSON.stringify(next));
  setChoice(next);
  if (next.off.includes("agents")) showAgents(false);
}
async function save(next: ToolChoice) {
  const before = choice();
  loadTools(next);
  if (!(await savePref("ui.tools", next))) loadTools(before);
}

export const isOn = (type: string) => !choice().off.includes(type);
export const hasOwn = (type: string) => choice().own.includes(type);
const flip = (list: string[], x: string, on: boolean) =>
  on ? [...new Set([...list, x])] : list.filter((y) => y !== x);
export const switchTool = (type: string, on: boolean) =>
  save({ ...choice(), off: flip(choice().off, type, !on) });
export const giveIcon = (type: string, own: boolean) =>
  save({ ...choice(), own: flip(choice().own, type, own) });
export const resetTools = () => save(NONE);

const homeOf = (type: string) => GROUPS.find((g) => g.tools.includes(type));
/** The group whose panel a tool is in; one with its own icon is alone in it. */
export function groupOf(type: string): ToolGroup | undefined {
  const g = homeOf(type);
  const t = VIEW_TYPES[type];
  if (!g || !t || !hasOwn(type)) return g;
  return { id: type, title: t.title, icon: t.icon, place: placeOf(g), tools: [type] };
}
export function placeOf(g: ToolGroup): DockPlace {
  const at = choice().places[g.id] ?? g.place;
  // The agents are always the first icon, at whichever side.
  return g.id === "agents" ? { ...at, group: "top" } : at;
}

/** The tools of a group that have a tab: switched on, and with something to show. */
export function toolsOf(g: ToolGroup): string[] {
  return g.tools.filter(
    (t) => isOn(t) && (g.id === t || !hasOwn(t)) && (!LATER.has(t) || isOpen(t)),
  );
}
export const isOpen = (type: string) =>
  type === "agents" ? agentsOpen() : Object.values(ws()?.views ?? {}).some((v) => v.type === type);

/** The icons at the edges: groups with a tool in them, then tools of their own. */
export function strip(): ToolGroup[] {
  const own = choice().own.filter((t) => isOn(t) || isOpen(t));
  return GROUPS.flatMap((g) => {
    const mine = own.filter((t) => g.tools.includes(t)).flatMap((t) => groupOf(t) ?? []);
    const there = g.tools.some((t) => !hasOwn(t) && (isOn(t) ? !LATER.has(t) : isOpen(t)));
    return there ? [g, ...mine] : mine;
  });
}

/**
 * The stack a tool opens in: the lower half of an edge opens in the tray, the
 * upper half beside its icon. One group is one panel, never two.
 */
export function stackFor(type: string): string | undefined {
  const g = groupOf(type);
  if (!g) return undefined;
  const place = placeOf(g);
  return place.group === "bottom" ? "bottom" : place.side;
}
placing.stack = stackFor;
placing.together = (a, b) => groupOf(a)?.id === groupOf(b)?.id;

/** Moves an icon, and what is open of it along. */
export async function moveGroup(id: string, place: DockPlace) {
  await save({ ...choice(), places: { ...choice().places, [id]: place } });
  for (const v of Object.values(ws()?.views ?? {})) {
    const to = groupOf(v.type)?.id === id ? stackFor(v.type) : undefined;
    if (to) moveView(v.id, to);
  }
}

/** The tool of each group that was in front last. */
const last = new Map<string, string>();
export const wasFront = (type: string) => {
  const g = groupOf(type);
  if (g) last.set(g.id, type);
};
export function frontOf(g: ToolGroup): string {
  const was = last.get(g.id);
  if (was && g.tools.includes(was) && (isOpen(was) || isOn(was))) return was;
  return g.tools.find(isOpen) ?? toolsOf(g)[0] ?? g.tools[0] ?? "";
}
/** What the sessions and the conversation take of the window, with the panel at the left. */
const AGENTS_TAKE = 80 + 220 + 440 + 260;
export function openTool(type: string) {
  // The agents have a place of the window, not a tab in a panel.
  if (type === "agents") return showAgents(true, AGENTS_TAKE);
  if (type === "terminal" && !isOpen(type)) {
    void import("../editor/terminal").then((m) => m.newTerminal());
    return;
  }
  openView(type, { singleton: true, where: stackFor(type) ?? VIEW_TYPES[type]?.home });
}
