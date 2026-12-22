/**
 * Three-way merge by lines: what only one side changed is merged by itself,
 * what both changed differently is a clash for the person. As git does, changes
 * that touch each other count as one, so nothing is merged on a guess.
 */
import { diffLines, type LineEdit } from "./lineDiff";

/** Lines from..to (0-based, `to` not included). */
export type Span = [number, number];
export type Side = "mine" | "theirs";
export interface Region {
  kind: "mine" | "theirs" | "same" | "clash";
  base: Span;
  mine: Span;
  theirs: Span;
  result: Span;
}
export interface Merged {
  lines: string[];
  regions: Region[];
}

export const linesOf = (text: string) => text.split(/\r?\n/);

export function merge3(base: string[], mine: string[], theirs: string[]): Merged {
  const queues = { mine: diffLines(base, mine), theirs: diffLines(base, theirs) };
  const shift = { mine: 0, theirs: 0 };
  const lines: string[] = [];
  const regions: Region[] = [];
  let at = 0;
  for (;;) {
    const first = Math.min(
      queues.mine[0]?.a[0] ?? Number.POSITIVE_INFINITY,
      queues.theirs[0]?.a[0] ?? Number.POSITIVE_INFINITY,
    );
    if (first === Number.POSITIVE_INFINITY) break;
    const group: Record<Side, LineEdit[]> = { mine: [], theirs: [] };
    let end = first;
    for (let grew = true; grew; ) {
      grew = false;
      for (const s of ["mine", "theirs"] as const) {
        const next = queues[s][0];
        if (!next || next.a[0] > end) continue;
        group[s].push(next);
        queues[s].shift();
        end = Math.max(end, next.a[1]);
        grew = true;
      }
    }
    const spanOf = (s: Side): Span => {
      const from = first + shift[s];
      for (const e of group[s]) shift[s] += e.b[1] - e.b[0] - (e.a[1] - e.a[0]);
      return [from, end + shift[s]];
    };
    const m = spanOf("mine");
    const t = spanOf("theirs");
    const mineText = mine.slice(...m);
    const theirText = theirs.slice(...t);
    const same =
      mineText.length === theirText.length && mineText.every((l, i) => l === theirText[i]);
    const kind = !group.theirs.length
      ? "mine"
      : !group.mine.length
        ? "theirs"
        : same
          ? "same"
          : "clash";
    lines.push(...base.slice(at, first));
    const from = lines.length;
    // A clash starts as it was before either change, until one is chosen.
    lines.push(
      ...(kind === "clash" ? base.slice(first, end) : kind === "theirs" ? theirText : mineText),
    );
    regions.push({ kind, base: [first, end], mine: m, theirs: t, result: [from, lines.length] });
    at = end;
  }
  lines.push(...base.slice(at));
  return { lines, regions };
}

/** Where the places of a merge are in an answer given before. */
export function placeIn(merged: Merged, answer: string[]): Region[] {
  const changes = diffLines(merged.lines, answer);
  const place = (line: number, end: boolean) => {
    let shift = 0;
    for (const { a, b } of changes) {
      if (a[0] > line || (a[0] === line && !(end && a[1] === line))) break;
      if (a[1] > line) return end ? b[1] : b[0];
      shift = b[1] - a[1];
    }
    return line + shift;
  };
  return merged.regions.map((r) => {
    const from = place(r.result[0], false);
    return { ...r, result: [from, Math.max(from, place(r.result[1], true))] };
  });
}

/** Still holds the marks git leaves for a clash. */
export const hasMarkers = (text: string) => /^<{7}( |$)/m.test(text) && /^>{7}( |$)/m.test(text);

/** Files a tool writes: one side is taken and the tool puts them right. */
const GENERATED: [RegExp, string][] = [
  [/(^|\/)package-lock\.json$/, "npm install --package-lock-only"],
  [/(^|\/)yarn\.lock$/, "yarn install"],
  [/(^|\/)pnpm-lock\.yaml$/, "pnpm install --lockfile-only"],
  [/(^|\/)Cargo\.lock$/, "cargo check"],
  [/(^|\/)gradle\.lockfile$/, "./gradlew dependencies --write-locks"],
  [/(^|\/)poetry\.lock$/, "poetry lock"],
  [/(^|\/)go\.sum$/, "go mod tidy"],
];
export const rebuildWith = (path: string) => GENERATED.find(([re]) => re.test(path))?.[1];
