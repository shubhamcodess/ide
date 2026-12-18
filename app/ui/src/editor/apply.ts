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
 */
import { createSignal } from "solid-js";
import { closeView, openView, ws } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import type { Pos } from "./doc";
import { openEditors } from "./state";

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
}
interface Preview {
  files: { path: string; text: string; created: boolean }[];
  deleted: string[];
  renamed: { from: string; to: string }[];
}

type Step =
  | { kind: "editor"; file: string; before: string; after: string }
  | { kind: "write"; root: string; rel: string; before: string | null; version: string }
  | { kind: "rename"; root: string; from: string; to: string }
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
function locate(abs: string): { root: string; path: string } | null {
  const root = ws()?.root;
  if (!root) return null;
  const r = trim(root);
  if (!abs.startsWith(`${r}/`)) return null;
  return { root: r, path: abs.slice(r.length + 1) };
}

/** Close editors showing `from` and open `to` in their place. */
function followMove(from: string, to: string) {
  const w = ws();
  const at = locate(to);
  if (!w || !at) return;
  for (const [id, v] of Object.entries(w.views)) {
    const p = v.props as { root?: string; path?: string } | undefined;
    if (v.type === "editor" && p?.root && p.path && `${trim(p.root)}/${p.path}` === from) {
      closeView(id);
      openView("editor", { props: { root: at.root, path: at.path } });
    }
  }
}

/**
 * Applies an edit set; resolves with the number of files changed (0 when
 * nothing was changed). Errors are shown to the person, never thrown.
 */
