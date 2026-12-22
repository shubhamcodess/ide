/**
 * Follows files and folders on disk while they are on screen: whoever shows
 * one names it, and hears within a moment when it changed, by whatever hand
 * (this app, a terminal, Git, another program). Only what is shown is looked
 * at, and nothing while the window is hidden (ADR-0048).
 */
import { call } from "./rpc";

/** A file's or folder's mark: another one means it changed; null when it is gone. */
export type Stamp = string | null;
export interface Shown {
  /** What is on screen now, by path in the root, with its mark when last read. */
  paths: () => Record<string, Stamp>;
  changed: (path: string, stamp: Stamp) => void;
}

const WAIT_MS = 5000;
interface Follower {
  shown: Set<Shown>;
  turn: number;
  soon?: ReturnType<typeof setTimeout>;
}
const roots = new Map<string, Follower>();

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

async function run(root: string, f: Follower) {
  const mine = ++f.turn;
  while (mine === f.turn && document.visibilityState === "visible") {
    // Two may show the same file: the one that knows an older mark counts.
    const asked = [...f.shown].map((s) => ({ s, paths: s.paths() }));
    const paths = Object.assign({}, ...asked.map((a) => a.paths));
    if (!Object.keys(paths).length) return;
    try {
      const r = await call<{ changed: Record<string, Stamp> }>(
        "file.changed",
        { root, paths, wait_ms: WAIT_MS },
        30_000,
      );
      if (mine !== f.turn) return;
      for (const { s, paths: known } of asked)
        if (f.shown.has(s))
          for (const [p, stamp] of Object.entries(r.changed))
            if (p in known && known[p] !== stamp) s.changed(p, stamp);
      // A busy build writes all the time: a few looks a second are enough.
      if (Object.keys(r.changed).length) await pause(150);
    } catch {
      await pause(2000);
    }
  }
}

/** Asks anew, as what is on screen is different now. */
export function lookAgain(root: string) {
  const f = roots.get(root);
  if (!f) return;
  clearTimeout(f.soon);
  f.soon = setTimeout(() => void run(root, f), 50);
}

/** Follows what `shown` names; returns how to stop. */
export function followDisk(root: string, shown: Shown): () => void {
  let f = roots.get(root);
  if (!f) {
    f = { shown: new Set(), turn: 0 };
    roots.set(root, f);
  }
  const mine = f;
  mine.shown.add(shown);
  lookAgain(root);
  return () => {
    mine.shown.delete(shown);
    if (!mine.shown.size) {
      mine.turn++;
      clearTimeout(mine.soon);
    }
  };
}

document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") for (const root of roots.keys()) lookAgain(root);
});
