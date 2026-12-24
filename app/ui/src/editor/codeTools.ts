/**
 * Editor actions for the code under the cursor that are not refactorings:
 * run the test there, copy its reference.
 */

import { ws } from "../core/layout";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { call } from "../core/rpc";
import type { OutlineItem } from "./doc";
import { activeOutline, activeSurface } from "./state";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export interface Lens {
  line: number;
  kind: string;
  title: string;
  disabled?: string | null;
  target?: {
    module?: string | null;
    class?: string;
    method?: string;
    main_class?: string;
  };
  run?: { command: string; params: Record<string, unknown> } | null;
}
const projects = new Map<string, string>();
/** The project a file is in: a workspace folder may hold many repositories. */
export async function projectOf(file: string): Promise<string | null> {
  const dir = file.replace(/[\\/][^\\/]*$/, "");
  const known = projects.get(dir);
  if (known) return known;
  const b = await call<{ root: string; tool: string | null }>("lsp.build_state", { path: file });
  if (!b.tool) return null;
  projects.set(dir, b.root);
  return b.root;
}

/**
 * Runs the test method at the cursor, or the test class when the cursor is
 * outside a method; a main method when the file has no test.
 */
export async function runTestAtCursor(debug = false) {
  const s = activeSurface();
  if (!s) return;
  const line = s.at().line;
  let lenses: Lens[];
  let root = "";
  try {
    root = (await projectOf(s.file)) ?? ws()?.root ?? "";
    lenses = (await call<{ lenses: Lens[] }>("test.lenses", { path: root, file: s.file })).lenses;
  } catch (e) {
    notify({ kind: "error", text: `Tests could not be found: ${message(e)}` });
    return;
  }
  // The nearest test method at or above the cursor, else the class.
  const runnable = lenses.filter((l) => l.target && !l.disabled);
  const lens =
    [...runnable].reverse().find((l) => l.kind === "test_method" && l.line <= line) ??
    runnable.find((l) => l.kind === "test_class") ??
    runnable[0];
  if (!lens) {
    notify({ kind: "info", text: "There is no test and no main method here." });
    return;
  }
  const { runLens } = await import("./runGutter");
  await runLens(lens, root, debug);
}

/** The outline items enclosing a line, outermost first. */
function enclosing(items: OutlineItem[], line: number): OutlineItem[] {
  for (const it of items) {
    if (it.range.start.line <= line && line <= it.range.end.line)
      return [it, ...enclosing(it.children ?? [], line)];
  }
  return [];
}

/** Copies `a.b.Class#member` (IntelliJ "Copy reference") for the cursor. */
export async function copyReference() {
  const s = activeSurface();
  if (!s) return;
  const text = s.text();
  const pkg = /^\s*package\s+([\w.]+)\s*;/m.exec(text)?.[1];
  const chain = enclosing(activeOutline(), s.at().line).filter((i) => i.kind !== "package");
  const types = chain.filter((i) => /class|interface|enum|record|annotation/.test(i.kind));
  const member = chain.at(-1);
  if (!types.length) {
    notify({ kind: "info", text: "Place the cursor inside a class to copy its reference." });
    return;
  }
  const type = [pkg, types.map((t) => t.name).join(".")].filter(Boolean).join(".");
  const ref = member && !types.includes(member) ? `${type}#${member.name}` : type;
  try {
    await copyToClipboard(ref);
    notify({ kind: "success", text: `Copied ${ref}` });
  } catch {
    notify({ kind: "error", text: "Copying is not allowed here." });
  }
}
