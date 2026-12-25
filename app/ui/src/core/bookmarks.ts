/**
 * Bookmarks: lines one wants to come back to, with a digit or letter to go to
 * them by, or a few words. They are kept in the person's settings
 * (`editor.bookmarks`), follow their line while the file is edited here, and are
 * found again by what the line says when it was changed elsewhere.
 */
import { createSignal } from "solid-js";
import { savePref } from "./prefs";

export interface Bookmark {
  root: string;
  path: string;
  /** From 1. */
  line: number;
  /** What the line says, without its indent. */
  text: string;
  /** A digit or a capital letter; only one bookmark has it. */
  key?: string;
  note?: string;
}

const KEYS = /^[0-9A-Z]$/;
const LONGEST = 200;
export const said = (line: string) => line.trim().slice(0, LONGEST);

export const bookmarksFrom = (v: unknown): Bookmark[] =>
  Array.isArray(v)
    ? v.flatMap((x) => {
        const b = x as Partial<Bookmark> | null;
        if (typeof b?.root !== "string" || typeof b.path !== "string") return [];
        if (!Number.isInteger(b.line) || (b.line ?? 0) < 1) return [];
        return [
          {
            root: b.root,
            path: b.path,
            line: b.line as number,
            text: String(b.text ?? ""),
            ...(typeof b.key === "string" && KEYS.test(b.key) ? { key: b.key } : {}),
            ...(typeof b.note === "string" && b.note ? { note: b.note } : {}),
          },
        ];
      })
    : [];

const [bookmarks, setSignal] = createSignal<Bookmark[]>([]);

export { bookmarks };
export const loadBookmarks = (v: unknown) => setSignal(bookmarksFrom(v));

let timer: ReturnType<typeof setTimeout> | undefined;
function change(list: Bookmark[], soon = false) {
  setSignal(list);
  clearTimeout(timer);
  timer = setTimeout(() => void savePref("editor.bookmarks", bookmarks()), soon ? 1500 : 50);
}

export const sameFile = (a: { root: string; path: string }, b: { root: string; path: string }) =>
  a.path === b.path && a.root === b.root;
export const sameMark = (a: Bookmark, b: Bookmark) => sameFile(a, b) && a.line === b.line;
export const marksOf = (f: { root: string; path: string }) =>
  bookmarks().filter((b) => sameFile(b, f));

/** Puts one on a line, or takes it away; with a key, that key moves here. */
export function toggled(list: Bookmark[], at: Bookmark): Bookmark[] {
  const here = list.find((b) => sameMark(b, at));
  if (here && (!at.key || here.key === at.key)) return list.filter((b) => b !== here);
  // The key goes away from where it was; a bookmark that had nothing else goes with it.
  const rest = list.flatMap((b) => {
    if (b === here) return [];
    if (!at.key || b.key !== at.key) return [b];
    return b.note ? [{ ...b, key: undefined }] : [];
  });
  return [...rest, { ...here, ...at, note: at.note ?? here?.note }];
}
export const toggleBookmark = (at: Bookmark) => change(toggled(bookmarks(), at));
export const dropBookmark = (b: Bookmark) => change(bookmarks().filter((x) => !sameMark(x, b)));
export const dropBookmarks = (list: Bookmark[]) =>
  change(bookmarks().filter((x) => !list.some((b) => sameMark(x, b))));
export const setNote = (b: Bookmark, note: string) =>
  change(bookmarks().map((x) => (sameMark(x, b) ? { ...x, note: note.trim() || undefined } : x)));

/** Where the ones of an open file are now; two that came to one line are one. */
export function moved(f: { root: string; path: string }, now: Bookmark[]) {
  const seen = new Set<number>();
  const mine = now.filter((b) => !seen.has(b.line) && seen.add(b.line));
  change([...bookmarks().filter((b) => !sameFile(b, f)), ...mine], true);
}

/** A file or a folder has another place now. */
export function bookmarksFollow(from: string, to: string) {
  const full = (b: Bookmark) => `${b.root.replace(/[\\/]+$/, "")}/${b.path}`;
  let any = false;
  const next = bookmarks().map((b) => {
    const at = full(b);
    if (at !== from && !at.startsWith(`${from}/`)) return b;
    const now = to + at.slice(from.length);
    const root = b.root.replace(/[\\/]+$/, "");
    if (!now.startsWith(`${root}/`)) return b;
    any = true;
    return { ...b, path: now.slice(root.length + 1) };
  });
  if (any) change(next);
}

/**
 * Where a bookmark's line is in a text that may have changed: the same line,
 * else the closest one that says the same, else where it was.
 */
export function refind(lines: string[], b: Bookmark): number {
  const at = Math.min(b.line, Math.max(1, lines.length));
  if (!b.text || said(lines[at - 1] ?? "") === b.text) return at;
  for (let d = 1; d < 400; d++) {
    if (said(lines[at - 1 - d] ?? "") === b.text) return at - d;
    if (said(lines[at - 1 + d] ?? "") === b.text) return at + d;
  }
  return at;
}

/** In the order one goes through them: by file, then by line. */
export const inOrder = (list: Bookmark[]) =>
  [...list].sort(
    (a, b) => a.root.localeCompare(b.root) || a.path.localeCompare(b.path) || a.line - b.line,
  );
/** The one after a place, or before it; around the end. */
export function stepFrom(
  list: Bookmark[],
  at: { root: string; path: string; line: number } | null,
  by: 1 | -1,
): Bookmark | null {
  const all = inOrder(list);
  if (!at || !all.length) return all[0] ?? null;
  const me = { ...at, text: "" };
  const later = (b: Bookmark) => inOrder([b, me])[0] === me && !sameMark(b, me);
  const earlier = (b: Bookmark) => inOrder([me, b])[0] === b && !sameMark(b, me);
  return by > 0
    ? (all.find(later) ?? all[0] ?? null)
    : (all.findLast(earlier) ?? all.at(-1) ?? null);
}
