/**
 * Applies a language-server edit set to every file it touches (ADR-0020:
 * the server answers with edits, the editor writes them).
 *
 * 1. The whole set is checked first against the current texts (open editors'
 *    unsaved text, else disk) with `lsp.apply_edit`; if it does not fit,
 *    nothing is changed.
 * 2. Open editors get the edits as one undoable change each; other files are
 *    written only if they have not changed since they were read; renames,
 *    new files and deletions go through the file commands (deletions to the
 *    trash).
 * 3. The language servers are told which files changed on disk.
 * 4. One undo puts every file back, file by file, unless it changed since.
 *
 * Moves and copies of files and folders (`move`, `copy`) come first: the text
 * edits name a file by its path before the move, and are written where it is now.
 */
import { createSignal } from "solid-js";
import { bookmarksFollow } from "../core/bookmarks";
import { closeView, setViewProps, ws } from "../core/layout";
import { marksFollow } from "../core/marks";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { treeMoved } from "../views/newFile";
import type { Pos } from "./doc";
import { unix } from "./doc";
import { filesChanged, openEditors, setPendingGoto, unsavedText } from "./state";

export interface TextEdit {
  range: { start: Pos; end: Pos };
  text: string;
}
export interface Change {
  kind: string;
  path?: string;
  from?: string;
  to?: string;
  edits?: TextEdit[];
}
export interface EditSet {
  changes?: Change[];
  files?: number;
  edits?: number;
  /** What the person should know about it. */
  notes?: string[];
  /** What to say when it is done: "Moved Order.java to model". */
  done?: string;
  /** Once it was applied. */
  after?: () => void;
}
interface Preview {
  files: { path: string; text: string; created: boolean }[];
  deleted: string[];
  renamed: { from: string; to: string }[];
}

type Step =
  | { kind: "editor"; file: string; before: string; after: string }
  | {
      kind: "write";
      root: string;
      rel: string;
      before: string | null;
      after: string;
      version: string;
    }
  | { kind: "rename"; root: string; from: string; to: string }
  | { kind: "made"; root: string; path: string }
  | { kind: "delete"; trash: string };

interface Applied {
  label: string;
  steps: Step[];
}

/** The last refactoring, until the next one (for "Undo refactoring"). */
const [lastApplied, setLastApplied] = createSignal<Applied | null>(null);

export { lastApplied };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const trim = (p: string) => p.replace(/[\\/]+$/, "");

/** The workspace root that holds an absolute path, and the path inside it. */
export function locate(abs: string): { root: string; path: string } | null {
  const root = ws()?.root;
  if (!root) return null;
  const r = trim(root);
  if (!abs.startsWith(`${r}/`)) return null;
  return { root: r, path: abs.slice(r.length + 1) };
}

/** Close editors of a deleted file or folder that hold no unsaved text. */
export function closeDeleted(path: string) {
  const w = ws();
  if (!w) return;
  for (const [id, v] of Object.entries(w.views)) {
    const p = v.props as { root?: string; path?: string } | undefined;
    if (v.type !== "editor" || !p?.root || !p.path) continue;
    const f = `${trim(p.root)}/${p.path}`;
    if (f !== path && !f.startsWith(`${path}/`)) continue;
    const ed = openEditors.get(f);
    if (unsavedText.has(f) || (ed && ed.text() !== ed.savedText())) continue;
    closeView(id);
  }
}

/** Whether an edit set does nothing. Making, renaming and deleting files are not text edits. */
export const isEmpty = (set: EditSet) =>
  !(set.changes ?? []).some((c) => c.kind !== "text" || c.edits?.length);

