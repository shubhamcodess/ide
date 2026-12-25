/**
 * Safe delete: a class, method or field goes when nothing uses it; what still
 * does is listed first. Imports of it go along, and one undo brings all back.
 */

import { ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { applyEditSet, type Change, saveBeforeMove, type TextEdit, undoRefactoring } from "./apply";
import type { OutlineItem } from "./doc";
import type { Location } from "./lsp";
import { asMenu, listUsages, relative } from "./navigate";
import { activeSurface, openEditors, withWork } from "./state";

/** Whole lines, counted from 1. */
export interface Lines {
  first: number;
  last: number;
}
export interface Target {
  item: OutlineItem;
  /** What goes, with the comment and annotations above. */
  lines: Lines;
  /** The only class of its file, so that the file goes. */
  file: boolean;
}

const TYPES = /^(class|interface|enum|record|annotation|object)$/;
const LEAD = /^\s*(\/\/|\/?\*|@\w)/;

/** The innermost declaration whose name is on the line. */
function named(items: OutlineItem[], line: number, col: number): OutlineItem | null {
  let hit: OutlineItem | null = null;
  const visit = (list: OutlineItem[]) => {
    for (const o of list) {
      if (!o.generated && o.selection.start.line === line) {
        const on = col >= o.selection.start.col && col <= o.selection.start.col + o.name.length;
        if (on || !hit) hit = o;
        if (on) return true;
      }
      if (o.children && visit(o.children)) return true;
    }
    return false;
  };
  visit(items);
  return hit;
}

/** What would be deleted at a place, or why nothing can be. */
export function targetAt(
  lines: string[],
  outline: OutlineItem[],
  at: { line: number; col: number },
  fileName: string,
): Target | string {
  const item = named(outline, at.line, at.col);
  if (!item) return "Put the cursor on the name of a class, method or field where it is declared.";
  const { start, end } = item.range;
  let first = start.line;
  while (first > 0 && LEAD.test(lines[first - 1] ?? "")) first--;
  const before = (lines[start.line] ?? "").slice(0, start.col).trim();
  const after = (lines[end.line] ?? "").slice(end.col).trim();
  const alone = /^[;,]?\s*(\/\/.*)?$/.test(after);
  // Two on one line, a property among the parameters, the last constant before the methods.
  if (before || !alone || shares(outline, item))
    return `${item.name} shares its line with other code; delete it by hand.`;
  const kind = item.kind.toLowerCase();
  if (kind === "enum_member" && !after.startsWith(","))
    return `${item.name} is the last constant of its enum; delete it by hand.`;
  const tops = outline.filter((o) => !o.generated && !/^(package|module)$/.test(o.kind));
  const file = TYPES.test(kind) && tops.length === 1 && tops[0] === item && fileName === item.name;
  return { item, lines: { first: first + 1, last: end.line + 1 }, file };
}

/** `int a, b;`: both have the lines of the whole. */
function shares(items: OutlineItem[], item: OutlineItem): boolean {
  let found = false;
  const visit = (list: OutlineItem[]) => {
    const own = list.includes(item);
    for (const o of list) {
      if (own && o !== item && !o.generated && o.range.start.line === item.range.start.line)
        found = true;
      if (o.children) visit(o.children);
    }
  };
  visit(items);
  return found;
}

/** The edit that takes whole lines out, and one of two empty lines left beside each other. */
export function without(lines: string[], l: Lines): TextEdit {
  let { first, last } = l;
  const empty = (n: number) => n >= 1 && n <= lines.length && !(lines[n - 1] ?? "").trim();
  if (empty(first - 1) && (empty(last + 1) || /^\s*}/.test(lines[last] ?? ""))) first--;
  else if (empty(last + 1) && /\{\s*$/.test(lines[first - 2] ?? "")) last++;
  if (last < lines.length)
    return {
      range: { start: { line: first - 1, col: 0 }, end: { line: last, col: 0 } },
      text: "",
    };
  // The end of a file without a last line end: the one before goes.
  const prev = Math.max(0, first - 2);
  return {
    range: {
      start: first > 1 ? { line: prev, col: (lines[prev] ?? "").length } : { line: 0, col: 0 },
      end: { line: last - 1, col: (lines[last - 1] ?? "").length },
    },
    text: "",
  };
}

const isImport = (line: string) => /^\s*import\s/.test(line);

async function textsOf(list: Location[]) {
  const out = new Map<string, string[]>();
  for (const l of list) {
    if (!l.path || out.has(l.path)) continue;
    const at = relative(l.path);
    const open = openEditors.get(l.path)?.text();
    const text =
      open ??
      (at && (await call<{ text?: string | null }>("file.read", at).catch(() => null))?.text);
    out.set(l.path, (text ?? "").split(/\r?\n/));
  }
  return out;
}

export async function safeDelete() {
  const s = activeSurface();
  const lsp = s?.lsp();
  if (!s) return;
  if (!lsp?.ready) {
    notify({ kind: "info", text: "Safe delete needs the language server; it is not ready yet." });
    return;
  }
  const lines = s.text().split("\n");
  const fileName = (lsp.path.split("/").pop() ?? "").replace(/\.\w+$/, "");
  const t = targetAt(lines, s.outline(), s.at(), fileName);
  if (typeof t === "string") return notify({ kind: "info", text: t });
  const { item } = t;
  const at = item.selection.start;
  // A kind's node may start before its name: the name is what is asked about.
  const col = Math.max(at.col, (lines[at.line] ?? "").indexOf(item.name, at.col));
  const root = relative(lsp.path)?.root ?? lsp.path;
  await saveBeforeMove(root).catch(() => {});
  await lsp.flush();
  const called = !TYPES.test(item.kind.toLowerCase());
  const found = await withWork(
    `Looking for usages of ${item.name}`,
    Promise.all([
      usagesOf(lsp.path, at.line, col, false),
      usagesOf(lsp.path, at.line, col, true),
      called ? lsp.locate("implementation", at.line, col) : Promise.resolve([]),
    ]),
  ).catch((e: Error) => {
    // Not known is not the same as none.
    notify({ kind: "error", text: `Nothing was deleted: ${e.message}` });
    return null;
  });
  if (!found) return;
  const inside = (l: Location) =>
    l.path !== null &&
    lsp.owns(l.path) &&
    l.range.start.line + 1 >= t.lines.first &&
    l.range.start.line + 1 <= t.lines.last;
  const seen = new Set<string>();
  const all = found.flat().filter((l) => {
    const key = `${l.path ?? l.uri}:${l.range.start.line}:${l.range.start.character}`;
    if (inside(l) || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  const texts = await textsOf(all);
  const lineOf = (l: Location) => texts.get(l.path ?? "")?.[l.range.start.line] ?? "";
  const imports = all.filter((l) => l.path && isImport(lineOf(l)));
  const used = all.filter((l) => !imports.includes(l));

  const changes: Change[] = t.file
    ? [{ kind: "delete", path: lsp.path }]
    : [{ kind: "text", path: lsp.path, edits: [without(lines, t.lines)] }];
  for (const path of new Set(imports.map((l) => l.path ?? ""))) {
    const its = imports.filter((l) => l.path === path);
    const rows = [...new Set(its.map((l) => l.range.start.line))].sort((a, b) => b - a);
    changes.push({
      kind: "text",
      path,
      edits: rows.map((line) => ({
        range: { start: { line, col: 0 }, end: { line: line + 1, col: 0 } },
        text: "",
      })),
    });
  }
  const run = () =>
    void applyEditSet({ changes }, `Delete ${item.name}`).then((n) => {
      if (n)
        notify({
          kind: "success",
          text: t.file ? `${item.name} and its file were deleted.` : `${item.name} was deleted.`,
          actions: [{ label: "Undo", run: () => void undoRefactoring() }],
        });
    });
  const marked = lines
    .slice(t.lines.first - 1, at.line + 1)
    .flatMap((l) => l.match(/^\s*@(?!Override|Deprecated|Suppress)(\w+)/)?.[1] ?? []);
  if (!used.length && !marked.length) return run();
  const point = s.cursorPoint() ?? { x: 200, y: 200 };
  const list = () => listUsages(item.name, used);
  const say: MenuEntry[] = used.length
    ? (await asMenu(item.name, used, list, 6)).slice(0, -2)
    : [{ label: `Nothing in the code uses ${item.name}`, heading: true }];
  if (marked.length)
    say.push("-", {
      label: `@${marked.join(", @")}: a framework may use it`,
      heading: true,
    });
  openContextMenu(point.x, point.y, [
    ...say,
    "-",
    ...(used.length ? [{ label: "Open in Usages", run: list }] : []),
    { label: used.length ? "Delete all the same" : "Delete", danger: true, run },
  ]);
}

/** Unlike the search for usages, a failure is told: nothing may be deleted on a guess. */
async function usagesOf(path: string, line: number, character: number, others: boolean) {
  const workspace = ws()?.root;
  if (others && !workspace) return [];
  const r = await call<{ locations?: Location[]; skipped?: unknown[] }>(
    "lsp.references",
    {
      path,
      line,
      character,
      declaration: false,
      ...(others ? { workspace, others_only: true } : {}),
    },
    120_000,
  );
  return r.locations ?? [];
}
