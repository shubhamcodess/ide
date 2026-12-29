/**
 * Organisations and projects as folders on this computer (ADR-0067): what a
 * folder holds, opening it the way it is meant, the ones opened before, and
 * clones on their way.
 */
import { createSignal } from "solid-js";
import { type Refusal, refused } from "./access";
import { openFolder, state, switchWorkspace, ws } from "./layout";
import { notify } from "./notify";
import { pickFolder } from "./os";
import { call } from "./rpc";

export interface ProjectAt {
  name: string;
  path: string;
  /** What builds it: Maven, Gradle, Node… */
  build: string | null;
  git: boolean;
}
export interface Look {
  kind: "project" | "organisation" | "group" | "plain" | "empty" | "missing";
  path: string;
  name: string;
  projects: ProjectAt[];
  /** Folders with projects inside. */
  groups: { name: string; path: string; projects: number }[];
}
export const look = (path: string) => call<Look>("folder.look", { path }, 30_000);

/** What the open folder holds; null until it was looked at. */
export const [here, setHere] = createSignal<Look | null>(null);
export const holds = () => {
  const h = here();
  return h && h.path === ws()?.root ? h : null;
};
/** Projects can be added: everything but a folder that is one project. */
export const takesProjects = () => !!ws()?.root && holds()?.kind !== "project";

export const say = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
/** In a few words, what a folder is. */
export function sayLook(l: Pick<Look, "kind" | "projects">): string {
  if (l.kind === "missing") return "not there any more";
  if (l.kind === "project") return [l.projects[0]?.build, "project"].filter(Boolean).join(" ");
  return l.projects.length ? say(l.projects.length, "project") : "no projects yet";
}
/** `~/Development/acme` in place of the whole path. */
export const tidy = (path: string) =>
  path.replace(/^(?:\/(?:Users|home)\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)(?=[\\/]|$)/, "~");
export const lastPart = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
export const joined = (folder: string, name: string) => {
  const by = /^[A-Za-z]:\\|^\\\\/.test(folder) ? "\\" : "/";
  return `${folder.replace(/[\\/]+$/, "")}${by}${name}`;
};

// --- opened before ----------------------------------------------------------

export interface Before {
  root: string;
  name: string;
  at: number;
}
const BEFORE = "ui.folders.before";
const KEPT = 12;
const readBefore = (): Before[] => {
  try {
    const l = JSON.parse(localStorage.getItem(BEFORE) ?? "[]");
    return Array.isArray(l) ? l.filter((x) => typeof x?.root === "string" && x.name) : [];
  } catch {
    return [];
  }
};
export const [before, setBefore] = createSignal(readBefore());
const keep = (l: Before[]) => {
  setBefore(l);
  localStorage.setItem(BEFORE, JSON.stringify(l));
};
/** Newest first, each folder once. */
export const remembered = (l: Before[], b: Before) =>
  [b, ...l.filter((x) => x.root !== b.root)].slice(0, KEPT);
export const remember = (root: string, name: string) =>
  keep(remembered(before(), { root, name, at: Date.now() }));
export const forget = (root: string) => keep(before().filter((x) => x.root !== root));
/** Opened before and not open now. */
export const closedBefore = () =>
  before().filter((b) => !state.workspaces.some((w) => w.root === b.root));

// --- the dialog ---------------------------------------------------------------

export interface Org {
  name: string;
  root: string;
  /** A workspace the daemon keeps, from before organisations were folders. */
  space?: string;
}
export type Sheet =
  | { kind: "new"; after?: (o: Org) => void }
  | { kind: "add"; org: Org; fresh?: boolean }
  | { kind: "choose"; look: Look };
export const [sheet, setSheet] = createSignal<Sheet | null>(null);

