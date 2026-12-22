/**
 * Editor actions for the code under the cursor that are not refactorings:
 * run the test there, copy its reference.
 */

import { ws } from "../core/layout";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { call } from "../core/rpc";
import { showBuild } from "./buildErrors";
import type { OutlineItem } from "./doc";
import { goTo } from "./goto";
import { relative } from "./navigate";
import { activeOutline, activeSurface } from "./state";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export interface Lens {
  line: number;
  kind: string;
  title: string;
  disabled?: string | null;
  run?: { command: string; params: Record<string, unknown> } | null;
}
interface Run {
  output?: string[];
  id: number;
  state: string;
  counts?: { total: number; passed: number; failed: number; errors: number; skipped: number };
  elapsed_ms?: number | null;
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
 * outside a method, and says how it went (the full test view comes with U5).
 */
export async function runTestAtCursor() {
  const s = activeSurface();
  if (!s) return;
  const line = s.at().line;
  let lenses: Lens[];
  try {
    const root = (await projectOf(s.file)) ?? ws()?.root;
    lenses = (await call<{ lenses: Lens[] }>("test.lenses", { path: root, file: s.file })).lenses;
  } catch (e) {
    notify({ kind: "error", text: `Tests could not be found: ${message(e)}` });
    return;
  }
  // The nearest test method at or above the cursor, else the class.
  const runnable = lenses.filter((l) => l.run && !l.disabled && l.kind !== "main");
  const lens =
    [...runnable].reverse().find((l) => l.kind === "test_method" && l.line <= line) ??
    runnable.find((l) => l.kind === "test_class");
  if (!lens?.run) {
    notify({ kind: "info", text: "There is no test here." });
    return;
  }
  await runLens(lens);
}

/** Runs one lens's tests and says how it went (the full test view comes with U5). */
export async function runLens(lens: Lens) {
  if (!lens.run) return;
  const label = lens.title.replace(/^Run (tests in )?/, "");
  notify({ kind: "info", text: `Running ${label}…` });
  try {
    const started = await call<Run>(lens.run.command, lens.run.params);
    let r = started;
    while (r.state === "running") {
      r = await call<Run>("test.status", { id: started.id, wait_ms: 30_000 }, 40_000);
    }
    const c = r.counts;
    const time = r.elapsed_ms ? ` in ${(r.elapsed_ms / 1000).toFixed(1)} s` : "";
    if (r.state !== "build_failed") showBuild([]);
    if (r.state === "passed")
      notify({ kind: "success", text: `${label}: ${c?.passed ?? 0} passed${time}.` });
    else if (r.state === "failed")
      notify({
        kind: "error",
        text: `${label}: ${(c?.failed ?? 0) + (c?.errors ?? 0)} failed, ${c?.passed ?? 0} passed${time}.`,
      });
    else if (r.state === "build_failed") {
      const { errors, first } = showBuild(r.output ?? []);
      const at = first && relative(first.path);
      notify({
        kind: "error",
        text: errors
          ? `${label}: the build failed with ${errors} ${errors === 1 ? "error" : "errors"}.`
          : `${label}: the build failed before the tests ran.`,
        actions:
          at && first
            ? [
                {
                  label: "Show the first",
                  run: () =>
                    goTo(
                      at.root,
                      at.path,
                      first.issue.range.start.line + 1,
                      first.issue.range.start.col + 1,
                    ),
                },
              ]
            : undefined,
      });
    } else notify({ kind: "info", text: `${label}: ${r.state.replace(/_/g, " ")}.` });
  } catch (e) {
    notify({ kind: "error", text: `${label} could not run: ${message(e)}` });
  }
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
