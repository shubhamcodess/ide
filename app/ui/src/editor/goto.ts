/**
 * Show a line of a file (in its editor if open, else open it first), and keep
 * a back/forward history of where jumps came from, like IntelliJ's Back/Forward.
 */
import { createSignal } from "solid-js";
import { openView } from "../core/layout";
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
