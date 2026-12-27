/**
 * What the bottom bar shows (docs/ui.md §10). It has four places: where one is,
 * what goes on, the file, and the project. What is switched off still shows
 * while it needs the person, such as a language server that failed.
 */
import { createSignal } from "solid-js";
import { savePref } from "./prefs";

export const PARTS = {
  path: { label: "Path of the file", on: true },
  symbols: { label: "Class and method at the cursor", on: true },
  position: { label: "Line and column", on: true },
  suggest: { label: "Suggestions on or off", on: true },
  author: { label: "Author of the line", on: false },
  encoding: { label: "Encoding", on: false },
  commits: { label: "Git identity", on: false },
  servers: { label: "Language servers", on: true },
  problems: { label: "Problems", on: true },
  agents: { label: "Agents and plan use", on: true },
  keys: { label: "Keymap", on: false },
  bell: { label: "Notifications", on: true },
} as const;
export type Part = keyof typeof PARTS;
export const PART_IDS = Object.keys(PARTS) as Part[];

type Choice = Partial<Record<Part, boolean>>;
export const BAR_KEY = "ui.status_bar";

/** What is stored, as far as it makes sense. */
export function barFrom(v: unknown): Choice {
  const x = (v ?? {}) as Record<string, unknown>;
  return Object.fromEntries(
    PART_IDS.filter((p) => typeof x[p] === "boolean").map((p) => [p, x[p]]),
  );
}
/** What the app is, over the corner of the bar. */
export const [aboutOpen, setAboutOpen] = createSignal(false);
const [choice, setChoice] = createSignal<Choice>({});
export const loadBar = (v: unknown) => setChoice(barFrom(v));
export const barShows = (p: Part) => choice()[p] ?? PARTS[p].on;

export async function saveBar(next: Choice) {
  const before = choice();
  setChoice(next);
  if (!(await savePref(BAR_KEY, next))) setChoice(before);
}
export const showPart = (p: Part, on: boolean) => saveBar({ ...choice(), [p]: on });
