/**
 * Show a line of a file (in its editor if open, else open it first), and tell
 * the trail of Back and Forward where the jump came from.
 */
import { wasAt } from "../core/recent";
import { activeFile, activeSurface } from "./state";
import { leaving, type Place, placeHere, showPlace } from "./trail";

/** Remembers a place for Recent places, with what its line says. */
export function noted(p: Place, edited: boolean, text?: string) {
  const s = activeSurface();
  const f = activeFile();
  const says =
    text ??
    (s && f?.root === p.root && f.path === p.path ? s.text().split("\n")[p.line - 1] : undefined);
  if (says) wasAt({ root: p.root, path: p.path, line: p.line, text: says, edited });
}

/** Jump, remembering where we were. */
export function goTo(root: string, path: string, line: number, col = 1, to?: number) {
  const from = placeHere();
  if (from && !(from.root === root && from.path === path && from.line === line)) {
    leaving(from);
    noted(from, false);
  }
  showPlace({ root, path, line, col, to });
}
