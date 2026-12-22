/** Comparisons made, kept per repository so each is one click away again. */
import { createSignal } from "solid-js";

export interface KeptCompare {
  from: string;
  /** Empty: the files as they are now. */
  to: string;
}
type Kept = Record<string, KeptCompare[]>;

const KEY = "ui.git.compares";
const MOST = 12;

function load(): Kept {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? (v as Kept) : {};
  } catch {
    return {};
  }
}
const [compares, setCompares] = createSignal<Kept>(load());

export { compares };

const same = (a: KeptCompare, b: KeptCompare) => a.from === b.from && a.to === b.to;
function save(root: string, list: KeptCompare[]) {
  const next = { ...compares(), [root]: list };
  if (!list.length) delete next[root];
  localStorage.setItem(KEY, JSON.stringify(next));
  setCompares(next);
}

/** Adds one on top; one that is in the list stays where it is. */
export function keepCompare(root: string, c: KeptCompare) {
  const had = compares()[root] ?? [];
  if (!had.some((x) => same(x, c))) save(root, [c, ...had].slice(0, MOST));
}
export const dropCompare = (root: string, c: KeptCompare) =>
  save(
    root,
    (compares()[root] ?? []).filter((x) => !same(x, c)),
  );

export const point = (r: string) => (/^[0-9a-f]{40}$/.test(r) ? r.slice(0, 8) : r);
export const compareName = (c: KeptCompare) => `${point(c.from)} ↔ ${c.to ? point(c.to) : "now"}`;
