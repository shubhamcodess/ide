/**
 * Find and replace in files (U2c): searches through the index
 * (`search.text`), replaces through the refactoring preview, so every
 * replacement can be unticked and undone at once.
 */
import { createSignal } from "solid-js";
import { createStore } from "solid-js/store";
import { openView, ws } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import type { Change, EditSet } from "./apply";
import { openPreview } from "./preview";
import { activeSurface } from "./state";

export interface LineMatch {
  line: number;
  col: number;
  end_col: number;
  text: string;
}
export interface FileMatches {
  root: string;
  path: string;
  matches: LineMatch[];
}
export interface Results {
  files: FileMatches[];
  total: number;
  truncated: boolean;
  elapsed_ms: number;
}

export const [find, setFind] = createStore({
  query: "",
  replace: "",
  showReplace: false,
  regex: false,
  caseSensitive: false,
  wholeWord: false,
  include: "",
  exclude: "",
});
export const [results, setResults] = createSignal<Results | null>(null);
export const [searching, setSearching] = createSignal(false);
export const [error, setError] = createSignal<string | null>(null);
/** Bumped to put the cursor in the query field. */
export const [focusTick, setFocusTick] = createSignal(0);

const globs = (s: string) =>
  s
    .split(",")
    .map((g) => g.trim())
    .filter(Boolean);

let seq = 0;
/** Runs the search; a newer search makes older answers ignored. */
export async function runSearch() {
  const root = ws()?.root;
  const q = find.query;
  const mine = ++seq;
  if (!root || !q) {
    setResults(null);
    setError(null);
    return;
  }
  setSearching(true);
  try {
    const r = await call<Results>("search.text", {
      pattern: q,
      literal: !find.regex,
      case_sensitive: find.caseSensitive,
      whole_word: find.wholeWord,
      include: globs(find.include),
      exclude: globs(find.exclude),
      roots: [root],
    });
    if (mine !== seq) return;
    setResults(r);
    setError(null);
  } catch (e) {
    if (mine !== seq) return;
    setResults(null);
    setError(e instanceof Error ? e.message : String(e));
  } finally {
    if (mine === seq) setSearching(false);
  }
}

/** Opens the view; the selection (one line) becomes the query. */
export function openFind(replace = false) {
  const s = activeSurface();
  const sel = s?.selectedText?.() ?? "";
  if (sel && !sel.includes("\n")) setFind("query", sel);
  if (replace) setFind("showReplace", true);
  openView("find", { singleton: true, where: "left" });
  setFocusTick((n) => n + 1);
  void runSearch();
}

/** The replacement for one matched piece of text. */
export function replacementFor(matched: string): string {
  if (!find.regex) return find.replace;
  try {
    const re = new RegExp(find.query, find.caseSensitive ? "" : "i");
    return matched.replace(re, find.replace);
  } catch {
    return find.replace;
  }
}

/** Every listed match as an edit set, shown in the preview before anything changes. */
export async function replaceAll() {
  const r = results();
  if (!r?.files.length) return;
  const changes: Change[] = r.files.map((f) => ({
    kind: "text",
    path: `${f.root.replace(/[\\/]+$/, "")}/${f.path}`,
    // Applied from the end of the file to the start.
    edits: [...f.matches]
      .sort((a, b) => b.line - a.line || b.col - a.col)
      .map((m) => ({
        range: { start: { line: m.line, col: m.col }, end: { line: m.line, col: m.end_col } },
        text: replacementFor(m.text.slice(m.col, m.end_col)),
      })),
  }));
  const set: EditSet = { changes, edits: r.total, files: r.files.length };
  if (r.truncated)
    notify({
      kind: "info",
      text: `Only the first ${r.total} matches are listed; replace them, then search again for the rest.`,
    });
  await openPreview(set, `Replace “${find.query}” with “${find.replace}”`);
}
