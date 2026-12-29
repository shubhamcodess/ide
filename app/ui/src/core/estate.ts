/** Workspaces, repositories and the catalog, as the daemon knows them (U3). */

import { createSignal } from "solid-js";
import { openFolder, state } from "./layout";
import { call } from "./rpc";
import { has } from "./wild";

export interface Space {
  id: string;
  name: string;
  root: string;
  repos?: number;
}
export interface Checkout {
  branch: string | null;
  path: string;
  linked: boolean;
  status: {
    exists?: boolean;
    error?: string;
    branch?: string | null;
    ahead?: number;
    behind?: number;
    staged?: number;
    unstaged?: number;
    untracked?: number;
    conflicted?: number;
    dirty?: boolean;
    unpushed?: number;
  };
}
export interface RepoState {
  repo: string;
  /** Where it is on a server: host and organisation. */
  host?: string | null;
  owner?: string | null;
  worktrees: Checkout[];
  stashes?: number | null;
  last_fetch?: number | null;
}
export interface CatalogRepo {
  full_name: string;
  owner: string;
  name: string;
  default_branch: string;
  topics: string[];
  archived: boolean;
  pushed_at: string | null;
  language: string | null;
  pinned: boolean;
  tags: string[];
  cloned: boolean;
}
export interface Source {
  id: string;
  api_base: string;
  signed_in: boolean;
  repos: number;
}

export const [spaces, setSpaces] = createSignal<Space[]>([]);
export async function loadSpaces(): Promise<Space[]> {
  const list = await call<Space[]>("workspace.list", {});
  setSpaces(list);
  return list;
}

export async function createSpace(name: string): Promise<Space> {
  const made = await call<Space>("workspace.create", { name });
  await loadSpaces();
  return made;
}

/** Shows a workspace of the daemon; its whole context (tabs, layout, dock) comes back. */
export function openSpace(s: Space) {
  openFolder(s.root, { name: s.name, space: s.id });
  void call("workspace.switch", { id: s.id }).catch(() => {});
}

/** The daemon's workspace behind an open one, if it is not a plain folder. */
export const spaceOf = (id: string) => state.workspaces.find((w) => w.id === id)?.space;

/** What a checkout needs, in words; empty when there is nothing to do. */
export function needs(c: Checkout, stashes = 0): { text: string; tone: "warn" | "danger" | "" }[] {
  const s = c.status;
  if (s.exists === false) return [{ text: "missing on disk", tone: "danger" }];
  if (s.error) return [{ text: s.error, tone: "danger" }];
  const out: { text: string; tone: "warn" | "danger" | "" }[] = [];
  const n = (s.staged ?? 0) + (s.unstaged ?? 0) + (s.untracked ?? 0);
  if (s.conflicted) out.push({ text: `${s.conflicted} in conflict`, tone: "danger" });
  if (n) out.push({ text: `${n} changed`, tone: "warn" });
  if (s.ahead || s.unpushed) out.push({ text: `${s.ahead || s.unpushed} to push`, tone: "" });
  if (s.behind) out.push({ text: `${s.behind} behind`, tone: "" });
  if (stashes) out.push({ text: `${stashes} stashed`, tone: "" });
  return out;
}

/** "3 h ago" from epoch seconds or an RFC 3339 time. */
export function ago(t: number | string | null | undefined, now = Date.now()): string {
  if (t == null) return "";
  const ms = typeof t === "number" ? t * 1000 : Date.parse(t);
  const s = Math.max(0, (now - ms) / 1000);
  if (!Number.isFinite(s)) return "";
  if (s < 90) return "just now";
  if (s < 5400) return `${Math.round(s / 60)} min ago`;
  if (s < 129_600) return `${Math.round(s / 3600)} h ago`;
  if (s < 5_184_000) return `${Math.round(s / 86_400)} days ago`;
  if (s < 63_072_000) return `${Math.round(s / 2_592_000)} months ago`;
  return `${Math.round(s / 31_536_000)} years ago`;
}

export interface CatalogFilter {
  text: string;
  owner: string | null;
  language: string | null;
  archived: boolean;
}

/** Every word must be somewhere in the name, topics or tags; pinned ones stay first. */
export function filterCatalog(list: CatalogRepo[], f: CatalogFilter): CatalogRepo[] {
  const words = f.text.toLowerCase().split(/\s+/).filter(Boolean);
  return list.filter((r) => {
    if (r.archived && !f.archived) return false;
    if (f.owner && r.owner !== f.owner) return false;
    if (f.language && r.language !== f.language) return false;
    if (!words.length) return true;
    const hay = `${r.full_name} ${r.topics.join(" ")} ${r.tags.join(" ")}`.toLowerCase();
    return words.every((w) => has(hay, w));
  });
}
