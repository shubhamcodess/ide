/**
 * Histories (U4c): a file, some of its lines, or a method, through renames.
 * Lines are asked for as they are in the last commit, so what was typed since
 * is taken into account first.
 */
import { activate, openView, setViewProps, ws } from "../core/layout";
import { notify } from "../core/notify";
import { headOf } from "./compare";
import type { OutlineItem } from "./doc";
import { diffLines } from "./lineDiff";
import { openEditors } from "./state";

/** A view of a kind for this file: the open one is used again. */
function openFor(type: string, props: Record<string, string>) {
  const open = Object.values(ws()?.views ?? {}).find(
    (v) => v.type === type && v.props?.root === props.root && v.props?.path === props.path,
  );
  if (!open) return openView(type, { props });
  setViewProps(open.id, props);
  activate(open.id);
}

/** Lines from..to (1-based) of `now` as they are in `before`; null when all of them are new. */
export function linesBefore(
  before: string,
  now: string,
  from: number,
  to: number,
): { from: number; to: number } | null {
  const cut = (t: string) => t.replace(/\r\n/g, "\n").split("\n");
  const old = cut(before);
  let first = Number.POSITIVE_INFINITY;
  let last = -1;
  let shift = 0;
  const take = (a: number, b: number) => {
    if (a > b) return;
    first = Math.min(first, a);
    last = Math.max(last, b);
  };
  // Both 0-based from here. Unchanged stretches move as a whole, a changed one counts whole.
  let at = from - 1;
  const end = to - 1;
  for (const e of diffLines(old, cut(now))) {
    if (e.b[0] > end) break;
    if (at < e.b[0]) take(at + shift, e.b[0] - 1 + shift);
    if (e.b[1] > at || (e.b[0] === e.b[1] && e.b[0] > from - 1)) take(e.a[0], e.a[1] - 1);
    at = Math.max(at, e.b[1]);
    shift = e.a[1] - e.b[1];
  }
  if (at <= end) take(at + shift, end + shift);
  last = Math.min(last, old.length - 1);
  // The empty line after the last line break is no line to git.
  if (last === old.length - 1 && old[last] === "") last--;
  return last < first ? null : { from: first + 1, to: last + 1 };
}

/** The history of a file (an absolute path), or of some of its lines. */
export async function openHistory(
  file: string,
  part?: { from: number; to: number; name?: string },
) {
  try {
    const head = await headOf(file);
    const { repo } = head;
    if (!repo) throw new Error("This file is not in a Git repository.");
    const name = file.split(/[\\/]/).pop() ?? file;
    const base = { root: repo.root, path: repo.path, file };
    if (!part)
      return openFor("history", {
        ...base,
        title: `${name} (history)`,
        from: "",
        to: "",
        name: "",
      });
    const now = openEditors.get(file)?.text() ?? head.text ?? "";
    const at = head.text === null ? null : linesBefore(head.text, now, part.from, part.to);
    if (!at) {
      notify({ kind: "info", text: "These lines are in no commit yet." });
      return;
    }
    const what =
      part.name ??
      (part.from === part.to ? `line ${part.from}` : `lines ${part.from} to ${part.to}`);
    openFor("history", {
      ...base,
      title: `${name}: ${what} (history)`,
      from: String(at.from),
      to: String(at.to),
      name: what,
    });
  } catch (e) {
    notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
  }
}

const METHODS = /^(method|constructor|function)$/i;
/** The method around a line (0-based), the innermost one. */
export function methodAt(items: OutlineItem[], line: number): OutlineItem | null {
  for (const it of items) {
    if (line < it.range.start.line || line > it.range.end.line) continue;
    return methodAt(it.children ?? [], line) ?? (METHODS.test(it.kind) ? it : null);
  }
  return null;
}

/** When, how much and by whom: a file, a folder, or with no path the whole repository. */
export function openTimeline(root: string, path = "") {
  const name = (path || root).split(/[\\/]/).filter(Boolean).pop() ?? root;
  openFor("timeline", { root, path, title: `${name} (timeline)` });
}

/** The same for a place in the file tree, which may be above or inside a repository. */
export async function openTimelineOf(at: string, dir: boolean) {
  try {
    if (dir) {
      // A folder is asked for through a name in it; whether that exists does not matter.
      const { repo } = await headOf(`${at.replace(/[\\/]+$/, "")}/.gitignore`);
      if (!repo) throw new Error("This folder is not in a Git repository.");
      openTimeline(repo.root, repo.path.split("/").slice(0, -1).join("/"));
      return;
    }
    const { repo } = await headOf(at);
    if (!repo) throw new Error("This file is not in a Git repository.");
    openTimeline(repo.root, repo.path);
  } catch (e) {
    notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
  }
}
