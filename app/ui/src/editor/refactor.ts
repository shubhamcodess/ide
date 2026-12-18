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
