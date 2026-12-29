/** What the search window lists: groups in their order, each thing once. */
import type { IconName } from "../kit/icons";

export type Group =
  | "Classes"
  | "Files"
  | "Symbols"
  | "Run"
  | "Build"
  | "Commands"
  | "Text"
  | "Recent files"
  | "Recent commands"
  | "";
export interface Place {
  root: string;
  path: string;
  /** 1-based; a file as a whole has none. */
  line?: number;
  /** Columns of what was found, 0-based. */
  from?: number;
  to?: number;
}
export interface Hit {
  id: string;
  label: string;
  hits: number[];
  description?: string;
  /** One of these stands before the name. */
  icon?: IconName;
  file?: string;
  kind?: string;
  keys?: string;
  /** A line of code found by its text: shown in the colours of code. */
  code?: { text: string; from: number; to: number };
  at?: Place;
  group: Group;
  run: () => void;
}

const stem = (path: string) => (path.split("/").pop() ?? path).replace(/\.[^.]+$/, "");
/** A few of each, a group with the very name one typed first; a class is not listed as its file again. */
export function mixed(
  groups: { group: Group; hits: Hit[] }[],
  query: string,
  few: Partial<Record<Group, number>>,
): { group: Group; hits: Hit[]; more: number }[] {
  const classes = new Set(
    groups
      .filter((g) => g.group === "Classes")
      .flatMap((g) => g.hits)
      .map((h) => h.at && stem(h.at.path) === h.label && `${h.at.root}|${h.at.path}`),
  );
  const q = query.trim().toLowerCase();
  const exact = (h: Hit) =>
    h.label.toLowerCase() === q || (h.file && stem(h.file).toLowerCase() === q);
  return groups
    .map((g) => {
      const hits =
        g.group === "Files"
          ? g.hits.filter((h) => !classes.has(h.at && `${h.at.root}|${h.at.path}`))
          : g.hits;
      const n = few[g.group] ?? hits.length;
      return { group: g.group, hits: hits.slice(0, n), more: Math.max(0, hits.length - n) };
    })
    .filter((g) => g.hits.length)
    .sort((a, b) => Number(b.hits.some(exact)) - Number(a.hits.some(exact)));
}

/** The letter before a symbol and the colour it has in code. */
export function badge(kind: string): { letter: string; tone: string } {
  if (/^(interface|trait)$/.test(kind)) return { letter: "I", tone: "type" };
  if (kind === "enum") return { letter: "E", tone: "type" };
  if (kind === "record") return { letter: "R", tone: "type" };
  if (kind === "annotation") return { letter: "@", tone: "annot" };
  if (kind === "object") return { letter: "O", tone: "type" };
  if (/class|struct/.test(kind)) return { letter: "C", tone: "type" };
  if (/method|function|constructor/.test(kind)) return { letter: "m", tone: "fn" };
  if (/package|module/.test(kind)) return { letter: "p", tone: "annot" };
  return { letter: "f", tone: "number" };
}
