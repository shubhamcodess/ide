/**
 * EditorSurface on CodeMirror 6 (ADR-0031). Panels and the daemon never see
 * CodeMirror: they use this contract, so a native surface could replace it.
 *
 * - Text edits go to the daemon as versioned TextEdits, in order.
 * - Colours come from the daemon's tree-sitter tokens for the lines in view
 *   (D-092). CodeMirror maps the previous colours through each change, so
 *   typing never waits for the daemon.
 */
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { EditorState, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  type ViewUpdate,
} from "@codemirror/view";
import { DocSession, type TextEdit, TOKEN_KINDS } from "./doc";

export interface Cursor {
  line: number;
  col: number;
}

export interface EditorSurface {
  focus(): void;
  /** Types `n` characters at the cursor, timing each one to the next paint; then removes them. */
  measureTyping(n: number): Promise<number[]>;
  gotoLine(line: number, col?: number): void;
  destroy(): void;
}

export interface SurfaceOptions {
  onCursor?: (c: Cursor) => void;
  onDirty?: (dirty: boolean) => void;
  onError?: (message: string) => void;
}

const MARKS = TOKEN_KINDS.map((k) => Decoration.mark({ class: `t-${k}` }));

/** Replace token decorations between two document offsets. */
const setTokens = StateEffect.define<{ from: number; to: number; set: DecorationSet }>();

const tokenField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    let next = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (!e.is(setTokens)) continue;
      const { from, to, set } = e.value;
      next = next.update({ filterFrom: from, filterTo: to, filter: () => false });
      const add: { from: number; to: number; value: Decoration }[] = [];
      set.between(from, to, (f, t, v) => {
        add.push({ from: f, to: t, value: v });
      });
      next = next.update({ add: add.map((r) => r.value.range(r.from, r.to)), sort: true });
    }
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

function toEdits(update: ViewUpdate): TextEdit[] {
  const out: TextEdit[] = [];
  for (const tr of update.transactions) {
    if (!tr.docChanged) continue;
    const doc = tr.startState.doc;
    const batch: TextEdit[] = [];
    tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
      const a = doc.lineAt(fromA);
      const b = doc.lineAt(toA);
      batch.push({
        range: {
          start: { line: a.number - 1, col: fromA - a.from },
          end: { line: b.number - 1, col: toA - b.from },
        },
        text: inserted.toString(),
      });
    });
    // Later edits first, so each applies to the text as it is at that point.
    out.push(...batch.reverse());
  }
  return out;
}

export async function openSurface(
  parent: HTMLElement,
  root: string,
  path: string,
  opts: SurfaceOptions = {},
): Promise<EditorSurface> {
  const doc = await DocSession.open(root, path);
  const crlf = doc.text.includes("\r\n");
  let tokenTimer: ReturnType<typeof setTimeout> | undefined;

  const refreshTokens = () => {
    clearTimeout(tokenTimer);
    tokenTimer = setTimeout(async () => {
      const state = view.state;
      const vr = view.visibleRanges;
      const firstPos = vr[0]?.from ?? 0;
      const lastPos = vr.at(-1)?.to ?? state.doc.length;
      const first = Math.max(0, state.doc.lineAt(firstPos).number - 1 - 40);
      const last = Math.min(state.doc.lines - 1, state.doc.lineAt(lastPos).number - 1 + 40);
      try {
        const r = await doc.tokens(first, last);
        if (r.version !== doc.version) return; // newer edits in flight; they refresh again
        const s = view.state;
        const b = new RangeSetBuilder<Decoration>();
        for (const t of r.tokens) {
          if (t.line >= s.doc.lines) break;
          const line = s.doc.line(t.line + 1);
          const from = line.from + t.col;
          const to = Math.min(from + t.len, line.to);
          const mark = MARKS[t.kind];
          if (mark && from < to) b.add(from, to, mark);
        }
        const from = s.doc.line(first + 1).from;
        const to = s.doc.line(last + 1).to;
        view.dispatch({ effects: setTokens.of({ from, to, set: b.finish() }) });
      } catch {
        // Colours are a convenience; the text is still correct.
      }
    }, 40);
  };

  const save = () => {
    const at = view.state.doc;
    doc
      .save()
      .then(() => {
        saved = at;
        opts.onDirty?.(!view.state.doc.eq(saved));
      })
      .catch((e: Error) => opts.onError?.(e.message));
    return true;
  };

  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: doc.text,
      extensions: [
        crlf ? EditorState.lineSeparator.of("\r\n") : [],
        lineNumbers(),
        highlightActiveLineGutter(),
        highlightSpecialChars(),
        history(),
        drawSelection(),
        highlightActiveLine(),
        tokenField,
        keymap.of([{ key: "Mod-s", run: save }, indentWithTab, ...defaultKeymap, ...historyKeymap]),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) {
            const edits = toEdits(u);
            void doc.edit(edits, () => view.state.doc.toString()).then(refreshTokens);
            opts.onDirty?.(!u.state.doc.eq(saved));
          } else if (u.viewportChanged) {
            refreshTokens();
          }
          if (u.selectionSet || u.docChanged) {
            const head = u.state.selection.main.head;
            const line = u.state.doc.lineAt(head);
            opts.onCursor?.({ line: line.number, col: head - line.from + 1 });
          }
        }),
      ],
    }),
  });

  let saved = view.state.doc;

  // First colours straight from the open snapshot (whole file).
  const first = new RangeSetBuilder<Decoration>();
  {
    const s = view.state;
    for (let i = 0, line = 0, col = 0; i + 3 < doc.snap.tokens.length; i += 4) {
      const dl = doc.snap.tokens[i] ?? 0;
      line += dl;
      col = dl === 0 ? col + (doc.snap.tokens[i + 1] ?? 0) : (doc.snap.tokens[i + 1] ?? 0);
      if (line >= s.doc.lines) break;
      const l = s.doc.line(line + 1);
      const from = l.from + col;
      const to = Math.min(from + (doc.snap.tokens[i + 2] ?? 0), l.to);
      const mark = MARKS[doc.snap.tokens[i + 3] ?? -1];
      if (mark && from < to) first.add(from, to, mark);
    }
    view.dispatch({ effects: setTokens.of({ from: 0, to: s.doc.length, set: first.finish() }) });
  }
  opts.onCursor?.({ line: 1, col: 1 });

  return {
    focus: () => view.focus(),
    gotoLine(line, col = 1) {
      const l = view.state.doc.line(Math.max(1, Math.min(line, view.state.doc.lines)));
      const pos = Math.min(l.from + col - 1, l.to);
      view.dispatch({ selection: { anchor: pos }, scrollIntoView: true });
      view.focus();
    },
    async measureTyping(n) {
      const frame = () => new Promise<void>((r) => requestAnimationFrame(() => setTimeout(r, 0)));
      const start = view.state.selection.main.head;
      const times: number[] = [];
      for (let i = 0; i < n; i++) {
        const t0 = performance.now();
        view.dispatch({
          changes: { from: start + i, insert: "x" },
          selection: { anchor: start + i + 1 },
          userEvent: "input.type",
        });
        await frame();
        times.push(performance.now() - t0);
      }
      view.dispatch({ changes: { from: start, to: start + n }, userEvent: "delete" });
      return times;
    },
    destroy() {
      clearTimeout(tokenTimer);
      view.destroy();
      doc.close();
    },
  };
}
