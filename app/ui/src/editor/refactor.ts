import { ws } from "../core/layout";
import { has } from "../core/wild";
/**
 * Changing code through the language server: format, organise imports,
 * rename, fixes and refactorings. Edit sets go through `applyEditSet`, which
 * changes every file they touch and keeps one undo for all of them.
 */

import { keyFor } from "../core/keymap";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { applyEditSet, type EditSet, locate, saveBeforeMove } from "./apply";
import { changeSignature } from "./changeSignature";
import type { LspFile } from "./lsp";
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
        return [{ id: "hint", label: "Type a valid name", disabled: true, run: () => {} }];
      }
      return [
        {
          id: name,
          label: `Rename to ${name}`,
          description: "in every file that uses it",
          run: async () => {
            try {
              // Other files are read as they are on disk.
              await saveBeforeMove(locate(ctx.lsp.path)?.root ?? ctx.lsp.path);
              await ctx.lsp.flush();
              const workspace = ws()?.root;
              const set = await call<EditSet>(
                "lsp.rename",
                {
                  path: ctx.lsp.path,
                  line: at.line,
                  character: at.col,
                  new_name: name,
                  ...(workspace ? { workspace } : {}),
                },
                120_000,
              );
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
  await actionPicker("Fixes and refactorings");
}

/** What a refactoring kind is called in the list. */
const REFACTOR_WORD: Record<string, string> = {
  "refactor.extract": "extract",
  "refactor.inline": "inline",
  "refactor.move": "move",
  "refactor.rewrite": "rewrite",
};

/**
 * Refactor this (IntelliJ ⌃T, VS Code ⌃⇧R): rename, then every refactoring the
 * server offers at the cursor or selection.
 */
export async function refactorThis() {
  await actionPicker("Refactor this", ["refactor"]);
}

/**
 * Generate (IntelliJ ⌘N / Alt+Insert): the server's source actions at the
 * cursor (constructors, getters and setters, toString, equals and hashCode,
 * override or implement methods); organise imports has its own key.
 */
export async function generate() {
  await actionPicker("Generate", ["source"]);
}

async function actionPicker(title: string, only?: string[]) {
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
      ...(only ? { only } : {}),
    });
    actions = (r.actions ?? []).filter(
      (a) => !(only?.[0] === "source" && (a.kind ?? "").startsWith("source.organizeImports")),
    );
  } catch (e) {
    notify({ kind: "error", text: `Fixes failed: ${e instanceof Error ? e.message : e}` });
    return;
  }
  if (!actions.length && only?.[0] !== "refactor") {
    notify({
      kind: "info",
      text: only ? `Nothing to ${title.toLowerCase()} here.` : "No fixes or refactorings here.",
    });
    return;
  }
  // Preferred fixes first, then fixes, then the rest; the server's order within each.
  const rank = (a: Action) => (a.preferred ? 0 : kindWord(a.kind) === "fix" ? 1 : 2);
  const sorted = actions
    .map((a, i) => ({ a, i }))
    .sort((x, y) => rank(x.a) - rank(y.a) || x.i - y.i);
  openPicker({
    title,
    placeholder: "Filter",
    items: (q) => {
      const needle = q.trim().toLowerCase();
      const refactoring = only?.[0] === "refactor";
      const word = (k?: string | null) =>
        refactoring
          ? (REFACTOR_WORD[(k ?? "").split(".").slice(0, 2).join(".")] ?? "refactor")
          : only
            ? ""
            : kindWord(k);
      const rename = {
        id: "rename",
        label: "Rename…",
        description: "symbol and its usages",
        keys: keyFor("code.rename"),
        run: renameSymbol,
      };
      const list = sorted
        .filter(({ a }) => !needle || has(a.title.toLowerCase(), needle))
        .map(({ a, i }) => ({
          id: String(i),
          label: a.title,
          description: a.disabled ?? word(a.kind),
          disabled: Boolean(a.disabled),
          run: () => void runAction(a),
        }));
      return refactoring && (!needle || "rename".includes(needle)) ? [rename, ...list] : list;
    },
  });
}

/** The fixes for a problem, best first, for the hover card. */
export async function quickFixes(
  lsp: LspFile,
  start: { line: number; col: number },
  end: { line: number; col: number },
): Promise<{ title: string; run: () => void }[]> {
  try {
    const r = await call<{ actions?: Action[] }>("lsp.code_actions", {
      path: lsp.path,
      line: start.line,
      character: start.col,
      end_line: end.line,
      end_character: end.col,
      only: ["quickfix"],
    });
    return (r.actions ?? [])
      .filter((a) => !a.disabled)
      .sort((a, b) => Number(b.preferred ?? false) - Number(a.preferred ?? false))
      .slice(0, 3)
      .map((a) => ({ title: a.title, run: () => void runAction(a) }));
  } catch {
    return [];
  }
}

async function runAction(a: Action) {
  const ctx = session();
  if (!ctx) return;
  try {
    const r = await call<{ edit?: EditSet; client_command?: { command: string } | null }>(
      "lsp.resolve_action",
      { path: ctx.lsp.path, action: a.action },
    );
    if (r.client_command?.command === "changeSignature") await changeSignature();
    else if (r.client_command)
      notify({ kind: "info", text: `${a.title}: this action is not supported yet.` });
    else if (r.edit) await offer(r.edit, a.title);
  } catch (e) {
    notify({ kind: "error", text: `${a.title} failed: ${e instanceof Error ? e.message : e}` });
  }
}