/** Tabs of a moved file, or of files in a moved folder, stay where they are and show it there. */
export function followMove(from: string, to: string) {
  const w = ws();
  const at = locate(to);
  if (!w || !at) return;
  for (const [id, v] of Object.entries(w.views)) {
    const p = v.props as { root?: string; path?: string } | undefined;
    if (v.type !== "editor" || !p?.root || !p.path) continue;
    const file = `${trim(p.root)}/${p.path}`;
    if (file !== from && !file.startsWith(`${from}/`)) continue;
    const now = locate(to + file.slice(from.length));
    if (!now) continue;
    const ed = openEditors.get(file);
    if (ed) {
      const { line, col } = ed.at();
      setPendingGoto({ ...now, line: line + 1, col: col + 1 });
    }
    setViewProps(id, now);
  }
}

/** All that knows a file or folder by its path learns the new one. */
function followed(from: string, to: string) {
  followMove(from, to);
  marksFollow(from, to);
  bookmarksFollow(from, to);
  const [a, b] = [locate(from), locate(to)];
  if (a && b) treeMoved(a.root, a.path, b.path);
}

const goes = (c: Change) => (c.kind === "move" || c.kind === "copy") && !!c.from && !!c.to;
const under = (p: string, dir: string) => p === dir || p.startsWith(`${dir}/`);

/** Where a path is once the moves and copies of a set are done. */
export function movedTo(path: string, changes: Change[]): string {
  const c = changes.find((x) => goes(x) && under(path, x.from ?? ""));
  return c ? (c.to ?? "") + path.slice((c.from ?? "").length) : path;
}

/** Saves what is unsaved in a file, or in files of a folder, before it moves on disk. */
export async function saveBeforeMove(path: string) {
  const mine = (f: string) => f === path || f.startsWith(`${path}/`);
  for (const [f, ed] of openEditors) if (mine(f) && ed.text() !== ed.savedText()) await ed.save();
  for (const [f, kept] of unsavedText) {
    const at = locate(f);
    if (!mine(f) || !at) continue;
    const disk = await call<{ text: string | null; version: string }>("file.read", at);
    if (disk.text == null || unix(disk.text) !== kept.saved)
      throw new Error(`${at.path} changed outside; open it first`);
    await call("file.write", {
      ...at,
      text: kept.text,
      expected_version: disk.version,
      keep_eol: true,
    });
    unsavedText.delete(f);
  }
}

/**
 * The current text of every file a change set touches: an open editor's text,
 * else the file on disk with its version. Files the set creates may be missing.
 *
 * @throws when a file is outside the workspace, not text, or moves while its
 * editor holds unsaved text.
 */
export async function readTexts(changes: Change[]) {
  const renamed = new Set(changes.filter((c) => c.kind === "rename").map((c) => c.from ?? ""));
  const moved = (p: string) => renamed.has(p) || movedTo(p, changes) !== p;
  const texts: Record<string, string> = {};
  const versions = new Map<string, string>();
  const paths = new Set<string>();
  for (const c of changes) {
    if (goes(c)) continue;
    if (c.path) paths.add(c.path);
    if (c.from) paths.add(c.from);
  }
  for (const p of paths) {
    const ed = openEditors.get(p);
    const kept = unsavedText.get(p);
    if (!moved(p) && (ed || kept)) {
      texts[p] = ed ? ed.text() : (kept?.text ?? "");
      continue;
    }
    const at = locate(p);
    if (!at) throw new Error(`${p} is outside the open folder`);
    if (kept) throw new Error(`save ${at.path} first`);
    try {
      const f = await call<{ text: string | null; version: string }>("file.read", at);
      if (f.text == null) throw new Error(`${at.path} is too large or not text`);
      // A file that moves is moved on disk: its editor must hold no unsaved text.
      if (ed && unix(f.text) !== ed.text()) throw new Error(`save ${at.path} first`);
      texts[p] = unix(f.text);
      versions.set(p, f.version);
    } catch (e) {
      // A file the set creates does not exist yet.
      if (!changes.some((c) => c.kind === "create" && c.path === p)) throw e;
    }
  }
  return { texts, versions, moved };
}

