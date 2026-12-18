/**
 * Changing code through the language server: format, organise imports and
 * rename. Edits for the open file go into the editor as one undoable change;
 * edits for other files are written by the daemon (`lsp.apply_edit`).
 */

import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import type { Pos } from "./doc";
import { activeSurface } from "./state";

interface Change {
  kind: string;
  path?: string;
  edits?: { range: { start: Pos; end: Pos }; text: string }[];
}
interface EditSet {
  changes?: Change[];
  files?: number;
  edits?: number;
}

function session() {
  const s = activeSurface();
  const lsp = s?.lsp();
  if (!s || !lsp?.ready) {
    notify({ kind: "info", text: "Start the Java language server first (status line)." });
    return null;
  }
  return { s, lsp };
}

/** Apply an edit set: this file in the editor, the rest by the daemon. */
async function apply(result: EditSet & { edit?: EditSet }, label: string) {
  // Some commands wrap the edit set ({ edit, range }); others return it directly.
  const set = result.edit ?? result;
  const ctx = session();
  if (!ctx) return;
  const mine = (set.changes ?? []).filter((c) => c.kind === "text" && c.path === ctx.lsp.path);
  const others = (set.changes ?? []).filter((c) => !mine.includes(c));
  for (const c of mine) if (c.edits?.length) ctx.s.applyEdits(c.edits);
  if (others.length) {
    try {
      await call("lsp.apply_edit", { edit: { changes: others } });
    } catch (e) {
      notify({
        kind: "error",
        text: `${label}: other files could not be changed: ${e instanceof Error ? e.message : e}`,
      });
      return;
    }
  }
  const n = set.edits ?? 0;
  if (!n) notify({ kind: "info", text: `${label}: nothing to change.` });
  else if ((set.files ?? 1) > 1)
    notify({ kind: "success", text: `${label}: ${n} changes in ${set.files} files.` });
}

export async function formatFile() {
  const ctx = session();
  if (!ctx) return;
  await ctx.lsp.flush();
  try {
    await apply(await call<EditSet>("lsp.format", { path: ctx.lsp.path }), "Format");
  } catch (e) {
    notify({ kind: "error", text: `Format failed: ${e instanceof Error ? e.message : e}` });
  }
}

export async function organizeImports() {
  const ctx = session();
  if (!ctx) return;
  await ctx.lsp.flush();
  try {
    await apply(
      await call<EditSet>("lsp.organize_imports", { path: ctx.lsp.path }),
      "Organise imports",
    );
  } catch (e) {
    notify({
      kind: "error",
      text: `Organise imports failed: ${e instanceof Error ? e.message : e}`,
    });
  }
}

export function renameSymbol() {
  const ctx = session();
  if (!ctx) return;
  const at = ctx.s.at();
  openPicker({
    title: "Rename symbol",
    placeholder: "New name",
    items: (q) => {
      const name = q.trim();
      if (!/^[A-Za-z_$][\w$]*$/.test(name)) {
        return [{ id: "hint", label: "Type a valid Java name", disabled: true, run: () => {} }];
      }
      return [
        {
          id: name,
          label: `Rename to ${name}`,
          description: "in every file that uses it",
          run: async () => {
            await ctx.lsp.flush();
            try {
              const set = await call<EditSet>("lsp.rename", {
                path: ctx.lsp.path,
                line: at.line,
                character: at.col,
                new_name: name,
              });
              await apply(set, "Rename");
            } catch (e) {
              notify({
                kind: "error",
                text: `Rename failed: ${e instanceof Error ? e.message : e}`,
              });
            }
          },
        },
      ];
    },
  });
}

interface Action {
  title: string;
  kind?: string | null;
  preferred?: boolean;
  disabled?: string | null;
  action: unknown;
}

/** The kind as a word: "quickfix" → "fix", "refactor.extract.variable" → "refactor". */
const KIND_WORD: Record<string, string> = {
  quickfix: "fix",
  refactor: "refactor",
  source: "source",
};
const kindWord = (k?: string | null) => (k ? (KIND_WORD[k.split(".")[0] ?? ""] ?? "") : "");

/** Fixes and refactorings the server offers at the cursor or selection. */
export async function codeActions() {
  const ctx = session();
  if (!ctx) return;
  const { start, end } = ctx.s.selection();
  await ctx.lsp.flush();
  let actions: Action[];
  try {
    const r = await call<{ actions?: Action[] }>("lsp.code_actions", {
      path: ctx.lsp.path,
      line: start.line,
      character: start.col,
      end_line: end.line,
      end_character: end.col,
    });
    actions = r.actions ?? [];
  } catch (e) {
    notify({ kind: "error", text: `Fixes failed: ${e instanceof Error ? e.message : e}` });
    return;
  }
  if (!actions.length) {
    notify({ kind: "info", text: "No fixes or refactorings here." });
    return;
  }
  // Preferred fixes first, then fixes, then the rest; the server's order within each.
  const rank = (a: Action) => (a.preferred ? 0 : kindWord(a.kind) === "fix" ? 1 : 2);
  const sorted = actions
    .map((a, i) => ({ a, i }))
    .sort((x, y) => rank(x.a) - rank(y.a) || x.i - y.i);
  openPicker({
    title: "Fixes and refactorings",
    placeholder: "Filter",
    items: (q) => {
      const needle = q.trim().toLowerCase();
      return sorted
        .filter(({ a }) => !needle || a.title.toLowerCase().includes(needle))
        .map(({ a, i }) => ({
          id: String(i),
          label: a.title,
          description: a.disabled ?? kindWord(a.kind),
          disabled: Boolean(a.disabled),
          run: () => void runAction(a),
        }));
    },
  });
}

async function runAction(a: Action) {
  const ctx = session();
  if (!ctx) return;
  try {
    const r = await call<{ edit?: EditSet; client_command?: { command: string } | null }>(
      "lsp.resolve_action",
      { path: ctx.lsp.path, action: a.action },
    );
    if (r.client_command)
      notify({ kind: "info", text: `${a.title}: this action is not supported yet.` });
    else if (r.edit) await apply(r.edit, a.title);
  } catch (e) {
    notify({ kind: "error", text: `${a.title} failed: ${e instanceof Error ? e.message : e}` });
  }
}
