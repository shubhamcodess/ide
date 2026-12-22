/** Rows of the Find in files list, and how one match is cut and coloured. */
import type { FileMatches, LineMatch } from "./find";
import { lineTokens, type Tok } from "./hoverText";

export type FindRow =
  | { kind: "file"; key: string; file: FileMatches; open: boolean }
  | { kind: "match"; key: string; file: FileMatches; match: LineMatch };

export const fileKey = (f: FileMatches) => `${f.root}/${f.path}`;

export function findRows(files: FileMatches[], closed: ReadonlySet<string>): FindRow[] {
  const out: FindRow[] = [];
  for (const file of files) {
    const key = fileKey(file);
    const open = !closed.has(key);
    out.push({ kind: "file", key, file, open });
    if (open)
      for (const match of file.matches)
        out.push({ kind: "match", key: `${key}:${match.line}:${match.col}`, file, match });
  }
  return out;
}

/** Text kept before a match, so it stays in view in a narrow panel and on very long lines. */
const BEFORE = 24;
const AFTER = 200;

export interface MatchLine {
  before: Tok[];
  hit: string;
  after: Tok[];
}

/** The line around a match in the code's colours, without its indent. */
export function matchLine(m: LineMatch): MatchLine {
  const lead = m.text.length - m.text.trimStart().length;
  let from = Math.min(lead, m.col);
  const cut = m.col - from > BEFORE + 8;
  if (cut) from = m.col - BEFORE;
  const to = Math.min(m.text.length, m.end_col + AFTER);
  const before: Tok[] = cut ? [{ text: "…", cls: "" }] : [];
  const after: Tok[] = [];
  let at = from;
  for (const t of lineTokens(m.text.slice(from, to))) {
    const end = at + t.text.length;
    if (at < m.col) before.push({ ...t, text: t.text.slice(0, m.col - at) });
    if (end > m.end_col) after.push({ ...t, text: t.text.slice(Math.max(0, m.end_col - at)) });
    at = end;
  }
  return { before, hit: m.text.slice(m.col, m.end_col), after };
}
