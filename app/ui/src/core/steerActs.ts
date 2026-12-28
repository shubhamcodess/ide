/**
 * What an order does in the window (northstar U7m, a trial): looks, moves and
 * opens, no more. Each says what it did, and most how it is taken back.
 */

import { activeFile, activeSurface } from "../editor/state";
import { canBack, canForward, goBack, goForward, placeHere, showPlace } from "../editor/trail";
import { treeHere } from "../views/newFile";
import { VIEW_TYPES } from "../views/registry";
import { agentsOpen, showAgents, showWork, workShown } from "./agentPrefs";
import { frontIn, openView, tuck, ws } from "./layout";
import { closeSearch, openSearch } from "./palette";
import { type Area, lastPart, type Order, resolve, type Seen, type Spot } from "./steerRules";
import { isOpen, openTool, stackFor } from "./tools";
import { boxes, type Into } from "./voice";

export interface Result {
  text: string;
  bad?: boolean;
  /** More than one is meant: which? */
  ask?: Spot[];
  undo?: () => unknown;
}
export interface Agent {
  write: (box: () => Into) => Result;
  send: () => Result;
}

/** The open folder, as the paths of the rules begin there. */
export const base = () => (ws()?.root ?? "").replace(/[\\/]+$/, "");

/** What the last order was about, and where one scrolls. */
let last: Spot | undefined;
let area: Area = "code";
/** A file on its way to the screen. */
let opening = "";
export function forget() {
  last = undefined;
  opening = "";
  area = "code";
}

const no = (text: string): Result => ({ text, bad: true });

/** Waits for the window, no longer than one would. */
async function until<T>(
  look: () => T | undefined | false | null,
  ms = 4000,
): Promise<T | undefined> {
  const by = performance.now() + ms;
  for (;;) {
    const x = look();
    if (x) return x;
    if (performance.now() > by) return undefined;
    await new Promise((r) => setTimeout(r, 30));
  }
}
const tree = () => {
  const t = treeHere();
  return t && t.root.replace(/[\\/]+$/, "") === base() ? t : undefined;
};

export function seenNow(files: string[], folders: string[], choices: number): Seen {
  const t = tree();
  const on = t?.chosen()[0];
  const f = activeFile();
  const here = f && `${f.root.replace(/[\\/]+$/, "")}/${f.path}`;
  return {
    rows: t?.rows() ?? [],
    on:
      on ??
      (here?.startsWith(`${base()}/`)
        ? { path: here.slice(base().length + 1), dir: false }
        : undefined),
    last,
    files,
    folders,
    choices,
  };
}

/** What can be scrolled there: the largest one that shows. */
function box(at: Area): HTMLElement | undefined {
  const which = {
    files: ".tree[role=tree]",
    code: ".desk-main .cm-scroller",
    agents: ".agent-steps",
  };
  return [...document.querySelectorAll<HTMLElement>(which[at])]
    .filter((e) => e.clientHeight > 40 && e.getClientRects().length)
    .sort((a, b) => b.clientHeight * b.clientWidth - a.clientHeight * a.clientWidth)[0];
}
function scroll(o: Order): Result {
  const at = o.where ?? area;
  const el = box(at) ?? (o.where ? undefined : (box("code") ?? box("files") ?? box("agents")));
  if (!el) return no("There is nothing to scroll");
  area = at;
  const was = el.scrollTop;
  const step = el.clientHeight * (o.far ?? 0.8);
  el.scrollTop =
    o.way === "top"
      ? 0
      : o.way === "bottom"
        ? el.scrollHeight
        : was + (o.way === "up" ? -step : step);
  if (Math.abs(el.scrollTop - was) < 1)
    return {
      text: o.way === "up" || o.way === "top" ? "Already at the top" : "Already at the end",
    };
  return {
    text: o.way === "top" || o.way === "bottom" ? `To the ${o.way}` : `Scrolled ${o.way}`,
    undo: () => {
      el.scrollTop = was;
    },
  };
}

const title = (type: string) => VIEW_TYPES[type]?.title ?? type;
const inFront = (type: string) =>
  type === "agents" ? agentsOpen() : isOpen(type) && frontIn(stackFor(type) ?? "") === type;
