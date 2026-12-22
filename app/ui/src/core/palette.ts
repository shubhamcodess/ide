/**
 * Command palette state (docs/ui.md §10). One entry point for everything:
 * files by default, and prefix modes for commands, symbols, lines and help,
 * like VS Code's quick open. Commands can push a picker (theme, density, …)
 * that reuses the same surface with live preview.
 */
import { createSignal } from "solid-js";
import type { IconName } from "../kit/icons";

export interface PickItem {
  id: string;
  label: string;
  description?: string;
  icon?: IconName;
  /** A file: its own icon in place of `icon`. */
  file?: string;
  keys?: string;
  group?: string;
  disabled?: boolean;
  run: () => void;
  preview?: () => void;
}

export interface Picker {
  title: string;
  placeholder: string;
  items: (query: string) => PickItem[];
  onCancel?: () => void;
  /** The rows answer the text themselves; they are not matched against it again. */
  asTyped?: boolean;
  /** Text the field starts with (renaming starts from the current name). */
  initial?: string;
}

export interface Mode {
  prefix: string;
  name: string;
  placeholder: string;
}

/** Longest prefixes first; "" (files) is the default. */
export const MODES: Mode[] = [
  { prefix: ">", name: "Commands", placeholder: "Run a command" },
  { prefix: "@", name: "Symbols in file", placeholder: "Go to a symbol in this file" },
  {
    prefix: "#",
    name: "Symbols in workspace",
    placeholder: "Go to a class or symbol in any repository",
  },
  { prefix: ":", name: "Go to line", placeholder: "Type a line number" },
  { prefix: "?", name: "Help", placeholder: "What the prefixes do" },
  {
    prefix: "",
    name: "Files",
    placeholder: "Go to file. Type > for commands, : for a line, ? for help",
  },
];

export const [paletteOpen, setPaletteOpen] = createSignal(false);
export const [paletteText, setPaletteText] = createSignal("");
export const [picker, setPicker] = createSignal<Picker | null>(null);

export function openPalette(prefix = "") {
  setPicker(null);
  setPaletteText(prefix);
  setPaletteOpen(true);
}

export function openPicker(p: Picker) {
  setPicker(p);
  setPaletteText(p.initial ?? "");
  setPaletteOpen(true);
}

export function closePalette(cancelled: boolean) {
  const p = picker();
  setPaletteOpen(false);
  setPicker(null);
  setPaletteText("");
  if (cancelled) p?.onCancel?.();
}

export function modeOf(text: string): Mode {
  return MODES.find((m) => m.prefix !== "" && text.startsWith(m.prefix)) ?? (MODES.at(-1) as Mode);
}

/** Fuzzy match: in-order characters; returns score and matched positions. */
export function match(query: string, text: string): { score: number; hits: number[] } | null {
  if (!query) return { score: 1, hits: [] };
  const q = query.toLowerCase();
  const t = text.toLowerCase();
  const whole = t.indexOf(q);
  if (whole >= 0) {
    return {
      score: 100 - whole + (whole === 0 ? 50 : 0),
      hits: Array.from({ length: q.length }, (_, i) => whole + i),
    };
  }
  const hits: number[] = [];
  let from = 0;
  let score = 0;
  for (const ch of q) {
    if (ch === " ") continue;
    const j = t.indexOf(ch, from);
    if (j < 0) return null;
    score += j === from ? 3 : 1;
    hits.push(j);
    from = j + 1;
  }
  return { score, hits };
}

const RECENT_KEY = "ui.palette.recent.v1";

export function recent(): string[] {
  try {
    return JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]") as string[];
  } catch {
    return [];
  }
}

export function remember(id: string) {
  const next = [id, ...recent().filter((x) => x !== id)].slice(0, 8);
  localStorage.setItem(RECENT_KEY, JSON.stringify(next));
}
