/**
 * The review copy of a pull request (U4e, ADR-0058): what the open folder is a
 * review of, how its touched files stand in the tree, and how one is opened in
 * any of the three views.
 */
import { createSignal } from "solid-js";
import { setUnified } from "../editor/diffLayout";
import { type GitMark, gitMarks } from "../editor/gitStatus";
import { text } from "./access";
import { closeView, openView, ws } from "./layout";
import { notify } from "./notify";
import { call } from "./rpc";

export interface ReviewFile {
  path: string;
  old_path: string | null;
  status: "added" | "modified" | "deleted" | "renamed" | "copied";
  viewed: boolean;
  /** Changed after the commit the person had looked at. */
  since: boolean;
  /** Changes what running the code does. */
  risky: boolean;
}
export interface Review {
  number: number;
  remote: string;
  server: string;
  repo: string;
  title: string;
  fork: boolean;
  base: string;
  from: string;
  head: string;
  since: string | null;
  newer: string | null;
  new_commits: number;
  /** The newer commits change what running the code does. */
  newer_risky: boolean;
  /** The repository's own folder. */
  home: string;
  /** Files the person changed in the copy. */
  changed: number;
  files: ReviewFile[];
}

const clean = (root: string) => root.replace(/[\\/]+$/, "");
const [copies, setCopies] = createSignal<Record<string, Review | null>>({});

export const reviewOf = (root: string | null | undefined): Review | undefined =>
  root ? (copies()[clean(root)] ?? undefined) : undefined;

export async function loadReview(root: string): Promise<Review | undefined> {
  const id = clean(root);
  let found: Review | null;
  try {
    found = (await call<{ review: Review | null }>("git.review.get", { root }, 60_000)).review;
  } catch {
    // Not a repository, or Git is not there: nothing to mark.
    found = null;
  }
  if (JSON.stringify(copies()[id]) !== JSON.stringify(found))
    setCopies((all) => ({ ...all, [id]: found }));
  return found ?? undefined;
}

/** What is known, else asked for. */
export const reviewFor = async (root: string) => {
  const known = copies()[clean(root)];
  return known === undefined ? loadReview(root) : (known ?? undefined);
};

/** The tree shows only what the pull request touches. */
export const [onlyChanged, setOnlyChanged] = createSignal(false);

export interface Touched {
  mark: (path: string) => GitMark | undefined;
  /** Touched files and every folder above one. */
  has: (path: string) => boolean;
  file: (path: string) => ReviewFile | undefined;
  /** Deleted files and the folders down to them, by the folder that held them. */
  gone: Map<string, { name: string; dir: boolean }[]>;
  folders: string[];
}

export function touched(base: string, files: ReviewFile[]): Touched {
  const by = new Map(files.map((f) => [f.path, f]));
  const folders = new Set<string>();
  const gone: Touched["gone"] = new Map();
  for (const f of files) {
    const parts = f.path.split("/");
    for (let i = 0; i < parts.length; i++) {
      const at = parts.slice(0, i).join("/");
      const last = i === parts.length - 1;
      if (!last) folders.add(parts.slice(0, i + 1).join("/"));
      if (f.status !== "deleted") continue;
      const list = gone.get(at) ?? [];
      const name = parts[i] as string;
      if (!list.some((e) => e.name === name)) list.push({ name, dir: !last });
      gone.set(at, list);
    }
  }
  const mark = gitMarks(base, [
    {
      root: base,
      branch: null,
      upstream: null,
      ahead: 0,
      behind: 0,
      files: files.map((f) => ({
        path: f.path,
        index: f.status === "added" ? "A" : "M",
        worktree: "",
        untracked: false,
        conflicted: false,
      })),
    },
  ]);
  return {
    mark,
    has: (p) => by.has(p) || folders.has(p),
    file: (p) => by.get(p),
    gone,
    folders: [...folders],
  };
}

export type ReviewView = "split" | "unified" | "file";
const VIEW = "ui.review.view";
const [view, setView] = createSignal((localStorage.getItem(VIEW) ?? "split") as ReviewView);
export const reviewView = view;

/** Opens one touched file the way the person last chose, or as asked. */
export function openChanged(
  root: string,
  path: string,
  as: ReviewView = view(),
  since: string | null = null,
) {
  const r = reviewOf(root);
  const f = r?.files.find((x) => x.path === path);
  if (!r || !f) return;
  setView(as);
  localStorage.setItem(VIEW, as);
  const name = path.split("/").pop() ?? path;
  // A deleted file has no code to read; its comparison says so.
  if (as === "file" && f.status !== "deleted") openView("editor", { props: { root, path } });
  else {
    if (as !== "file") setUnified(as === "unified");
    openView("diff", {
      props: {
        title: `${name} (#${r.number})`,
        mode: "commit",
        root,
        path,
        old: f.old_path ?? path,
        rev: r.head,
        base: since ?? r.from,
        name: `#${r.number}`,
        baseName: since ? "Last look" : r.base,
        review: "1",
        pull: String(r.number),
        from: r.from,
      },
    });
  }
  void call("git.review.looked", { root }).catch(() => {});
}

/** Leaves a comparison behind when the same file is read as code instead. */
export const closeComparison = (id: string) => closeView(id);

export async function setViewed(root: string, paths: string[], viewed: boolean) {
  try {
    await call("git.review.viewed", { root, paths, viewed });
  } catch (e) {
    notify({ kind: "error", text: text(e) });
  }
  await loadReview(root);
}

/** The panel of the review, beside the tree. */
export function showReview() {
  const r = reviewOf(ws()?.root);
  if (r)
    openView("review", {
      singleton: true,
      where: "left",
      props: { title: `Review #${r.number}` },
    });
}
