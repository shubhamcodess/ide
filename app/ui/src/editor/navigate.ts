/**
 * Navigation results from the language server: one location opens directly;
 * several (usages, implementations) go to the References view.
 */
import { createSignal } from "solid-js";
import { openView, ws } from "../core/layout";
import { notify } from "../core/notify";
import { goTo } from "./goto";
import type { LocateKind, Location } from "./lsp";
import { activeSurface } from "./state";

export const [references, setReferences] = createSignal<{
  title: string;
  items: Location[];
} | null>(null);

const TITLE: Record<LocateKind, string> = {
  definition: "Definitions",
  implementation: "Implementations",
  type_definition: "Type definitions",
  references: "Usages",
};

/** Workspace-relative path, or null when the file is outside the workspace (a library). */
export function relative(path: string | null): { root: string; path: string } | null {
  const root = ws()?.root;
  if (!path || !root) return null;
  const r = root.replace(/[\\/]+$/, "");
  return path.startsWith(`${r}/`) ? { root: r, path: path.slice(r.length + 1) } : null;
}

export function show(l: Location) {
  const rel = relative(l.path);
  if (!rel) {
    notify({
      kind: "info",
      text: "That symbol is in a library; viewing library sources comes with a later step.",
    });
    return;
  }
  goTo(rel.root, rel.path, l.range.start.line + 1, l.range.start.character + 1);
}

export function openLocations(list: Location[], kind: LocateKind) {
  if (!list.length) {
    notify({ kind: "info", text: `No ${TITLE[kind].toLowerCase()} found here.` });
    return;
  }
  if (list.length === 1 && kind !== "references") {
    const only = list[0];
    if (only) show(only);
    return;
  }
  setReferences({ title: TITLE[kind], items: list });
  openView("references", { singleton: true, where: "bottom" });
}

/** Run a navigation from the cursor of the active editor. */
export async function navigate(kind: LocateKind) {
  const s = activeSurface();
  if (!s) return;
  openLocations(await s.locate(kind), kind);
}
