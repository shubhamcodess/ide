/**
 * Moving, renaming and copying files with the code in them: `move.plan` says
 * what follows (packages, imports, full names), the edit set does it as one
 * step to undo. What changes other files is shown first (ADR-0051).
 */
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { applyEditSet, type EditSet, saveBeforeMove, type TextEdit } from "./apply";
import { openPreview } from "./preview";
import { openEditors, unsavedText, withWork } from "./state";

/** Paths inside the root. */
export interface Go {
  from: string;
  to: string;
}
interface Plan {
  changes: { kind: "text"; path: string; edits: TextEdit[] }[];
  moves: Go[];
  notes: string[];
  others: number;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const trim = (p: string) => p.replace(/[\\/]+$/, "");

/** Unsaved text of files in a folder, by the path in it. */
export function unsavedIn(root: string): Record<string, string> {
  const out: Record<string, string> = {};
  const base = `${trim(root)}/`;
  for (const [f, kept] of unsavedText)
    if (f.startsWith(base)) out[f.slice(base.length)] = kept.text;
  for (const [f, ed] of openEditors)
    if (f.startsWith(base) && ed.text() !== ed.savedText()) out[f.slice(base.length)] = ed.text();
  return out;
}

/** Whether something of that name is there already. */
export async function taken(root: string, paths: string[]): Promise<string[]> {
  const out: string[] = [];
  const known = new Map<string, Set<string>>();
  for (const p of paths) {
    const dir = p.split("/").slice(0, -1).join("/");
    let names = known.get(dir);
    if (!names) {
      names = await call<{ entries: { name: string }[] }>("file.list", { root, path: dir }).then(
        (r) => new Set(r.entries.map((e) => e.name)),
        () => new Set<string>(),
      );
      known.set(dir, names);
    }
    if (names.has(p.split("/").pop() ?? "")) out.push(p);
  }
  return out;
}

/**
 * Moves or copies; resolves once it is done, or shown for a look. `straight`
 * does without the look, as for a class renamed in its folder.
 */
export async function carry(
  root: string,
  moves: Go[],
  o: { label: string; done: string; copy?: boolean; straight?: boolean; after?: () => void },
): Promise<void> {
  const base = trim(root);
  const abs = (p: string) => `${base}/${p}`;
  const kind = o.copy ? "copy" : "move";
  try {
    for (const m of moves) await saveBeforeMove(abs(m.from));
    const plan = await withWork(
      "Finding what follows…",
      call<Plan>(
        "move.plan",
        { root: base, moves, copy: !!o.copy, twins: !o.copy, texts: unsavedIn(base) },
        60_000,
      ).catch((e): Plan => {
        // A folder with more files than anyone wrote: it goes as it is.
        if (!/^.*more than \d+ files/.test(message(e))) throw e;
        return {
          changes: [],
          moves: moves.map((m) => ({ from: abs(m.from), to: abs(m.to) })),
          notes: ["It has too many files to correct names in them."],
          others: 0,
        };
      }),
    );
    if (!plan) return;
    const set: EditSet = {
      changes: [...plan.moves.map((m) => ({ kind, ...m })), ...plan.changes],
      notes: plan.notes,
      done: o.done,
      after: o.after,
    };
    const look = !o.straight && (plan.others > 0 || plan.moves.length > moves.length);
    if (look) await openPreview(set, o.label);
    else await applyEditSet(set, o.label);
  } catch (e) {
    notify({ kind: "error", text: `${o.label}: nothing was changed: ${message(e)}` });
  }
}