/**
 * Applies an edit set; resolves with the number of files changed (0 when
 * nothing was changed). Errors are shown to the person, never thrown.
 * `expect` holds the texts a preview showed: if a file differs now, nothing
 * is changed.
 */
export async function applyEditSet(
  set: EditSet,
  label: string,
  opts: { expect?: Record<string, string> } = {},
): Promise<number> {
  const changes = set.changes ?? [];
  if (isEmpty(set)) {
    notify({ kind: "info", text: `${label}: nothing to change.` });
    return 0;
  }

  // 1. Read what is not in an editor, then check the whole set against it.
  let read: Awaited<ReturnType<typeof readTexts>>;
  try {
    for (const c of changes)
      if (c.from && (c.kind === "rename" || goes(c))) await saveBeforeMove(c.from);
    read = await readTexts(changes);
    for (const [p, t] of Object.entries(opts.expect ?? {})) {
      if (p in read.texts && read.texts[p] !== t) {
        const name = p.split("/").pop();
        throw new Error(`${name} changed since the preview; run the refactoring again`);
      }
    }
  } catch (e) {
    notify({ kind: "error", text: `${label}: nothing was changed: ${message(e)}` });
    return 0;
  }
  const { texts, versions, moved } = read;
  // Open editors and hidden tabs with unsaved text take edits in place, unsaved.
  const inEditor = (p: string) => (openEditors.has(p) || unsavedText.has(p)) && !moved(p);
  const whole = changes.filter(goes);
  const inFiles = changes.filter((c) => !goes(c));
  let preview: Preview = { files: [], deleted: [], renamed: [] };
  try {
    if (inFiles.length)
      preview = await call<Preview>("lsp.apply_edit", { edit: { changes: inFiles }, texts });
  } catch (e) {
    notify({ kind: "error", text: `${label}: nothing was changed: ${message(e)}` });
    return 0;
  }

  // 2. Change the files. Steps are kept so a failure part-way can be undone.
  const steps: Step[] = [];
  /** All files of it are one entry in local history. */
  const act = { action: crypto.randomUUID(), what: label };
  const announced: { path: string; kind: string }[] = [];
  const written = new Set<string>();
  try {
    for (const c of whole) {
      const [from, to] = [c.from ?? "", c.to ?? ""];
      const [a, b] = [locate(from), locate(to)];
      if (!b || (!a && c.kind === "move")) throw new Error(`${from} is outside the open folder`);
      if (c.kind === "move" && a) {
        await call("file.rename", { root: b.root, from: a.path, to: b.path, ...act });
        steps.push({ kind: "rename", root: b.root, from: a.path, to: b.path });
        announced.push({ path: from, kind: "deleted" });
      } else {
        await call("file.copy", { root: b.root, from, to: b.path, ...act }, 120_000);
        steps.push({ kind: "made", root: b.root, path: b.path });
      }
      announced.push({ path: to, kind: "created" });
    }
    for (const r of preview.renamed) {
      const a = locate(r.from);
      const b = locate(r.to);
      if (!a || !b) throw new Error(`${r.from} is outside the open folder`);
      await call("file.rename", { root: a.root, from: a.path, to: b.path, ...act });
      steps.push({ kind: "rename", root: a.root, from: a.path, to: b.path });
      announced.push({ path: r.from, kind: "deleted" }, { path: r.to, kind: "created" });
      const v = versions.get(r.from);
      if (v) versions.set(r.to, v);
      texts[r.to] = texts[r.from] ?? "";
    }
    for (const c of changes) {
      if (c.kind !== "text" || !c.path || !inEditor(c.path) || !c.edits?.length) continue;
      const ed = openEditors.get(c.path);
      const kept = unsavedText.get(c.path);
      const after = preview.files.find((f) => f.path === c.path)?.text;
      if (ed) {
        const before = ed.text();
        ed.applyEdits(c.edits);
        steps.push({ kind: "editor", file: c.path, before, after: ed.text() });
      } else if (kept && after !== undefined) {
        steps.push({ kind: "editor", file: c.path, before: kept.text, after });
        kept.text = after;
      }
    }
    for (const f of preview.files) {
      if (inEditor(f.path) || f.text === texts[f.path]) continue;
      const now = movedTo(f.path, whole);
      const at = locate(now);
      if (!at) throw new Error(`${now} is outside the open folder`);
      const known = versions.get(f.path);
      const w = await call<{ version: string }>("file.write", {
        ...at,
        text: f.text,
        expected_version: known ?? null,
        keep_eol: true,
        ...act,
      });
      steps.push({
        kind: "write",
        root: at.root,
        rel: at.path,
        before: known === undefined ? null : (texts[f.path] ?? null),
        after: f.text,
        version: w.version,
      });
      written.add(f.path);
      announced.push({ path: now, kind: known === undefined ? "created" : "changed" });
    }
    for (const p of preview.deleted) {
      if (moved(p)) continue;
      const at = locate(p);
      if (!at) throw new Error(`${p} is outside the open folder`);
      const d = await call<{ trash_id: string }>("file.delete", { ...at, ...act });
      steps.push({ kind: "delete", trash: d.trash_id });
      announced.push({ path: p, kind: "deleted" });
    }
  } catch (e) {
    await revert(steps);
    notify({
      kind: "error",
      text: `${label} stopped and was undone: ${message(e)}`,
    });
    return 0;
  }

  await typed(steps, act);
  // The tree and the tabs follow at once; the servers may be busy.
  for (const r of preview.renamed) followMove(r.from, r.to);
  for (const c of whole) if (c.kind === "move") followed(c.from ?? "", c.to ?? "");
  if (
    whole.length ||
    preview.renamed.length ||
    preview.deleted.length ||
    preview.files.some((f) => f.created)
  )
    filesChanged();

  // 3. Tell the language servers; open editors already told them.
  if (announced.length) {
    try {
      await call("lsp.files_changed", { changes: announced });
    } catch {
      // The server re-reads files when they are next opened.
    }
  }

  const files = new Set([
    ...steps.filter((s) => s.kind === "editor").map((s) => (s as { file: string }).file),
    ...written,
    ...preview.deleted.filter((p) => !moved(p)),
  ]).size;
  setLastApplied({ label, steps });
  await saveKotlin(steps);
  const count = inFiles.reduce((n, c) => n + (c.edits?.length ?? 1), 0);
  const renamed = preview.renamed[0];
  if (set.notes?.length) notify({ kind: "info", text: set.notes.join(" ") });
  if (whole.length) {
    const more = `${count} ${count === 1 ? "change" : "changes"} in ${files} ${files === 1 ? "file" : "files"}`;
    notify({
      kind: "success",
      text: count ? `${set.done ?? label}, with ${more}.` : `${set.done ?? label}.`,
      actions: [{ label: "Undo", run: () => void undoRefactoring() }],
    });
  } else if (files > 1 || renamed) {
    notify({
      kind: "success",
      text:
        files > 1
          ? `${label}: ${count} changes in ${files} files.`
          : `Renamed to ${renamed?.to.split("/").pop()}.`,
      actions: [{ label: "Undo", run: () => void undoRefactoring() }],
    });
  }
  set.after?.();
  return Math.max(files, preview.renamed.length + whole.length);
}