export async function applyEditSet(set: EditSet, label: string): Promise<number> {
  const changes = set.changes ?? [];
  if (!changes.length || !(set.edits ?? 1)) {
    notify({ kind: "info", text: `${label}: nothing to change.` });
    return 0;
  }
  const renamedFrom = new Set(changes.filter((c) => c.kind === "rename").map((c) => c.from ?? ""));
  const inEditor = (p: string) => openEditors.has(p) && !renamedFrom.has(p);

  // 1. Read what is not in an editor, then check the whole set against it.
  const texts: Record<string, string> = {};
  const versions = new Map<string, string>();
  const paths = new Set<string>();
  for (const c of changes) {
    if (c.path) paths.add(c.path);
    if (c.from) paths.add(c.from);
  }
  try {
    for (const p of paths) {
      const ed = openEditors.get(p);
      if (ed && !renamedFrom.has(p)) {
        texts[p] = ed.text();
        continue;
      }
      const at = locate(p);
      if (!at) throw new Error(`${p} is outside this workspace`);
      try {
        const f = await call<{ text: string | null; version: string }>("file.read", at);
        if (f.text == null) throw new Error(`${at.path} is too large or not text`);
        // A file that moves is moved on disk: its editor must hold no unsaved text.
        if (ed && f.text !== ed.text()) throw new Error(`save ${at.path} first`);
        texts[p] = f.text;
        versions.set(p, f.version);
      } catch (e) {
        // A file the set creates does not exist yet.
        if (!changes.some((c) => c.kind === "create" && c.path === p)) throw e;
      }
    }
  } catch (e) {
    notify({ kind: "error", text: `${label}: nothing was changed: ${message(e)}` });
    return 0;
  }
  let preview: Preview;
  try {
    preview = await call<Preview>("lsp.apply_edit", { edit: { changes }, texts });
  } catch (e) {
    notify({ kind: "error", text: `${label}: nothing was changed: ${message(e)}` });
    return 0;
  }

  // 2. Change the files. Steps are kept so a failure part-way can be undone.
  const steps: Step[] = [];
  const announced: { path: string; kind: string }[] = [];
  const written = new Set<string>();
  try {
    for (const r of preview.renamed) {
      const a = locate(r.from);
      const b = locate(r.to);
      if (!a || !b) throw new Error(`${r.from} is outside this workspace`);
      await call("file.rename", { root: a.root, from: a.path, to: b.path });
      steps.push({ kind: "rename", root: a.root, from: a.path, to: b.path });
      announced.push({ path: r.from, kind: "deleted" }, { path: r.to, kind: "created" });
      const v = versions.get(r.from);
      if (v) versions.set(r.to, v);
      texts[r.to] = texts[r.from] ?? "";
    }
    for (const c of changes) {
      if (c.kind !== "text" || !c.path || !inEditor(c.path) || !c.edits?.length) continue;
      const ed = openEditors.get(c.path);
      if (!ed) continue;
      const before = ed.text();
      ed.applyEdits(c.edits);
      steps.push({ kind: "editor", file: c.path, before, after: ed.text() });
    }
    for (const f of preview.files) {
      if (inEditor(f.path) || f.text === texts[f.path]) continue;
      const at = locate(f.path);
      if (!at) throw new Error(`${f.path} is outside this workspace`);
      const known = versions.get(f.path);
      const w = await call<{ version: string }>("file.write", {
        ...at,
        text: f.text,
        expected_version: known ?? null,
      });
      steps.push({
        kind: "write",
        root: at.root,
        rel: at.path,
        before: known === undefined ? null : (texts[f.path] ?? null),
        version: w.version,
      });
      written.add(f.path);
      announced.push({ path: f.path, kind: known === undefined ? "created" : "changed" });
    }
    for (const p of preview.deleted) {
      if (renamedFrom.has(p)) continue;
      const at = locate(p);
      if (!at) throw new Error(`${p} is outside this workspace`);
      const d = await call<{ trash_id: string }>("file.delete", at);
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

  // 3. Tell the language servers; open editors already told them.
  if (announced.length) {
    try {
      await call("lsp.files_changed", { changes: announced });
    } catch {
      // The server re-reads files when they are next opened.
    }
  }
  for (const r of preview.renamed) followMove(r.from, r.to);

  const files = new Set([
    ...steps.filter((s) => s.kind === "editor").map((s) => (s as { file: string }).file),
    ...written,
    ...preview.deleted,
  ]).size;
  setLastApplied({ label, steps });
  const count = changes.reduce((n, c) => n + (c.edits?.length ?? 1), 0);
  if (files > 1) {
    notify({
      kind: "success",
      text: `${label}: ${count} changes in ${files} files.`,
      actions: [{ label: "Undo", run: () => void undoRefactoring() }],
    });
  }
  return files;
}

/** Puts files back in reverse order; returns the files it could not restore. */
async function revert(steps: Step[]): Promise<string[]> {
  const skipped: string[] = [];
  for (const s of [...steps].reverse()) {
    try {
      if (s.kind === "editor") {
        const ed = openEditors.get(s.file);
        if (!ed || ed.text() !== s.after) skipped.push(s.file);
        else ed.setText(s.before);
      } else if (s.kind === "write") {
        if (s.before === null) await call("file.delete", { root: s.root, path: s.rel });
        else
          await call("file.write", {
            root: s.root,
            path: s.rel,
            text: s.before,
            expected_version: s.version,
          });
      } else if (s.kind === "rename") {
        await call("file.rename", { root: s.root, from: s.to, to: s.from });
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
              : s.to,
      );
    }
  }
  const back: { path: string; kind: string }[] = [];
  for (const s of steps) {
    if (s.kind === "write") back.push({ path: `${s.root}/${s.rel}`, kind: "changed" });
    if (s.kind === "rename")
      back.push(
        { path: `${s.root}/${s.to}`, kind: "deleted" },
        { path: `${s.root}/${s.from}`, kind: "created" },
      );
  }
  if (back.length) await call("lsp.files_changed", { changes: back }).catch(() => {});
  for (const s of steps)
    if (s.kind === "rename") followMove(`${s.root}/${s.to}`, `${s.root}/${s.from}`);
  return skipped;
}

/** Undo the last refactoring in every file it changed. */
export async function undoRefactoring() {
  const last = lastApplied();
  if (!last) {
    notify({ kind: "info", text: "There is no refactoring to undo." });
    return;
  }
  setLastApplied(null);
  const skipped = await revert(last.steps);
  notify(
    skipped.length
      ? {
          kind: "error",
          text: `${last.label} undone, except ${skipped.length} file(s) changed since: ${skipped.join(", ")}`,
        }
      : { kind: "success", text: `${last.label} undone.` },
  );
}
