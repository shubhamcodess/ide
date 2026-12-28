/**
 * What the IDE brings for agents (ADR-0133): hooks and instructions that are
 * there without writing them, switched on and given to agents one by one.
 */
import { createSignal } from "solid-js";
import { setLongSound } from "./agentPrefs";
import { readyToSound } from "./chime";
import { savePref } from "./prefs";
import type { ForWhom } from "./whom";

export type Kind = "hooks" | "instructions";
export interface Ready extends ForWhom {
  id: string;
  title: string;
  says: string;
  /** What it costs in time or words; hooks have it. */
  costs?: string;
  on: boolean;
  /** Whether it is on when nobody chose. */
  usual: boolean;
  /** The words of an instruction here; none where it was not read or has nothing to say. */
  text?: string | null;
  off_since?: number | null;
  why?: string;
}
export const KEY: Record<Kind, string> = {
  hooks: "ai.ready.hooks",
  instructions: "ai.ready.instructions",
};

const [all, setAll] = createSignal<Record<Kind, Ready[]>>({ hooks: [], instructions: [] });
export const ready = (kind: Kind) => all()[kind];
export const setReady = (kind: Kind, list: Ready[]) => setAll({ ...all(), [kind]: list });

/** Only what differs from the usual is kept, so that a better usual comes through. */
export function chosen(list: Ready[]) {
  const out: Record<string, Partial<ForWhom> & { on?: boolean }> = {};
  for (const r of list) {
    const is = {
      ...(r.on !== r.usual ? { on: r.on } : {}),
      ...(r.agents.length ? { agents: r.agents } : {}),
      ...(r.projects.length ? { projects: r.projects } : {}),
    };
    if (Object.keys(is).length) out[r.id] = is;
  }
  return out;
}

export async function choose(kind: Kind, id: string, more: Partial<ForWhom> & { on?: boolean }) {
  const before = ready(kind);
  const list = before.map((r) => (r.id === id ? { ...r, ...more } : r));
  // At once: the next click builds on it.
  setReady(kind, list);
  if (kind === "hooks" && id === "long" && more.on !== undefined) {
    setLongSound(more.on);
    if (more.on) readyToSound(true);
  }
  if (!(await savePref(KEY[kind], chosen(list)))) setReady(kind, before);
}