/** Texts that changed in editors are not on disk yet: local history hears of them here. */
async function typed(steps: Step[], act: { action: string; what: string }) {
  const mine = steps.filter((s) => s.kind === "editor");
  const root = ws()?.root;
  if (!mine.length || !root) return;
  const keep = (side: "before" | "after", more: object) => {
    const at = mine.map((s) => ({ path: locate(s.file)?.path ?? "", text: s[side] }));
    return call("localhistory.keep", { root, files: at.filter((f) => f.path), ...more });
  };
  try {
    await keep("before", { cause: "before" });
    await keep("after", { cause: "changed", ...act });
  } catch {
    // The change is made; undo works without it.
  }
}

/**
 * A change across both languages: Java knows Kotlin as it is saved, so open
 * Kotlin files are saved with it, or Java would show errors that are none.
 */
async function saveKotlin(steps: Step[]) {
  const names = steps.map((s) => ("file" in s ? s.file : "rel" in s ? s.rel : ""));
  if (!names.some((n) => n.endsWith(".java"))) return;
  for (const s of steps)
    if (s.kind === "editor" && s.file.endsWith(".kt")) await saveBeforeMove(s.file).catch(() => {});
}

/** The mounted editor of a written file, if one was opened since. */
const shownAt = (s: { root: string; rel: string }) => openEditors.get(`${s.root}/${s.rel}`);

