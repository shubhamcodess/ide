/**
 * Sessions of every organisation in one list: whose a session is, which of them
 * the list shows, and the way to the place one of them works in.
 */
import { createSignal } from "solid-js";
import { isHere, select, under } from "./agents";
import type { Session } from "./agentText";
import { state, switchWorkspace, ws } from "./layout";
import { before, lastPart, openPlace } from "./places";

export interface OrgAt {
  root: string;
  name: string;
}
/** The folder it lies in: the nearest one that is open, else one opened before, else its own. */
export function orgFrom(root: string, open: readonly OrgAt[], was: readonly OrgAt[]): OrgAt {
  const near = (list: readonly OrgAt[]) =>
    list
      .filter((o) => under(root, o.root))
      .sort((a, b) => b.root.length - a.root.length)
      .at(0);
  return near(open) ?? near(was) ?? { root, name: lastPart(root) };
}
const opened = (): OrgAt[] =>
  state.workspaces.flatMap((w) => (w.root ? [{ root: w.root, name: w.name }] : []));
export const orgOf = (s: Pick<Session, "root">): OrgAt => orgFrom(s.root, opened(), before());

/** Sessions of elsewhere by whose they are, the one used last first. */
export function elsewhere(list: readonly Session[]): (OrgAt & { list: Session[] })[] {
  const out = new Map<string, OrgAt & { list: Session[]; used: number }>();
  for (const s of list) {
    if (isHere(s)) continue;
    const o = orgOf(s);
    const is = out.get(o.root) ?? { ...o, list: [], used: 0 };
    is.list.push(s);
    is.used = Math.max(is.used, s.used);
    out.set(o.root, is);
  }
  return [...out.values()].sort((a, b) => b.used - a.used);
}

/** Which sessions the list shows: `*` for all, "" for the open folder, or the folder of one other. */
const ONLY = "agents.only";
const [usual, setUsual] = createSignal(localStorage.getItem(ONLY) === "here" ? "" : "*");
/** One other organisation is chosen for as long as one stays where one is. */
const [other, setOther] = createSignal<{ at?: string; root: string }>();
export const whose = () => {
  const o = other();
  return o && o.at === ws()?.id ? o.root : usual();
};
export function setWhose(v: string) {
  const plain = v === "*" || v === "";
  setOther(plain ? undefined : { at: ws()?.id, root: v });
  if (!plain) return;
  setUsual(v);
  if (v) localStorage.removeItem(ONLY);
  else localStorage.setItem(ONLY, "here");
}

/** Goes to the organisation of a session, and on with it there. */
export async function goToOrg(s: Session) {
  const o = orgOf(s);
  const open = state.workspaces.find((w) => w.root === o.root);
  if (open) switchWorkspace(open.id);
  else await openPlace(o.root);
  if (ws()?.root === o.root) select(s.chat);
}
