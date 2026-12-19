/** Call and type hierarchies (U2): what the Hierarchy view shows, from the cursor. */
import { createSignal } from "solid-js";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { activeSurface } from "./state";

export type HierarchyKind = "calls" | "types";
export interface HierarchyStart {
  kind: HierarchyKind;
  path: string;
  line: number;
  character: number;
}

export const [hierarchyStart, setHierarchyStart] = createSignal<HierarchyStart | null>(null);

export const DIRECTIONS: Record<HierarchyKind, [string, string][]> = {
  calls: [
    ["incoming", "Callers"],
    ["outgoing", "Callees"],
  ],
  types: [
    ["supertypes", "Supertypes"],
    ["subtypes", "Subtypes"],
  ],
};

/** Opens the Hierarchy view for the symbol at the cursor. */
export function showHierarchy(kind: HierarchyKind) {
  const s = activeSurface();
  const lsp = s?.lsp();
  if (!s || !lsp?.ready) {
    notify({ kind: "info", text: "Start the Java language server first (status line)." });
    return;
  }
  const at = s.at();
  setHierarchyStart({ kind, path: lsp.path, line: at.line, character: at.col });
  openView("hierarchy", { singleton: true, where: "bottom" });
}