/** Puts files back in reverse order; returns the files it could not restore. */
async function revert(steps: Step[]): Promise<string[]> {
  const skipped: string[] = [];
  for (const s of [...steps].reverse()) {
    try {
      if (s.kind === "editor") {
        const ed = openEditors.get(s.file);
        const kept = unsavedText.get(s.file);
        if (ed && ed.text() === s.after) ed.setText(s.before);
        else if (!ed && kept?.text === s.after) {
          if (s.before === kept.saved) unsavedText.delete(s.file);
          else kept.text = s.before;
        } else skipped.push(s.file);
      } else if (s.kind === "write" && s.before !== null && shownAt(s)) {
        // An editor opened on the written file since: undo through it, then save.
        const ed = shownAt(s);
        if (ed?.text() !== s.after) skipped.push(s.rel);
        else {
          ed.setText(s.before);
          await ed.save();
        }
      } else if (s.kind === "write") {
        if (s.before === null) await call("file.delete", { root: s.root, path: s.rel });
        else
          await call("file.write", {
            root: s.root,
            path: s.rel,
            text: s.before,
            expected_version: s.version,
            keep_eol: true,
          });
      } else if (s.kind === "rename") {
        await call("file.rename", { root: s.root, from: s.to, to: s.from });
      } else if (s.kind === "made") {
        await call("file.delete", { root: s.root, path: s.path });
        closeDeleted(`${s.root}/${s.path}`);
      } else {
        await call("file.restore", { id: s.trash });
      }
    } catch {
      skipped.push(
        s.kind === "editor"
          ? s.file
          : s.kind === "delete"
            ? s.trash
            : s.kind === "write"
              ? s.rel
              : s.kind === "made"
                ? s.path
                : s.to,
      );
    }
  }
  const back: { path: string; kind: string }[] = [];
  for (const s of steps) {
    if (s.kind === "write") back.push({ path: `${s.root}/${s.rel}`, kind: "changed" });
    if (s.kind === "made") back.push({ path: `${s.root}/${s.path}`, kind: "deleted" });
    if (s.kind === "rename")
      back.push(
        { path: `${s.root}/${s.to}`, kind: "deleted" },
        { path: `${s.root}/${s.from}`, kind: "created" },
      );
  }
  if (steps.some((s) => s.kind !== "editor")) filesChanged();
  for (const s of steps)
    if (s.kind === "rename") followed(`${s.root}/${s.to}`, `${s.root}/${s.from}`);
  if (back.length) await call("lsp.files_changed", { changes: back }).catch(() => {});
  return skipped;
}

/** Undo the last refactoring in every file it changed. */
export async function undoRefactoring() {
  const last = lastApplied();
  if (!last) {
    notify({ kind: "info", text: "There is nothing to undo." });
    return;
  }
  setLastApplied(null);
  const skipped = await revert(last.steps);
  await saveKotlin(last.steps);
  notify(
    skipped.length
      ? {
          kind: "error",
          text: `${last.label} undone, except ${skipped.length} file(s) changed since: ${skipped.join(", ")}`,
        }
      : { kind: "success", text: `${last.label} undone.` },
  );
}