function hide(type: string): Result {
  if (type === "search") {
    closeSearch();
    return { text: "Search closed" };
  }
  if (!inFront(type)) return { text: `${title(type)} is not open` };
  // Out of sight, not ended: a terminal goes on.
  if (type === "agents") showAgents(false);
  else tuck(stackFor(type) ?? "", true);
  return { text: `${title(type)} closed`, undo: () => openTool(type) };
}
function panel(type: string): Result {
  if (type !== "agents" && !workShown()) showWork(true);
  const was = inFront(type);
  openTool(type);
  return { text: title(type), undo: was ? undefined : () => void hide(type) };
}

async function spot(o: Order, s: Spot): Promise<Result> {
  if (!workShown()) showWork(true);
  if (!s.dir) {
    const before = placeHere();
    openView("editor", { props: { root: ws()?.root ?? "", path: s.path } });
    opening = `${base()}/${s.path}`;
    last = s;
    area = "code";
    return {
      text: lastPart(s.path),
      undo: () => (before ? showPlace(before) : canBack() && goBack()),
    };
  }
  if (!tree()) openTool("files");
  const t = await until(tree);
  if (!t) return no("The files are not shown");
  area = "files";
  last = s;
  const name = lastPart(s.path);
  if (o.what === "folder") {
    const was = t.chosen()[0]?.path;
    await t.select([s.path]);
    return { text: name, undo: was ? () => t.select([was]) : undefined };
  }
  const open = o.what !== "collapse";
  await t.fold(s.path, open);
  return { text: `${name} ${open ? "opened" : "closed"}`, undo: () => t.fold(s.path, !open) };
}

async function line(n: number): Promise<Result> {
  const same = (a: string, b: string) => a.replaceAll("\\", "/") === b.replaceAll("\\", "/");
  const s = await until(
    () => {
      const x = activeSurface();
      return x && (!opening || same(x.file, opening)) ? x : undefined;
    },
    opening ? 4000 : 0,
  );
  if (!s) return no(opening ? "The file did not open in time" : "Open a file first");
  const before = placeHere();
  s.gotoLine(n);
  area = "code";
  const at = s.at().line + 1;
  return {
    text: at === n ? `Line ${n}` : `Line ${at}, the last one`,
    undo: before ? () => showPlace(before) : undefined,
  };
}

/** Does one order; `chosen` is the one picked where several were meant. */
export async function act(o: Order, seen: Seen, agent: Agent, chosen?: Spot): Promise<Result> {
  switch (o.what) {
    case "folder":
    case "expand":
    case "collapse":
    case "file": {
      const list = chosen ? [chosen] : resolve(o, seen);
      const [s] = list;
      if (!s)
        return no(
          o.name
            ? `No ${o.what === "file" ? "file" : "folder"} like ${o.name}`
            : `Which ${o.what === "file" ? "file" : "folder"}? Say its name`,
        );
      return list.length > 1 ? { text: "", ask: list } : spot(o, s);
    }
    case "panel":
      if (o.where) area = o.where;
      return panel(o.id ?? "");
    case "hide":
      return hide(o.id ?? "");
    case "scroll":
      return scroll(o);
    case "line":
      return line(o.n ?? 1);
    case "back":
    case "forward": {
      const can = o.what === "back" ? canBack() : canForward();
      if (!can) return no(`There is nothing to go ${o.what} to`);
      opening = "";
      (o.what === "back" ? goBack : goForward)();
      return { text: o.what === "back" ? "Back" : "Forward" };
    }
    case "find":
      openSearch("all", o.id ?? "");
      return { text: `Search for ${o.id}`, undo: closeSearch };
    case "agent":
    case "talk": {
      const was = agentsOpen();
      const a = await import("./agents");
      a.openAgents();
      area = "agents";
      if (o.what === "agent")
        return { text: "Agents", undo: was ? undefined : () => showAgents(false) };
      const id = a.chosen();
      const b = await until(() => boxes.get(id));
      return b ? agent.write(() => (boxes.get(id) ?? b)()) : no("There is no box to write in");
    }
    case "send":
      return agent.send();
    case "stop":
      return { text: "Steering. Say stop listening to end" };
    default:
      return no("This cannot be done by voice yet");
  }
}