const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Opens a folder: at once when it is clear what it is, else after one question. */
export async function openPlace(path: string) {
  try {
    const l = await look(path);
    if (l.kind === "missing") {
      const known = before().some((b) => b.root === path);
      notify({
        kind: "error",
        text: `${tidy(path)} is not there any more.`,
        actions: known ? [{ label: "Take it off the list", run: () => forget(path) }] : undefined,
      });
    } else if (l.kind === "group") setSheet({ kind: "choose", look: l });
    else openFolder(path);
  } catch (e) {
    notify({ kind: "error", text: `Cannot open ${tidy(path)}: ${text(e)}` });
  }
}
/** Several folders at once, the first one in front. */
export function openEach(paths: string[]) {
  for (const p of paths) openFolder(p);
  const first = state.workspaces.find((w) => w.root === paths[0]);
  if (first) switchWorkspace(first.id);
}

export const orgHere = (): Org | null => {
  const w = ws();
  return w?.root && takesProjects() ? { name: w.name, root: w.root, space: w.space } : null;
};
export function addProject(org = orgHere()) {
  if (org) setSheet({ kind: "add", org });
  else setSheet({ kind: "new" });
}

// --- clones -------------------------------------------------------------------

export interface Cloning {
  id: number;
  into: string;
  url: string;
  name: string;
  since: number;
  failed?: string;
}
export const [clones, setClones] = createSignal<Cloning[]>([]);
/** Counts up when a project came into a folder. */
export const [arrived, setArrived] = createSignal(0);
let ids = 0;
/** The name an address gives its folder. */
export const nameFrom = (url: string) => {
  const t = url.trim().replace(/^git clone\s+/, "");
  const page = t.match(
    /^https?:\/\/[^/]+\/(?:[^/]+\/)+?([^/?#]+)\/(?:-|tree|blob|pulls?|issues|commits?)(?:\/|$)/,
  );
  const last =
    page?.[1] ??
    t
      .replace(/[?#].*$/, "")
      .replace(/\/+$/, "")
      .split(/[/:\\]/)
      .pop() ??
    "";
  return last.replace(/\.git$/, "");
};
export const dropClone = (id: number) => setClones(clones().filter((c) => c.id !== id));

/** Clones into an organisation while the person goes on; true once it is there. */
export async function clone(org: Org, url: string, branch?: string): Promise<boolean> {
  const mine: Cloning = {
    id: ++ids,
    into: org.root,
    url,
    name: nameFrom(url),
    since: Date.now(),
  };
  setClones([...clones().filter((c) => !(c.into === org.root && c.url === url)), mine]);
  try {
    const r = await call<Refusal | { path: string; name: string }>(
      "project.clone",
      { into: org.root, url, branch },
      3_600_000,
    );
    if ("blocked" in r) {
      dropClone(mine.id);
      refused(r, {}, () => void clone(org, url, branch));
      return false;
    }
    dropClone(mine.id);
    setArrived(arrived() + 1);
    return true;
  } catch (e) {
    setClones(clones().map((c) => (c.id === mine.id ? { ...c, failed: text(e) } : c)));
    return false;
  }
}

/** Moves a folder of this computer into an organisation, after saying so. */
export async function bringFolder(org: Org): Promise<boolean> {
  const path = await pickFolder();
  if (!path) return false;
  try {
    const r = await call<{ path: string; name: string }>(
      "project.move",
      { into: org.root, path },
      60_000,
    );
    setArrived(arrived() + 1);
    notify({
      kind: "success",
      text: `${r.name} is in ${org.name} now.`,
      actions: [
        {
          label: "Move it back",
          run: () => {
            const from = path.replace(/[\\/][^\\/]*[\\/]?$/, "") || "/";
            void call("project.move", { into: from, path: r.path }, 60_000).then(
              () => setArrived(arrived() + 1),
              (e) => notify({ kind: "error", text: text(e) }),
            );
          },
        },
      ],
    });
    return true;
  } catch (e) {
    notify({ kind: "error", text: `Not moved: ${text(e)}.` });
    return false;
  }
}
