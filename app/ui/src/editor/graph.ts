/** The log's graph: which lines run through each row, from the columns git's side worked out. */
export interface LogCommit {
  sha: string;
  parents: string[];
  author: string;
  email: string;
  date: string;
  committer?: string;
  committer_email?: string;
  committed?: string;
  refs?: string[];
  subject: string;
  col: number;
  parent_cols: number[];
}
/** Lines from the row's top to its middle, and from its middle to its bottom, as columns. */
export interface GraphRow {
  up: [number, number][];
  down: [number, number][];
  width: number;
}

export function graphRows(commits: LogCommit[]): GraphRow[] {
  // What each column is on its way to.
  let lanes: (string | undefined)[] = [];
  return commits.map((c) => {
    const up: [number, number][] = [];
    const down: [number, number][] = [];
    const next = [...lanes];
    lanes.forEach((sha, col) => {
      if (!sha) return;
      if (sha === c.sha) {
        up.push([col, c.col]);
        next[col] = undefined;
      } else {
        up.push([col, col]);
        down.push([col, col]);
      }
    });
    c.parents.forEach((p, i) => {
      const col = c.parent_cols[i] ?? c.col;
      down.push([c.col, col]);
      next[col] = p;
    });
    const width = Math.max(c.col, ...up.flat(), ...down.flat()) + 1;
    lanes = next;
    return { up, down, width };
  });
}

export interface Ref {
  name: string;
  kind: "head" | "branch" | "remote" | "tag";
}
/** `HEAD -> main`, `origin/main`, `tag: v1` as chips; a remote's HEAD says nothing new. */
export function refsOf(refs: string[] = [], remotes: string[] = ["origin", "upstream"]): Ref[] {
  return refs.flatMap((r): Ref[] => {
    if (r.startsWith("HEAD -> ")) return [{ name: r.slice(8), kind: "head" }];
    if (r === "HEAD") return [{ name: "HEAD", kind: "head" }];
    if (r.startsWith("tag: ")) return [{ name: r.slice(5), kind: "tag" }];
    if (r.endsWith("/HEAD")) return [];
    return [{ name: r, kind: remotes.some((m) => r.startsWith(`${m}/`)) ? "remote" : "branch" }];
  });
}

/** Files under their folders, in the order of their paths; the top folder's name is empty. */
export function byFolder<T extends { path: string }>(files: T[]): { dir: string; files: T[] }[] {
  const at = new Map<string, T[]>();
  for (const f of files) {
    const dir = f.path.split("/").slice(0, -1).join("/");
    const g = at.get(dir);
    if (g) g.push(f);
    else at.set(dir, [f]);
  }
  return [...at].map(([dir, files]) => ({ dir, files })).sort((a, b) => a.dir.localeCompare(b.dir));
}
