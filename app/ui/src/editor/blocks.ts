/**
 * Blocks of a file's comparison with the last commit, as git sees them: which
 * lines of its unstaged and staged diffs belong to a block, so exactly that
 * block is staged or taken back, not its neighbours in the same hunk.
 */
export interface HunkLine {
  kind: string;
  old?: number;
  new?: number;
}
export interface Hunk {
  index: number;
  new_start: number;
  old_start?: number;
  lines: HunkLine[];
}
/** New-side lines of a block, 1-based; for a deletion `to` is before `from`, the line that now follows. */
export interface Block {
  from: number;
  to: number;
}
export interface LineSel {
  hunk: number;
  line: number;
}

/** Changed lines with where they are on the new side (a deleted one: the line that follows it). */
function placed(hunks: Hunk[]): (LineSel & { kind: string; at: number })[] {
  const out: (LineSel & { kind: string; at: number })[] = [];
  for (const h of hunks) {
    let next = h.new_start;
    // A hunk that only deletes to the end of an emptied range starts one line early.
    if (h.lines.every((l) => l.kind === "-")) next++;
    h.lines.forEach((l, line) => {
      if (l.new !== undefined) next = l.new;
      if (l.kind === "+" || l.kind === "-")
        out.push({ hunk: h.index, line, kind: l.kind, at: next });
      if (l.new !== undefined) next = l.new + 1;
    });
  }
  return out;
}

function inside(b: Block, at: number, kind: string): boolean {
  if (b.to < b.from) return kind === "-" && at === b.from;
  return b.from <= at && at <= b.to + (kind === "-" ? 1 : 0);
}

/** A working-copy line's number in the index, which lacks what is not staged. */
const inIndex = (open: ReturnType<typeof placed>, n: number) =>
  n -
  open.filter((l) => l.kind === "+" && l.at < n).length +
  open.filter((l) => l.kind === "-" && l.at <= n).length;

/**
 * Single lines of a comparison against HEAD, by the side they are on: `old`
 * lines as the last commit counts them, `new` ones as the working copy does.
 */
export function linesAt(
  side: "old" | "new",
  from: number,
  to: number,
  unstaged: Hunk[],
  staged: Hunk[],
) {
  const out = { unstaged: [] as LineSel[], staged: [] as LineSel[] };
  const find = (hunks: Hunk[], kind: string, n: number) => {
    for (const h of hunks) {
      const line = h.lines.findIndex(
        (l) => l.kind === kind && (kind === "+" ? l.new : l.old) === n,
      );
      if (line >= 0) return { hunk: h.index, line };
    }
    return undefined;
  };
  const open = placed(unstaged);
  // Lines the staged diff adds, by the old line they stand before.
  const added: number[] = [];
  const gone: number[] = [];
  for (const h of staged) {
    const first = h.lines.find((l) => l.old !== undefined)?.old;
    let next = first ?? (h.old_start ?? 0) + 1;
    for (const l of h.lines) {
      if (l.kind === "+") added.push(next);
      if (l.kind === "-" && l.old !== undefined) gone.push(l.old);
      if (l.old !== undefined) next = l.old + 1;
    }
  }
  for (let n = from; n <= to; n++) {
    if (side === "new") {
      const mine = find(unstaged, "+", n);
      const kept = mine ? undefined : find(staged, "+", inIndex(open, n));
      if (mine) out.unstaged.push(mine);
      if (kept) out.staged.push(kept);
    } else {
      const kept = find(staged, "-", n);
      const at = n - gone.filter((g) => g < n).length + added.filter((a) => a <= n).length;
      const mine = kept ? undefined : find(unstaged, "-", at);
      if (mine) out.unstaged.push(mine);
      if (kept) out.staged.push(kept);
    }
  }
  return out;
}

/** What of a block is not staged yet, and what already is. */
export function linesOfBlock(b: Block, unstaged: Hunk[], staged: Hunk[]) {
  const open = placed(unstaged);
  const pick = (list: ReturnType<typeof placed>, block: Block) =>
    list.filter((l) => inside(block, l.at, l.kind)).map(({ hunk, line }) => ({ hunk, line }));
  const index = (n: number) => inIndex(open, n);
  const from = index(b.from);
  const to = b.to < b.from ? from - 1 : index(b.to + 1) - 1;
  return { unstaged: pick(open, b), staged: pick(placed(staged), { from, to }) };
}
