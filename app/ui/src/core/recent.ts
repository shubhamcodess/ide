/**
 * Places one was at or changed something, newest first (IntelliJ's Recent
 * locations). Several close to each other in one file are one place.
 */
import { createSignal } from "solid-js";

export interface Spot {
  root: string;
  path: string;
  /** From 1. */
  line: number;
  /** What the line says. */
  text: string;
  edited: boolean;
}
const KEPT = "ui.places.recent.v1";
const MOST = 50;
const NEAR = 6;

const read = (): Spot[] => {
  try {
    const l = JSON.parse(localStorage.getItem(KEPT) ?? "[]");
    return Array.isArray(l) ? l.filter((s) => s?.root && s.path && s.line > 0) : [];
  } catch {
    return [];
  }
};
const [spots, setSpots] = createSignal(read());

export { spots };

/** The list with one more: a place near by in the same file moves up instead. */
export function withSpot(list: Spot[], s: Spot): Spot[] {
  const same = (x: Spot) =>
    x.path === s.path && x.root === s.root && Math.abs(x.line - s.line) <= NEAR;
  const edited = s.edited || list.some((x) => same(x) && x.edited);
  return [{ ...s, edited }, ...list.filter((x) => !same(x))].slice(0, MOST);
}

let timer: ReturnType<typeof setTimeout> | undefined;
export function wasAt(s: Spot) {
  const text = s.text.trim().slice(0, 160);
  // An empty line says nothing about where one was.
  if (!text) return;
  setSpots((l) => withSpot(l, { ...s, text }));
  clearTimeout(timer);
  timer = setTimeout(() => localStorage.setItem(KEPT, JSON.stringify(spots())), 500);
}
