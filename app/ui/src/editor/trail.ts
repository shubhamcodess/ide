/**
 * Where one was, for Back and Forward: not only places in the code, as the
 * jumps of goto.ts tell them, but also the tab one looked at, the session, and
 * the page of the agents. Each open folder has a trail of its own.
 */
import { batch, createEffect, createSignal, on, onCleanup, untrack } from "solid-js";
import { showWork } from "../core/agentPrefs";
import { chosen, followed, openAgents, openPage, page, select, session } from "../core/agents";
import { activate, canHide, folded, openView, stacks, type ViewInst, ws } from "../core/layout";
import { activeFile, activeSurface, cursor, setPendingGoto } from "./state";

export interface Place {
  root: string;
  path: string;
  line: number;
  col: number;
  /** The last line of what is meant, where it is to light up. */
  to?: number;
}
interface Spot {
  /** The agents had the window to themselves. */
  alone: boolean;
  page: ReturnType<typeof page>;
  chat: string;
  view?: Pick<ViewInst, "id" | "type" | "props">;
  at?: Place;
}
interface Trail {
  back: Spot[];
  forward: Spot[];
}

const LIMIT = 50;
/** Tabs that are the same when they are opened anew. */
const ANEW = ["settings", "estate"];
const NONE: Trail = { back: [], forward: [] };
const [trails, setTrails] = createSignal<Record<string, Trail>>({});
const mine = () => trails()[ws()?.id ?? ""] ?? NONE;
const put = (t: Trail) => setTrails((all) => ({ ...all, [ws()?.id ?? ""]: t }));
export const canBack = () => mine().back.length > 0;
export const canForward = () => mine().forward.length > 0;

export function placeHere(): Place | null {
  const f = activeFile();
  const c = cursor();
  return f && c ? { root: f.root, path: f.path, line: c.line, col: c.col } : null;
}
export function showPlace(p: Place) {
  const f = activeFile();
  const s = activeSurface();
  if (s && f && f.root === p.root && f.path === p.path) {
    s.gotoLine(p.line, p.col, p.to);
    return;
  }
  setPendingGoto(p);
  openView("editor", { props: { root: p.root, path: p.path } });
}

let last: Spot | undefined;
let lastIn = "";
/** The tab in the middle; a panel beside it is no place of its own. */
function viewNow(): Spot["view"] {
  const w = ws();
  if (!w) return undefined;
  const middle = stacks(w.layout).filter((s) => !canHide(w.layout, s.id));
  const s =
    middle.find((x) => x.id === w.focus) ??
    middle.find((x) => x.active && x.active === last?.view?.id) ??
    middle[0];
  const v = s?.active ? w.views[s.active] : undefined;
  return v && { id: v.id, type: v.type, props: v.props && { ...v.props } };
}
const now = (): Spot => ({ alone: folded(), page: page(), chat: chosen(), view: viewNow() });
const viewKey = (s: Spot) => (s.alone ? "" : JSON.stringify([s.view?.id, s.view?.props]));
const talkKey = (s: Spot) => JSON.stringify([s.alone, s.page, s.chat]);
const same = (a: Spot, b: Spot) => talkKey(a) === talkKey(b) && viewKey(a) === viewKey(b);
const empty = (s: Spot) => !s.alone && !s.view && !s.page && !s.chat;

/** What changed since the last look is one step, however many parts it had. */
function settle() {
  const id = ws()?.id ?? "";
  const was = last;
  const is = now();
  last = is;
  if (id !== lastIn || !was) {
    lastIn = id;
    return;
  }
  if (same(was, is) || empty(was)) return;
  // The editor that goes along with an agent takes nobody anywhere.
  if (followed() && talkKey(was) === talkKey(is)) return;
  const top = mine().back.at(-1);
  // A jump in the code has told it already, with its line.
  if (top && same(top, was)) return;
  put({ back: [...mine().back, was].slice(-LIMIT), forward: [] });
}

/** Before a jump: one comes back to just this line. */
export function leaving(at: Place) {
  settle();
  put({ back: [...mine().back, { ...now(), at }].slice(-LIMIT), forward: [] });
}

/** Whether there is still such a place, other than this one. */
function goes(to: Spot): boolean {
  if (to.chat && !session(to.chat)) return false;
  const is = now();
  if (same(to, is)) {
    const at = placeHere();
    return !!to.at && at?.line !== to.at.line;
  }
  if (to.alone || !to.view) return true;
  const { id, type, props } = to.view;
  return !!ws()?.views[id] || ANEW.includes(type) || !!props?.path;
}
function go(to: Spot) {
  const is = now();
  if (to.page !== is.page || to.chat !== is.chat || (to.alone && !is.alone)) {
    select(to.chat);
    if (to.page) openPage(to.page);
    else openAgents();
  }
  if (to.alone !== is.alone) showWork(!to.alone);
  if (to.alone) return;
  if (to.at) return showPlace(to.at);
  if (!to.view) return;
  const { id, type, props } = to.view;
  const there = ws()?.views[id];
  if (there && JSON.stringify(there.props) === JSON.stringify(props)) activate(id);
  else openView(type, ANEW.includes(type) ? { singleton: true } : { props });
}
function walk(from: "back" | "forward") {
  untrack(() => {
    settle();
    const rest = [...mine()[from]];
    let to = rest.pop();
    while (to && !goes(to)) to = rest.pop();
    const onto = from === "back" ? "forward" : "back";
    if (!to) return put({ ...mine(), [from]: rest });
    const here: Spot = { ...now(), at: folded() ? undefined : (placeHere() ?? undefined) };
    const t = { ...mine(), [from]: rest, [onto]: [...mine()[onto], here].slice(-LIMIT) };
    batch(() => {
      put(t);
      go(to);
    });
    last = now();
  });
}
export const goBack = () => walk("back");
export const goForward = () => walk("forward");

/** Looks where one goes, as long as the window's bar is there. */
export function watchTrail() {
  let soon: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      () => {
        const s = now();
        return `${ws()?.id} ${talkKey(s)} ${viewKey(s)}`;
      },
      () => {
        clearTimeout(soon);
        soon = setTimeout(() => untrack(settle), 0);
      },
    ),
  );
  // The side buttons of a mouse, as in every browser.
  const side = (e: MouseEvent) => {
    if (e.button !== 3 && e.button !== 4) return;
    e.preventDefault();
    if (e.type === "mouseup") walk(e.button === 3 ? "back" : "forward");
  };
  window.addEventListener("mousedown", side);
  window.addEventListener("mouseup", side);
  onCleanup(() => {
    clearTimeout(soon);
    window.removeEventListener("mousedown", side);
    window.removeEventListener("mouseup", side);
  });
}
