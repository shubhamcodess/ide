/**
 * State of the two surfaces that ask for a name (docs/ui.md §10): the search
 * window, one place for files, classes, symbols, text and commands that opens
 * as it was left, and the picker, a short list a command puts one question with.
 */
import { createSignal } from "solid-js";
import type { IconName } from "../kit/icons";
import { type MenuEntry, setContextMenu } from "./menu";
import { isWild, wildMatch } from "./wild";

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
  /** How deep it stands in a tree. */
  depth?: number;
  /** A folder, open or not; Right and Left open and close it too. */
  open?: boolean;
  /** Choosing it leaves the list as it is. */
  stay?: boolean;
  /** All that can be done with it, opened beside the row; `direct` is done at once with ⌘ or Ctrl. */
  menu?: () => MenuEntry[];
  direct?: () => void;
  /** Letters that were found, when the rows answer the text themselves. */
  hits?: number[];
}

export interface Picker {
  title: string;
  placeholder: string;
  items: (query: string) => PickItem[];
  onCancel?: () => void;
  /** The rows answer the text themselves; they are not matched against it again. */
  asTyped?: boolean;
  /** Shown inside the search it was asked from, in place of the code. */
  inside?: boolean;
  /** Asked from the search, which comes back when nothing is chosen. */
  back?: boolean;
  /** Buttons beside the title, for the list as a whole. */
  tools?: { label: string; title: string; icon: IconName; busy: () => boolean; run: () => void }[];
  /** Quiet words before them. */
  says?: () => string;
  /** Text the field starts with (renaming starts from the current name). */
  initial?: string;
}

/** What the search window looks through; "all" is a little of each. */
export type Tab = "all" | "files" | "classes" | "symbols" | "here" | "text" | "commands";
export const TABS: { id: Tab; name: string; place: string; command?: string }[] = [
  {
    id: "all",
    name: "All",
    place: "Files, classes, symbols, text, commands",
    command: "ui.palette.open",
  },
  {
    id: "classes",
    name: "Classes",
    place: "Name of a class",
    command: "ui.palette.workspaceSymbols",
  },
  {
    id: "files",
    name: "Files",
    place: "Name of a file, or a part of its path",
    command: "ui.palette.files",
  },
  { id: "symbols", name: "Symbols", place: "Name of a method or field" },
  {
    id: "here",
    name: "In this file",
    place: "Name in the open file",
    command: "ui.palette.symbols",
  },
  { id: "text", name: "Text", place: "Text in any file" },
  { id: "commands", name: "Commands", place: "What to do", command: "ui.palette.commands" },
];
/** First letters that choose a tab, known from other editors. */
const PREFIX: Record<string, Tab> = { ">": "commands", "@": "here", "#": "symbols" };
/** The tab a first letter asks for, and the text after it. */
export function byPrefix(text: string): { tab: Tab; text: string } | null {
  const tab = PREFIX[text[0] ?? ""];
  // "#12" is a pull request, not a symbol.
  return tab && !/^#\d/.test(text) ? { tab, text: text.slice(1).trimStart() } : null;
}
/** ":12" or ":12:4". */
export function lineIn(text: string): { line: number; col: number } | null {
  const m = /^:(\d+)(?::(\d+))?$/.exec(text.trim());
  return m && Number(m[1]) > 0 ? { line: Number(m[1]), col: Number(m[2] ?? 1) || 1 } : null;
}

const LAST = "ui.search.last.v1";
const last = (): { tab: Tab; text: string } => {
  try {
    const l = JSON.parse(localStorage.getItem(LAST) ?? "null");
    if (TABS.some((t) => t.id === l?.tab)) return { tab: l.tab, text: String(l.text ?? "") };
  } catch {
    // Unreadable: it begins empty.
  }
  return { tab: "all", text: "" };
};
export const [searchOpen, setSearchOpen] = createSignal(false);
export const [searchTab, setSearchTab] = createSignal<Tab>(last().tab);
export const [searchText, setSearchText] = createSignal(last().text);
/** The chosen row, so that opening it again shows the same place. */
export const [searchRow, setSearchRow] = createSignal(0);
/** Stays while one opens results and works behind it. */
export const [searchStays, setSearchStays] = createSignal(false);
/** Goes up when the search field should have the keyboard, its text selected. */
export const [searchTick, setSearchTick] = createSignal(0);

