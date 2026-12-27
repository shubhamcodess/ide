/**
 * Putting changes aside and bringing them back (ADR-0114): on the shelf, which
 * takes chosen files under a name, or in a stash of Git.
 */
import { failed } from "../core/access";
import { askConfirm } from "../core/confirm";
import { openGitTab } from "../core/gitTab";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { openPicker, type PickItem } from "../core/palette";
import { call } from "../core/rpc";
import { short } from "./branches";
import { savedFirst } from "./gitActions";
import { BUILD, type Changed, type Status } from "./gitStatus";
import { filesTick, gitTick, setFilesTick, setGitTick } from "./state";

export interface KeptFile {
  path: string;
  /** A, M, D or T, against the commit it was made on. */
  status: string;
  /** Git keeps new files of a stash in a commit apart. */
  untracked: boolean;
}
interface Kept {
  sha: string;
  name: string;
  branch: string | null;
  date: string;
  files: KeptFile[];
}
export interface Shelf extends Kept {
  id: string;
  /** Brought back or removed: there for 30 days more. */
  done: boolean;
}
export interface Stashed extends Kept {
  index: number;
}
export type Where = "shelf" | "stash";
/** One of either kind, with its repository. */
export type Item = { root: string } & (
  | { kind: "shelf"; it: Shelf }
  | { kind: "stash"; it: Stashed }
);
interface Reply {
  seq?: number;
  conflicts?: string[];
  shelved?: boolean;
  stashed?: boolean;
}

const files = (n: number) => `${n} ${n === 1 ? "file" : "files"}`;

function again() {
  setGitTick(gitTick() + 1);
  setFilesTick(filesTick() + 1);
}

/** Runs one of them; says what it did, with the way back where there is one. */
async function go(root: string, cmd: string, params: object, done: (r: Reply) => string | null) {
  if (!savedFirst(root)) return;
  try {
    const r = await call<Reply>(cmd, { root, ...params }, 120_000);
    if (r.conflicts?.length)
      notify({
        kind: "info",
        text: `${files(r.conflicts.length)} changed here as well. Solve what is marked; nothing was removed from where it was kept.`,
        actions: [
          {
            label: "Solve",
            run: async () => (await import("./replay")).openConflicts(root, r.conflicts?.[0]),
          },
        ],
      });
    else {
      const text = done(r);
      const seq = r.seq;
      if (text)
        notify({
          kind: "success",
          text,
          actions:
            seq && !/unshelve$|apply$/.test(cmd)
              ? [{ label: "Undo", run: () => void undo(root, seq) }]
              : undefined,
        });
    }
  } catch (e) {
    failed(e);
  }
  again();
}
async function undo(root: string, seq: number) {
  if (!savedFirst(root)) return;
  await call("git.undo", { root, seq }, 60_000).catch(failed);
  again();
}

/** The files that would go: what builds left behind stays. */
export const worth = (list: Changed[]) =>
  list.filter((f) => !f.conflicted && !(f.untracked && BUILD.test(f.path)));
const ticked = (f: Changed) => !f.untracked && f.index !== ".";

/** Asks for a name, and which files where that is a question. */
export async function putAside(where: Where, root: string, only?: string[]) {
  const s = await call<Status>("git.status", { root }).catch(failed);
  if (!s) return;
  const all = worth(s.files);
  const some = only ? all.filter((f) => only.includes(f.path)) : all.filter(ticked);
  if (!all.length || (only && !some.length)) {
    notify({ kind: "info", text: `Nothing is changed in ${short(root)}.` });
    return;
  }
  const verb = where === "shelf" ? "Shelve" : "Stash";
  openPicker({
    title: `${verb} changes of ${short(root)}`,
    placeholder: "Name, such as: half of the tax change",
    asTyped: true,
    items: (q) => {
      const name = q.trim();
      const item = (id: string, list: Changed[], what: string): PickItem => ({
        id,
        label: `${verb} ${what}`,
        description:
          list.length === 1 ? list[0]?.path : "they go back to the last commit, and can come back",
        icon: where === "shelf" ? "shelf" : "layers",
        run: () => {
          const words = name || `Changes on ${s.branch ?? "no branch"}`;
          const paths = list.map((f) => f.path);
          void go(
            root,
            where === "shelf" ? "git.shelve" : "git.stash.push",
            { paths, name: words, message: words },
            (r) =>
              r.shelved || r.stashed
                ? `${files(list.length)} of ${short(root)} ${where === "shelf" ? "on the shelf" : "in a stash"}: “${words}”.`
                : "Nothing was changed.",
          );
        },
      });
      if (only) return [item("only", some, files(some.length))];
      return [
        ...(some.length && some.length < all.length
          ? [item("ticked", some, `the ${some.length} ticked`)]
          : []),
        item("all", all, all.length === 1 ? "the changed file" : `all ${files(all.length)}`),
      ];
    },
  });
}

