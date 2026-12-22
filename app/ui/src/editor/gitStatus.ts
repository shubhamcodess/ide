/** What Git says about every repository of the workspace that has work in it. */
import type { RepoState } from "../core/estate";
import { call } from "../core/rpc";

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
}

/** Files builds leave behind, when a repository does not ignore them. */
export const BUILD = /(^|\/)(target|build|out|bin|dist|node_modules|\.gradle)\//;

export async function workIn(w: { root: string; space?: string | null }): Promise<Status[]> {
  const found = w.space
    ? await call<{ repos: RepoState[] }>("repo.dashboard", { ws: w.space }, 60_000)
    : await call<{ repos: RepoState[] }>("repo.scan", { path: w.root }, 60_000);
  const busy = found.repos
    .flatMap((r) => r.worktrees)
    .filter((c) => c.status.dirty || c.status.ahead || c.status.unpushed);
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
