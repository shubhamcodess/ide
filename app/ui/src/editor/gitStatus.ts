/** What Git says about every repository of the workspace that has work in it. */
import { createSignal } from "solid-js";
import type { RepoState } from "../core/estate";
import { call } from "../core/rpc";
import { wantsTrust } from "../core/trust";

export interface Changed {
  path: string;
  index: string;
  worktree: string;
  untracked: boolean;
  conflicted: boolean;
}
export interface Status {
  root: string;
  branch: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  files: Changed[];
  /** The commit that is checked out. */
  head?: string | null;
  /** A merge, a rebase… that is half way. */
  state?: string | null;
  stashes?: number;
  /** Commits that are on the server were changed here. */
  rewritten?: boolean;
  /** The branch it follows is not on the server any more. */
  gone?: boolean;
  /** There is a server at all. */
  remote?: boolean;
}

/** Files builds leave behind, when a repository does not ignore them. */
export const BUILD = /(^|\/)(target|build|out|bin|dist|node_modules|\.gradle)\//;

/** The folder of a pull request opened to read (ADR-0058). */
export const COPY = /\.worktrees[\\/]pr-\d+[\\/]?$/;

/** The copy an agent of a swarm works in (ADR-0115): it is seen with its swarm. */
const PART = /\.worktrees[\\/]agents-[^\\/]*-\d+[\\/]?$/;

/** The clean ones of the last look: nothing to show, but their server may go on. */
const [calm, setCalm] = createSignal<string[]>([]);

/** Folders Git does not look into before they are trusted. */
const [held, setHeld] = createSignal<string[]>([]);

export { calm, held };

export async function workIn(w: { root: string; space?: string | null }): Promise<Status[]> {
  const found = w.space
    ? await call<{ repos: RepoState[] }>("repo.dashboard", { ws: w.space }, 60_000)
    : await call<{ repos: RepoState[] }>("repo.scan", { path: w.root }, 60_000);
  const all = found.repos
    .flatMap((r) => r.worktrees)
    .filter((c) => !PART.test(c.path) || c.path === w.root);
  const busy = all.filter(
    ({ status: s, path }) =>
      s.dirty || s.ahead || s.behind || s.unpushed || (s.exists !== false && COPY.test(path)),
  );
  setHeld(all.filter((c) => wantsTrust(c.status.error ?? "")).map((c) => c.path));
  const paths = new Set(busy.map((c) => c.path));
  setCalm(
    all
      .filter((c) => c.status.exists !== false && !c.status.error && !paths.has(c.path))
      .map((c) => c.path),
  );
  return Promise.all(busy.map((c) => call<Status>("git.status", { root: c.path })));
}

export type GitMark = "new" | "changed" | "conflict";
/** Marks by path in `root`; the folders above a changed file are changed. */
export function gitMarks(root: string, repos: Status[]): (path: string) => GitMark | undefined {
  const base = `${root.replace(/[\\/]+$/, "")}/`;
  const by = new Map<string, GitMark>();
  /** New folders are named as one, with a slash at the end. */
  const fresh: string[] = [];
  for (const r of repos)
    for (const f of r.files) {
      const abs = `${r.root.replace(/[\\/]+$/, "")}/${f.path}`;
      if (!abs.startsWith(base) || (f.untracked && BUILD.test(f.path))) continue;
      const path = abs.slice(base.length);
      const mark = f.conflicted ? "conflict" : f.untracked || f.index === "A" ? "new" : "changed";
      if (path.endsWith("/")) fresh.push(path);
      by.set(path.replace(/\/$/, ""), mark);
      const parts = path.replace(/\/$/, "").split("/");
      for (let i = parts.length - 1; i > 0; i--) {
        const dir = parts.slice(0, i).join("/");
        const was = by.get(dir);
        if (was === "conflict" || (was && mark !== "conflict")) break;
        by.set(dir, mark === "conflict" ? "conflict" : "changed");
      }
    }
  return (p) => by.get(p) ?? (fresh.some((d) => p.startsWith(d)) ? "new" : undefined);
}