/** The search as a tab, when that is in view: it is used instead of the window. */
export const [searchDocked, setSearchDocked] = createSignal(false);
/** Whether there is a pane beside the results that can show a picker. */
export const [searchPane, setSearchPane] = createSignal(false);

/** A command from the search may ask something: that belongs to the search. */
const ASKS_WITHIN = 5000;
let asked = Number.NEGATIVE_INFINITY;
export const askFromSearch = (yes: boolean) => {
  asked = yes ? performance.now() : Number.NEGATIVE_INFINITY;
};

/** Opens the search as it was left; a tab or a text when one is asked for. */
export function openSearch(tab?: Tab, text?: string) {
  if ((tab && tab !== searchTab()) || (text !== undefined && text !== searchText()))
    setSearchRow(0);
  if (tab) setSearchTab(tab);
  if (text !== undefined) setSearchText(text);
  askFromSearch(false);
  if (!searchDocked()) setSearchOpen(true);
  setSearchTick((n) => n + 1);
}
export function closeSearch() {
  if (picker()?.inside && !searchDocked()) closePalette(true);
  setSearchOpen(false);
  localStorage.setItem(LAST, JSON.stringify({ tab: searchTab(), text: searchText() }));
}

export const [paletteText, setPaletteText] = createSignal("");
export const [picker, setPicker] = createSignal<Picker | null>(null);
/** Something in front takes the keys. */
export const paletteOpen = () => {
  const p = picker();
  const works = searchDocked() || searchStays();
  return (p !== null && !(p.inside && works)) || (searchOpen() && !works);
};

export function openPicker(p: Picker) {
  const ours = performance.now() - asked < ASKS_WITHIN;
  const inside = ours && searchPane() && (searchOpen() || searchDocked());
  askFromSearch(false);
  if (!inside && searchOpen() && !searchStays()) closeSearch();
  setPaletteText(p.initial ?? "");
  setPicker({ ...p, inside, back: ours });
}

export function closePalette(cancelled: boolean) {
  const p = picker();
  setPicker(null);
  // A menu of one of its rows does not outlive it.
  setContextMenu(null);
  setPaletteText("");
  // What is chosen may lead to a next question, still of the search.
  askFromSearch(!cancelled && !!p?.back);
  if (!cancelled) return;
  p?.onCancel?.();
  if (p?.back) openSearch();
}

/** Fuzzy match: in-order characters; returns score and matched positions. */
export function match(query: string, text: string): { score: number; hits: number[] } | null {
  if (!query) return { score: 1, hits: [] };
  if (isWild(query)) return wildMatch(query.trim(), text);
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

/** A command is found by the words one types, in any order: loose letters find too much. */
export function matchWords(query: string, text: string): { score: number; hits: number[] } | null {
  const t = text.toLowerCase();
  const hits = new Set<number>();
  let score = 0;
  for (const word of query.toLowerCase().split(/\s+/).filter(Boolean)) {
    if (isWild(word)) {
      const m = wildMatch(word, text);
      if (!m) return null;
      score += m.score;
      for (const h of m.hits) hits.add(h);
      continue;
    }
    let at = t.indexOf(word);
    // The start of a word counts more than its middle.
    for (let i = at; i >= 0; i = t.indexOf(word, i + 1))
      if (i === 0 || !/[a-z0-9]/.test(t[i - 1] ?? "")) {
        at = i;
        score += 100;
        break;
      }
    if (at < 0) return null;
    score += 50 - Math.min(at, 50);
    for (let i = 0; i < word.length; i++) hits.add(at + i);
  }
  return { score, hits: [...hits] };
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

const FILES_KEY = "ui.recentFiles.v1";
export interface FileAt {
  root: string;
  path: string;
}
export function recentFiles(): FileAt[] {
  try {
    const l = JSON.parse(localStorage.getItem(FILES_KEY) ?? "[]");
    return Array.isArray(l) ? l.filter((f) => f?.root && f.path) : [];
  } catch {
    return [];
  }
}
export function rememberFile(f: FileAt) {
  const next = [f, ...recentFiles().filter((x) => x.path !== f.path || x.root !== f.root)];
  localStorage.setItem(
    FILES_KEY,
    JSON.stringify(next.slice(0, 60).map(({ root, path }) => ({ root, path }))),
  );
}
