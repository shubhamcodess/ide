/**
 * Indent guides: a thin line down from the start of each block to its end, as
 * in IntelliJ; the one around the cursor is stronger. Where a language closes
 * its blocks (`}`, `)`, `</a>`), only a closed block has one: a statement that
 * goes on over several lines is not a block.
 */
import { type EditorState, type Extension, RangeSetBuilder, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  type EditorView,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";

export interface Block {
  col: number;
  /** First and last line inside, 1-based. */
  from: number;
  to: number;
}

const CLOSES = /^(?:[}\])]|<\/)/;
/** Lines that say nothing of the structure: empty ones, and code commented out at the left edge. */
const SILENT = /^(?:$|\/\/)/;
/** A file longer than this goes without. */
const MOST = 50_000;

export function blocksOf(lines: Iterable<string>, tab: number, closed: boolean): Block[] {
  const out: Block[] = [];
  const open: { col: number; line: number }[] = [];
  let n = 0;
  let last = 0;
  const end = (b: { col: number; line: number }, to: number) => {
    if (b.col > 0 && to > b.line) out.push({ col: b.col, from: b.line + 1, to });
  };
  for (const text of lines) {
    n++;
    let col = 0;
    let i = 0;
    for (; text[i] === " " || text[i] === "\t"; i++)
      col += text[i] === "\t" ? tab - (col % tab) : 1;
    const rest = text.slice(i).trimEnd();
    if (SILENT.test(rest)) continue;
    for (let top = open.at(-1); top && top.col >= col; top = open.at(-1)) {
      open.pop();
      if (!closed) end(top, last);
      else if (top.col === col && CLOSES.test(rest)) end(top, n - 1);
    }
    open.push({ col, line: n });
    last = n;
  }
  if (!closed) for (const b of open) end(b, last);
  return out.sort((a, b) => a.from - b.from || a.col - b.col);
}

/** The innermost block a line is in, its first and last line included. */
export function blockAt(blocks: Block[], line: number): Block | null {
  let hit: Block | null = null;
  for (const b of blocks) {
    if (b.from - 1 > line) break;
    if (line <= b.to + 1 && (!hit || b.col > hit.col)) hit = b;
  }
  return hit;
}

export function indentGuides(language: string): Extension {
  const closed = !/^(?:yaml|python|markdown|text|plain)/.test(language);
  const read = (s: EditorState) =>
    s.doc.lines > MOST ? [] : blocksOf(s.doc.iterLines(), s.tabSize, closed);
  const blocks = StateField.define<Block[]>({
    create: read,
    update: (was, tr) => (tr.docChanged ? read(tr.state) : was),
  });
  const draw = (view: EditorView): DecorationSet => {
    const { state } = view;
    const all = state.field(blocks);
    const out = new RangeSetBuilder<Decoration>();
    if (!all.length) return out.finish();
    const on = blockAt(all, state.doc.lineAt(state.selection.main.head).number);
    for (const r of view.visibleRanges) {
      const first = state.doc.lineAt(r.from).number;
      const last = state.doc.lineAt(r.to).number;
      const near = all.filter((b) => b.from <= last && b.to >= first);
      for (let n = first; n <= last; n++) {
        const here = near.filter((b) => b.from <= n && b.to >= n);
        if (!here.length) continue;
        const ink = here.map((b) => `var(--c-guide${b === on ? "-on" : ""})`);
        const from = state.doc.line(n).from;
        out.add(
          from,
          from,
          Decoration.line({
            attributes: {
              class: "cm-guides",
              style: `background-image:${ink.map((c) => `linear-gradient(${c},${c})`)};background-position:${here.map((b) => `calc(var(--code-pad) + ${b.col}ch) 0`)}`,
            },
          }),
        );
      }
    }
    return out.finish();
  };
  return [
    blocks,
    ViewPlugin.fromClass(
      class {
        decorations: DecorationSet;
        constructor(view: EditorView) {
          this.decorations = draw(view);
        }
        update(u: ViewUpdate) {
          if (u.docChanged || u.viewportChanged || u.selectionSet) this.decorations = draw(u.view);
        }
      },
      { decorations: (p) => p.decorations },
    ),
  ];
}
