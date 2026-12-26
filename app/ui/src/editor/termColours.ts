/**
 * Lays the colours of `termTint` over the rows of a terminal that are in view.
 * What a program coloured itself is left alone, and so are full-screen programs.
 */
import type { IDecoration, IMarker, Terminal } from "@xterm/xterm";
import { type Tint, type Tone, tintsIn } from "./termTint";

/** A line over more rows than this is not looked at. */
const ROWS = 12;

interface Row {
  text: string;
  mark: IMarker;
  parts: IDecoration[];
}

export function colourOutput(term: Terminal, colours: () => Record<Tone, string>) {
  let rows: Row[] = [];
  let due = 0;
  const drop = (r: Row) => {
    for (const p of r.parts) p.dispose();
    r.mark.dispose();
  };
  const clear = () => {
    for (const r of rows) drop(r);
    rows = [];
  };

  /** The logical line that starts at `first`: its text, and the cell of each character. */
  const read = (first: number) => {
    const buf = term.buffer.active;
    let text = "";
    const at: { x: number; y: number; plain: boolean }[] = [];
    for (let y = first; y < first + ROWS; y++) {
      const l = buf.getLine(y);
      if (!l || (y > first && !l.isWrapped)) break;
      for (let x = 0; x < l.length; x++) {
        const cell = l.getCell(x);
        if (!cell?.getWidth()) continue;
        const chars = cell.getChars() || " ";
        const plain = cell.isFgDefault() && cell.isBgDefault() && !cell.isInverse();
        for (let i = 0; i < chars.length; i++) at.push({ x, y, plain });
        text += chars;
      }
    }
    return { text, at };
  };

  const pass = () => {
    due = 0;
    const buf = term.buffer.active;
    if (buf.type === "alternate") return;
    const [top, end] = [buf.viewportY, buf.viewportY + term.rows];
    const known = new Map<number, Row>();
    for (const r of rows) {
      if (r.mark.isDisposed || r.mark.line < top || r.mark.line >= end || known.has(r.mark.line))
        drop(r);
      else known.set(r.mark.line, r);
    }
    const now = buf.baseY + buf.cursorY;
    const tone = colours();
    const line = {
      first: -1,
      text: "",
      tints: [] as Tint[],
      at: [] as ReturnType<typeof read>["at"],
    };
    for (let y = top; y < end; y++) {
      let first = y;
      while (first > 0 && y - first < ROWS && buf.getLine(first)?.isWrapped) first--;
      if (first !== line.first) {
        const got = read(first);
        Object.assign(line, { first, ...got, tints: tintsIn(got.text) });
      }
      const mine = line.tints.flatMap((t) => {
        const cells = line.at.slice(t.start, t.end).filter((c) => c.y === y);
        const [a, b] = [cells[0], cells[cells.length - 1]];
        return a && b && cells.every((c) => c.plain)
          ? [{ x: a.x, width: b.x - a.x + 1, colour: tone[t.tone] }]
          : [];
      });
      const text = JSON.stringify(mine);
      const old = known.get(y);
      if (old?.text === text) continue;
      if (old) {
        drop(old);
        known.delete(y);
      }
      if (!mine.length) continue;
      const mark = term.registerMarker(y - now);
      if (!mark) continue;
      const parts = mine.flatMap(
        (m) =>
          term.registerDecoration({
            marker: mark,
            x: m.x,
            width: m.width,
            foregroundColor: m.colour,
          }) ?? [],
      );
      known.set(y, { text, mark, parts });
    }
    rows = [...known.values()];
  };
  const soon = () => {
    if (!due) due = requestAnimationFrame(pass);
  };
  const heard = [
    term.onRender(soon),
    term.onResize(() => {
      clear();
      soon();
    }),
  ];
  return {
    again() {
      clear();
      soon();
    },
    dispose() {
      cancelAnimationFrame(due);
      for (const h of heard) h.dispose();
      clear();
    },
  };
}