/** Back into the files; `keep` leaves it where it is as well. */
export const bringBack = (x: Item, how: { keep?: boolean; paths?: string[] } = {}) => {
  const what =
    how.paths?.length === 1
      ? how.paths[0]?.split("/").pop()
      : how.paths
        ? `${how.paths.length} files of “${x.it.name}”`
        : `“${x.it.name}”`;
  const done = () => `Brought back ${what}.`;
  if (x.kind === "shelf")
    return go(
      x.root,
      "git.unshelve",
      { id: x.it.id, done: x.it.done, keep: !!how.keep, paths: how.paths ?? [] },
      done,
    );
  // Git's stash gives some files only without letting them go.
  const pop = !how.keep && !how.paths;
  return go(
    x.root,
    pop ? "git.stash.pop" : "git.stash.apply",
    { index: x.it.index, sha: x.it.sha, paths: how.paths ?? [] },
    done,
  );
};

export async function removeKept(x: Item) {
  if (x.kind === "stash" || x.it.done) {
    const yes = await askConfirm({
      title: `Delete “${x.it.name}”?`,
      body: `${files(x.it.files.length)} in it ${x.it.files.length === 1 ? "goes" : "go"}`,
      action: "Delete",
    });
    if (!yes) return;
  }
  if (x.kind === "stash")
    return go(
      x.root,
      "git.stash.drop",
      { index: x.it.index, sha: x.it.sha, confirm: true },
      () => `Deleted “${x.it.name}”.`,
    );
  return go(x.root, "git.shelf.remove", { id: x.it.id, done: x.it.done }, () =>
    x.it.done ? null : `Removed “${x.it.name}” from the shelf.`,
  );
}

export const shelveAgain = (root: string, it: Shelf) =>
  go(root, "git.shelf.restore", { id: it.id }, () => `“${it.name}” is on the shelf again.`);

export function renameShelf(root: string, it: Shelf) {
  openPicker({
    title: `Rename “${it.name}”`,
    placeholder: "New name",
    asTyped: true,
    items: (q) => [
      {
        id: "name",
        label: q.trim() ? `Rename to “${q.trim()}”` : "Type a name",
        disabled: !q.trim(),
        icon: "edit",
        run: () =>
          void go(root, "git.shelf.rename", { id: it.id, name: q.trim() }, () => "Renamed."),
      },
    ],
  });
}

/** What was changed in it, or how the file differs from it now. */
export function showKept(x: Item, f: KeptFile, now = false) {
  const name = f.path.split("/").pop() ?? f.path;
  const rev = f.untracked ? `${x.it.sha}^3` : x.it.sha;
  const has = f.status !== "D";
  const label = x.kind === "shelf" ? "Shelf" : "Stash";
  openView("diff", {
    props: now
      ? {
          title: `${name} (${label.toLowerCase()} ↔ now)`,
          mode: "commit",
          root: x.root,
          path: f.path,
          old: has ? f.path : "",
          base: has ? rev : "",
          baseName: `${label}: ${x.it.name}`,
          now: "1",
        }
      : {
          title: `${name} (${x.it.name})`,
          mode: "commit",
          root: x.root,
          path: has ? f.path : "",
          rev: has ? rev : "",
          name: `${label}: ${x.it.name}`,
          old: f.status === "A" ? "" : f.path,
          base: f.status === "A" ? "" : `${x.it.sha}^1`,
          baseName: "Before",
        },
  });
}

export const openKept = (where: Where) => openGitTab(where);
