/**
 * The refactoring preview (mock `docs/mocks/refactor.html`, step 3): an edit
 * set that touches more than one file opens in the bottom stack first. Each
 * text edit is one change with a checkbox; Apply changes only the ticked ones
 * through `applyEditSet`, which refuses if a file changed since the preview.
 */
import { createStore, produce } from "solid-js/store";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import {
  applyEditSet,
  type Change,
  type EditSet,
  isEmpty,
  readTexts,
  type TextEdit,
} from "./apply";

export interface PreviewState {
  label: string;
  changes: Change[];
  /** Text of each file when the preview was made (unsaved editor text, else disk). */
  texts: Record<string, string>;
  /** Changes left out, keyed `change:edit`. */
  off: Record<string, boolean>;
  /** The change shown before and after, keyed `change:edit`. */
  selected: string | null;
  notes: string[];
  done?: string;
  after?: () => void;
}

const [state, setState] = createStore<{ p: PreviewState | null }>({ p: null });
export const preview = () => state.p;

export const key = (c: number, e: number) => `${c}:${e}`;

// ---- pure helpers ------------------------------------------------------

/** Offset of a UTF-16 line/column (columns past the line end stop at it). */
export function offsetOf(text: string, line: number, col: number): number {
  let start = 0;
  for (let i = 0; i < line; i++) {
    const nl = text.indexOf("\n", start);
    if (nl < 0) return text.length;
    start = nl + 1;
  }
  const end = text.indexOf("\n", start);
  const lineEnd = end < 0 ? text.length : end;
  return Math.min(start + col, lineEnd);
}

/** The text with one edit applied. */
export function applyOne(text: string, e: TextEdit): string {
  const a = offsetOf(text, e.range.start.line, e.range.start.col);
  const b = offsetOf(text, e.range.end.line, e.range.end.col);
  return text.slice(0, a) + e.text + text.slice(b);
}

export type Segment = { kind: "same" | "del" | "ins"; text: string };

/** Word-level difference of two short texts (longest common subsequence of tokens). */
export function segments(before: string, after: string): Segment[] {
  const tok = (t: string) => t.match(/\w+|\s+|[^\w\s]/g) ?? [];
  const x = tok(before);
  const y = tok(after);
  // Very long spans are not worth a table; show them as removed and inserted.
  if (x.length * y.length > 250_000) {
    return [
      { kind: "del", text: before },
      { kind: "ins", text: after },
    ].filter((g) => g.text) as Segment[];
  }
  const n = x.length;
  const m = y.length;
  // lcs[i * w + j]: common tokens of x[i..] and y[j..].
  const w = m + 1;
  const lcs = new Uint32Array((n + 1) * w);
  for (let i = n - 1; i >= 0; i--)
    for (let j = m - 1; j >= 0; j--)
      lcs[i * w + j] =
        x[i] === y[j]
          ? (lcs[(i + 1) * w + j + 1] ?? 0) + 1
          : Math.max(lcs[(i + 1) * w + j] ?? 0, lcs[i * w + j + 1] ?? 0);
  const out: Segment[] = [];
  const push = (kind: Segment["kind"], text = "") => {
    const last = out.at(-1);
    if (last?.kind === kind) last.text += text;
    else out.push({ kind, text });
  };
  let i = 0;
  let j = 0;
  while (i < n || j < m) {
    if (i < n && j < m && x[i] === y[j]) {
      push("same", x[i]);
      i++;
      j++;
    } else if (i < n && (j >= m || (lcs[(i + 1) * w + j] ?? 0) >= (lcs[i * w + j + 1] ?? 0))) {
      push("del", x[i]);
      i++;
    } else {
      push("ins", y[j]);
      j++;
    }
  }
  // Unchanged lines between two changes collapse to "…".
  for (const g of out) {
    if (g.kind !== "same") continue;
    const first = g.text.indexOf("⏎");
    const last = g.text.lastIndexOf("⏎");
    if (first >= 0 && first !== last)
      g.text = `${g.text.slice(0, first)}… ${g.text.slice(last + 2)}`;
  }
  return out;
}

/** The lines an edit touches, before and after, as one line of word changes. */
export function inline(text: string, e: TextEdit) {
  const a = offsetOf(text, e.range.start.line, e.range.start.col);
  const b = offsetOf(text, e.range.end.line, e.range.end.col);
  const lineStart = text.lastIndexOf("\n", a - 1) + 1;
  const nl = text.indexOf("\n", b);
  const lineEnd = nl < 0 ? text.length : nl;
  const flat = (t: string) => t.replace(/\r?\n\s*/g, " ⏎ ");
  const old = text.slice(lineStart, lineEnd).replace(/\r$/, "");
  const now = text.slice(lineStart, a) + e.text + text.slice(b, lineEnd).replace(/\r$/, "");
  const lead = old.length - old.trimStart().length;
  const parts = segments(
    flat(old.slice(lead)),
    flat(now.slice(Math.min(lead, now.length - now.trimStart().length))),
  );
  return { line: e.range.start.line + 1, parts };
}

