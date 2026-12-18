/**
 * Changing code through the language server: format, organise imports,
 * rename, fixes and refactorings. Edit sets go through `applyEditSet`, which
 * changes every file they touch and keeps one undo for all of them.
 */

import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { applyEditSet, type EditSet } from "./apply";
import { offerEditSet } from "./preview";
import { activeSurface } from "./state";

function session() {
  const s = activeSurface();
  const lsp = s?.lsp();
  if (!s || !lsp?.ready) {
    notify({ kind: "info", text: "Start the Java language server first (status line)." });
    return null;
  }
  return { s, lsp };
}

/** Some commands wrap the edit set (`{ edit, range }`); others return it directly. */
const apply = (result: EditSet & { edit?: EditSet }, label: string) =>
  applyEditSet(result.edit ?? result, label);
/** Like `apply`, but an edit set across files opens the preview first. */
const offer = (result: EditSet & { edit?: EditSet }, label: string) =>
  offerEditSet(result.edit ?? result, label);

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
              await offer(set, "Rename");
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
    else if (r.edit) await offer(r.edit, a.title);
  } catch (e) {
    notify({ kind: "error", text: `${a.title} failed: ${e instanceof Error ? e.message : e}` });
  }
}
