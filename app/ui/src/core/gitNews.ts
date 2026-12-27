/**
 * What is new on the server. While the window is in front, the server of the
 * project at hand is asked now and then, quietly: it never signs in, never
 * asks for a password and never says a word when it cannot (docs/adr/0113).
 */
import { createSignal } from "solid-js";
import type { Status } from "../editor/gitStatus";
import { setGitTick } from "../editor/state";
import { foundKey, isRefusal } from "./access";
import { savePref } from "./prefs";
import { call } from "./rpc";

export const MINUTES_KEY = "git.sync.minutes";
export const WAY_KEY = "git.sync.way";
export const MINUTES = [0, 5, 10, 30, 60];
export type Way = "rebase" | "merge";

const [minutes, setMinutes] = createSignal(10);
const [way, setWay] = createSignal<Way>("rebase");

export { minutes, way };
export function loadSync(everyMin: unknown, how: unknown) {
  setMinutes(typeof everyMin === "number" && everyMin >= 0 ? everyMin : 10);
  setWay(how === "merge" ? "merge" : "rebase");
}
export async function saveMinutes(n: number) {
  if (await savePref(MINUTES_KEY, n)) setMinutes(n);
}
export async function saveWay(w: Way) {
  if (await savePref(WAY_KEY, w)) setWay(w);
}

/** The repository of the open file, or the only one of the folder. */
export const [gitHere, setGitHere] = createSignal<Status | null>(null);

/** What goes on with the server, by repository: said in place of its button. */
export const [doing, setDoing] = createSignal<Record<string, string>>({});
export const doingOf = (root: string) => doing()[root] ?? "";

interface Asked {
  at: number;
  failed: boolean;
}
const [asked, setAsked] = createSignal<Record<string, Asked>>({});
export const askedOf = (root: string): Asked | undefined => asked()[root];
export const noteAsked = (root: string, failed = false) =>
  setAsked((all) => ({ ...all, [root]: { at: Date.now(), failed } }));

const going = new Map<string, Promise<boolean>>();
/** When a look that is under way is over. */
export const settled = (root: string) => going.get(root) ?? Promise.resolve(true);
/** Asks the server of one repository; false when it could not be asked. */
export function ask(root: string): Promise<boolean> {
  const now = going.get(root);
  if (now) return now;
  const job = call<{ updated?: number }>("git.fetch", { root, quiet: true }, 60_000)
    .then((r) => {
      const failed = isRefusal(r);
      noteAsked(root, failed);
      if (!failed) foundKey(r, root);
      if (r.updated) setGitTick((n) => n + 1);
      return !failed;
    })
    .catch(() => {
      noteAsked(root, true);
      return false;
    })
    .finally(() => going.delete(root));
  going.set(root, job);
  return job;
}

/** Long enough ago to ask again; a server that did not answer is left alone longer. */
export function due(a: Asked | undefined, every: number, now = Date.now()): boolean {
  if (!every) return false;
  if (!a) return true;
  return now - a.at >= every * 60_000 * (a.failed ? 3 : 1);
}
const inFront = () => document.visibilityState === "visible" && document.hasFocus();

/** Asks for those that are due, one after the other. */
export async function askDue(list: readonly Pick<Status, "root" | "upstream">[]) {
  for (const s of list)
    if (inFront() && s.upstream && due(askedOf(s.root), minutes())) await ask(s.root);
}

/** Clean projects that are looked after without being asked: more would be a lot of traffic. */
export const LOOKED_AFTER = 25;

/** Follows the project at hand; returns the stop. */
export function followNews(): () => void {
  const look = () => {
    const s = gitHere();
    if (s) void askDue([s]);
  };
  const timer = setInterval(look, 60_000);
  window.addEventListener("focus", look);
  return () => {
    clearInterval(timer);
    window.removeEventListener("focus", look);
  };
}