export interface DiffSide {
  /** 1-based number of the first line shown. */
  first: number;
  lines: string[];
  /** Indices into `lines` that changed. */
  changed: Set<number>;
}

/** A few lines around an edit, before and after it. */
export function around(
  text: string,
  e: TextEdit,
  context = 2,
): { before: DiffSide; after: DiffSide } {
  const out = applyOne(text, e);
  const oldLines = text.split(/\r?\n/);
  const newLines = out.split(/\r?\n/);
  const s = e.range.start.line;
  const removed = e.range.end.line - s + 1;
  const added = e.text.split(/\r?\n/).length;
  const first = Math.max(0, s - context);
  // Mark only lines that differ from their counterpart in the other text.
  const same = removed === added;
  const side = (lines: string[], count: number, other: string[]): DiffSide => {
    const last = Math.min(lines.length, s + count + context);
    const changed = new Set<number>();
    for (let i = s; i < s + count; i++) if (!same || lines[i] !== other[i]) changed.add(i - first);
    return { first: first + 1, lines: lines.slice(first, last), changed };
  };
  return {
    before: side(oldLines, removed, newLines),
    after: side(newLines, added, oldLines),
  };
}

/** The edit set with only the ticked changes; file operations always stay. */
export function ticked(changes: Change[], off: Record<string, boolean>): EditSet {
  const kept: Change[] = [];
  let edits = 0;
  changes.forEach((c, ci) => {
    if (c.kind !== "text") {
      kept.push(c);
      edits++;
      return;
    }
    const list = (c.edits ?? []).filter((_, ei) => !off[key(ci, ei)]);
    if (!list.length) return;
    kept.push({ ...c, edits: list });
    edits += list.length;
  });
  const files = new Set(kept.map((c) => c.path ?? c.to ?? ""));
  return { changes: kept, edits, files: files.size };
}

/** Where a file's text was when it moves before its text edits (`to` → `from`). */
export function textOf(p: PreviewState, path: string): string {
  if (path in p.texts) return p.texts[path] ?? "";
  const moved = p.changes.find((c) => c.kind === "rename" && c.to === path);
  return moved?.from ? (p.texts[moved.from] ?? "") : "";
}

// ---- actions -------------------------------------------------------------

/** Show an edit set in the preview, reading the files it touches. */
export async function openPreview(set: EditSet, label: string) {
  const changes = set.changes ?? [];
  let texts: Record<string, string>;
  try {
    texts = (await readTexts(changes)).texts;
  } catch (e) {
    notify({
      kind: "error",
      text: `${label}: nothing was changed: ${e instanceof Error ? e.message : e}`,
    });
    return;
  }
  const first = changes.findIndex((c) => c.kind === "text" && c.edits?.length);
  setState("p", {
    label,
    changes,
    texts,
    off: {},
    selected: first < 0 ? null : key(first, 0),
    notes: set.notes ?? [],
    done: set.done,
    after: set.after,
  });
  openView("refactoring", { singleton: true, where: "bottom" });
}

/** Multi-file edit sets go to the preview; the rest apply at once. */
export async function offerEditSet(set: EditSet, label: string) {
  const paths = new Set((set.changes ?? []).map((c) => c.path ?? c.from ?? ""));
  if (paths.size > 1) await openPreview(set, label);
  else await applyEditSet(set, label);
}

export function toggle(keys: string[], on: boolean) {
  setState(
    "p",
    produce((p) => {
      if (!p) return;
      for (const k of keys) {
        if (on) delete p.off[k];
        else p.off[k] = true;
      }
    }),
  );
}

export function select(k: string) {
  setState("p", "selected", k);
}

export function discard() {
  setState("p", null);
}

export async function applyPreview() {
  const p = state.p;
  if (!p) return;
  // The notes were read here.
  const set = { ...ticked(p.changes, p.off), done: p.done, after: p.after };
  if (isEmpty(set)) {
    notify({ kind: "info", text: `${p.label}: no changes are ticked.` });
    return;
  }
  const done = await applyEditSet(set, p.label, { expect: p.texts });
  if (done) setState("p", null);
}
