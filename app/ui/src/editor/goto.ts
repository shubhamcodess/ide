/**
 * Show a line of a file (in its editor if open, else open it first), and keep
 * a back/forward history of where jumps came from, like IntelliJ's Back/Forward.
 */
import { createSignal } from "solid-js";
import { openView } from "../core/layout";
import { wasAt } from "../core/recent";
import { activeFile, activeSurface, cursor, setPendingGoto } from "./state";

interface Place {
  root: string;
  path: string;
  line: number;
  col: number;
}

const LIMIT = 50;
const [back, setBack] = createSignal<Place[]>([]);
const [forward, setForward] = createSignal<Place[]>([]);

export { back, forward };

function here(): Place | null {
  const f = activeFile();
  const c = cursor();
  return f && c ? { root: f.root, path: f.path, line: c.line, col: c.col } : null;
}

/** Remembers a place for Recent places, with what its line says. */
export function noted(p: Place, edited: boolean, text?: string) {
  const s = activeSurface();
  const f = activeFile();
  const says =
    text ??
    (s && f?.root === p.root && f.path === p.path ? s.text().split("\n")[p.line - 1] : undefined);
  if (says) wasAt({ root: p.root, path: p.path, line: p.line, text: says, edited });
}

function show(p: Place) {
  const f = activeFile();
  const s = activeSurface();
  if (s && f && f.root === p.root && f.path === p.path) {
    s.gotoLine(p.line, p.col);
    return;
  }
  setPendingGoto(p);
  openView("editor", { props: { root: p.root, path: p.path } });
}

/** Jump, remembering where we were. */
export function goTo(root: string, path: string, line: number, col = 1) {
  const from = here();
  if (from && !(from.root === root && from.path === path && from.line === line)) {
    setBack((b) => [...b, from].slice(-LIMIT));
    setForward([]);
    noted(from, false);
  }
  show({ root, path, line, col });
}

export function goBack() {
  const b = back();
  const to = b.at(-1);
  if (!to) return;
  const from = here();
  setBack(b.slice(0, -1));
  if (from) setForward((f) => [...f, from].slice(-LIMIT));
  show(to);
}

export function goForward() {
  const f = forward();
  const to = f.at(-1);
  if (!to) return;
  const from = here();
  setForward(f.slice(0, -1));
  if (from) setBack((b) => [...b, from].slice(-LIMIT));
  show(to);
}
