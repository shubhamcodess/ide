/**
 * What a tab says: the file's name, what it is compared with, and the folder
 * that tells two files of one name apart. A long name gives up its middle, so
 * that its ending (`…ServiceImpl.java`) stays readable.
 */
import { isLibrary } from "../editor/library";

interface View {
  type: string;
  props?: Record<string, string>;
}
export interface TabLabel {
  name: string;
  /** A comparison: with what (`vs HEAD`), or the commit it shows. */
  against?: string;
  /** A class of a library: it opens, but cannot be edited. */
  readOnly?: boolean;
  /** The whole path, for telling names apart and for the tooltip. */
  file?: string;
}

const last = (p: string) => p.split("/").pop() ?? p;
const abs = (root: string | undefined, p: string) => `${(root ?? "").replace(/[\\/]+$/, "")}/${p}`;

/** The other file of a pair: its name, or its folder when both have one name. */
const other = (a: string, b: string) => (last(a) === last(b) ? folderOf(a, [a, b]) : last(a));

/** The label of a tab that shows a file or a comparison; null for every other view. */
export function tabLabel(v: View): TabLabel | null {
  const p = v.props ?? {};
  if (v.type === "editor" && p.path)
    return {
      name: last(p.path),
      file: abs(p.root, p.path),
      readOnly: isLibrary(p.root ?? "") || undefined,
    };
  if (v.type !== "diff") return null;
  const path = p.path ?? p.b;
  if (!path) return null;
  const named = /\((.+)\)$/.exec(p.title ?? "")?.[1];
  const against =
    p.mode === "head"
      ? "vs HEAD"
      : p.mode === "files"
        ? `vs ${other(abs(p.root, p.a ?? ""), abs(p.root, path))}`
        : p.mode === "clipboard"
          ? "vs clipboard"
          : (named ?? p.baseName ?? "commit");
  return { name: last(path), file: abs(p.root, path), against };
}

/** The folder that sets a file apart from others of the same name; "" when there are none. */
export function folderOf(file: string, all: string[]): string {
  const own = file.split("/").reverse();
  const others = [...new Set(all)]
    .filter((o) => o !== file && last(o) === own[0])
    .map((o) => o.split("/").reverse());
  if (!others.length) return "";
  for (let i = 1; i < own.length; i++)
    if (own[i] && others.every((o) => o[i] !== own[i])) return own[i] ?? "";
  // No single folder does it: the nearest one that differs from some.
  return own.find((s, i) => i > 0 && others.some((o) => o[i] !== s)) ?? "";
}

/** A name in two parts: the first gives way when space is short, the ending never does. */
export function splitName(name: string): [string, string] {
  const dot = name.lastIndexOf(".");
  const keep = (dot > 0 ? Math.min(name.length - dot, 12) : 0) + 7;
  return name.length <= keep + 6 ? ["", name] : [name.slice(0, -keep), name.slice(-keep)];
}
