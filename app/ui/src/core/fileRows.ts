/** Files as the rows of a tree that has only them, and how the Git panel lists files. */
import { createSignal } from "solid-js";
import { savePref } from "./prefs";

export type FileView = "list" | "tree";
export const VIEW_KEY = "git.files.view";
const [view, setView] = createSignal<FileView>("list");

export { view as fileView };
export const loadFileView = (v: unknown) => setView(v === "tree" ? "tree" : "list");
export async function saveFileView(v: FileView) {
  const was = view();
  setView(v);
  if (!(await savePref(VIEW_KEY, v))) setView(was);
}

export type FileRow<T> =
  | {
      kind: "dir";
      id: string;
      path: string;
      name: string;
      depth: number;
      files: T[];
      open: boolean;
    }
  | { kind: "file"; id: string; name: string; depth: number; f: T };

interface Dir<T> {
  dirs: Map<string, Dir<T>>;
  files: { name: string; f: T }[];
}
const byName = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true });

/** Folders first, by name; folders that hold only one folder are one row. */
export function treeRows<T>(
  files: readonly T[],
  pathOf: (f: T) => string,
  isOpen: (dir: string) => boolean,
): FileRow<T>[] {
  const top: Dir<T> = { dirs: new Map(), files: [] };
  for (const f of files) {
    const parts = pathOf(f).split(/[\\/]/).filter(Boolean);
    const name = parts.pop() ?? "";
    let at = top;
    for (const p of parts) {
      let next = at.dirs.get(p);
      if (!next) {
        next = { dirs: new Map(), files: [] };
        at.dirs.set(p, next);
      }
      at = next;
    }
    at.files.push({ name, f });
  }
  const all = (d: Dir<T>): T[] => [
    ...[...d.dirs.values()].flatMap(all),
    ...d.files.map((x) => x.f),
  ];
  const rows: FileRow<T>[] = [];
  const walk = (d: Dir<T>, above: string, depth: number) => {
    for (const [first, sub] of [...d.dirs].sort((a, b) => byName(a[0], b[0]))) {
      let name = first;
      let dir = sub;
      while (!dir.files.length && dir.dirs.size === 1) {
        const [[n, only]] = [...dir.dirs] as [[string, Dir<T>]];
        name += `/${n}`;
        dir = only;
      }
      const path = `${above}${name}`;
      const open = isOpen(path);
      rows.push({ kind: "dir", id: `d:${path}`, path, name, depth, files: all(dir), open });
      if (open) walk(dir, `${path}/`, depth + 1);
    }
    for (const x of d.files.sort((a, b) => byName(a.name, b.name)))
      rows.push({ kind: "file", id: `f:${pathOf(x.f)}`, name: x.name, depth, f: x.f });
  };
  walk(top, "", 0);
  return rows;
}

/** The same files in the way the person chose; a list has no folders. */
export const fileRows = <T>(
  files: readonly T[],
  pathOf: (f: T) => string,
  isOpen: (dir: string) => boolean,
): FileRow<T>[] =>
  view() === "tree"
    ? treeRows(files, pathOf, isOpen)
    : files.map((f) => {
        const name = pathOf(f).split(/[\\/]/).filter(Boolean).pop() ?? "";
        return { kind: "file", id: `f:${pathOf(f)}`, name, depth: 0, f };
      });
