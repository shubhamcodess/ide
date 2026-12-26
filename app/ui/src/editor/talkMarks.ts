/**
 * Comments beside the code (U4e): a box under the lines it is about, and a
 * quiet + beside each line to write one. The same extension serves the
 * ordinary editor of a review copy and both sides of a comparison; where the
 * boxes stand is worked out in core/talk.ts.
 */
import { type Extension, type Range, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  GutterMarker,
  gutter,
  ViewPlugin,
  WidgetType,
} from "@codemirror/view";
import { createEffect, createRoot, untrack } from "solid-js";
import { render } from "solid-js/web";
import { type PrFile, type Row, type Side, type Spot, seek, setSeek } from "../core/talk";
import { TalkBox } from "./TalkBox";

export interface TalkOpts {
  /** The file as it is shown; null while nothing can be said about it. */
  file: () => PrFile | null;
  /** The boxes with the lines they have in this very text. */
  rows: () => Row[];
  /** Opens a box for these lines of this very text. */
  add: (at: Spot, quote: string, suggest: boolean) => void;
}

class Box extends WidgetType {
  constructor(
    readonly row: Row,
    readonly opts: TalkOpts,
  ) {
    super();
  }
  // The content follows the state by itself; only another box is another widget.
  override eq(o: Box) {
    return o.row.key === this.row.key && o.opts === this.opts;
  }
  override get estimatedHeight() {
    return 96;
  }
  override toDOM(view: EditorView) {
    const dom = document.createElement("div");
    dom.className = "talk-box";
    const file = untrack(this.opts.file);
    const stop = file ? render(() => TalkBox({ file, id: this.row.key }), dom) : () => {};
    // A box that grows while it is written in moves the code below it.
    const watch = new ResizeObserver(() => {
      // As wide as what is seen, not as the longest line; it stays put when that is scrolled.
      const side = view.dom.querySelector<HTMLElement>(".cm-gutters")?.offsetWidth ?? 0;
      dom.style.left = `${side}px`;
      dom.style.width = `${Math.max(0, view.scrollDOM.clientWidth - side)}px`;
      view.requestMeasure();
    });
    watch.observe(dom);
    watch.observe(view.scrollDOM);
    ends.set(dom, () => {
      watch.disconnect();
      stop();
    });
    return dom;
  }
  override destroy(dom: HTMLElement) {
    ends.get(dom)?.();
  }
  override ignoreEvent() {
    return true;
  }
}
const ends = new WeakMap<HTMLElement, () => void>();

const setBoxes = StateEffect.define<DecorationSet>();
const boxes = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(set, tr) {
    for (const e of tr.effects) if (e.is(setBoxes)) return e.value;
    return tr.docChanged ? set.map(tr.changes) : set;
  },
  provide: (f) => EditorView.decorations.from(f),
});

class Plus extends GutterMarker {
  override toDOM() {
    const el = document.createElement("span");
    el.className = "talk-plus";
    el.textContent = "+";
    el.title = "Comment on this line; drag for several";
    return el;
  }
}
const PLUS = new Plus();

/** The lines of the selection when it touches this one, else this one alone. */
export function linesHere(view: EditorView, pos: number): Spot {
  const doc = view.state.doc;
  const sel = view.state.selection.main;
  const line = doc.lineAt(pos).number;
  if (sel.empty) return { from: line, to: line };
  const from = doc.lineAt(sel.from).number;
  const last = doc.lineAt(sel.to);
  // A selection that ends at the start of a line does not hold that line.
  const to = last.from === sel.to && last.number > from ? last.number - 1 : last.number;
  return from <= line && line <= to ? { from, to } : { from: line, to: line };
}
export function quoted(view: EditorView, at: Spot): string {
  const doc = view.state.doc;
  return doc.sliceString(doc.line(at.from).from, doc.line(at.to).to);
}

const theirs = new WeakMap<EditorView, TalkOpts>();
/** Writes about the selected lines of an editor; false where nothing can be said. */
export function commentHere(view: EditorView, suggest = false): boolean {
  const opts = theirs.get(view);
  if (!opts || !untrack(opts.file)) return false;
  const at = linesHere(view, view.state.selection.main.head);
  opts.add(at, quoted(view, at), suggest);
  return true;
}
export const canComment = (view: EditorView) => {
  const opts = theirs.get(view);
  return !!opts && !!untrack(opts.file);
};

/** From the + of one line, dragged over others or not; the lines it ends on are said. */
function pull(view: EditorView, from: number, done: (at: Spot) => void) {
  const doc = view.state.doc;
  const first = doc.lineAt(from).number;
  let last = first;
  const move = (e: MouseEvent) => {
    const y = Math.min(view.contentHeight - 1, Math.max(0, e.clientY - view.documentTop));
    const n = doc.lineAt(view.lineBlockAtHeight(y).from).number;
    if (n === last) return;
    last = n;
    const [a, b] = [doc.line(Math.min(first, last)), doc.line(Math.max(first, last))];
    view.dispatch({ selection: { anchor: a.from, head: b.to } });
  };
  const up = () => {
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", up);
    if (view.state.doc !== doc) return;
    done(
      last === first
        ? linesHere(view, from)
        : { from: Math.min(first, last), to: Math.max(first, last) },
    );
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", up);
}

/** The + shows beside the line under the mouse, wherever on the line that is. */
const near = ViewPlugin.fromClass(
  class {
    at: Element | null = null;
    show(el: Element | null) {
      if (el === this.at && el?.classList.contains("near") !== false) return;
      this.at?.classList.remove("near");
      el?.classList.add("near");
      this.at = el;
    }
  },
  {
    eventObservers: {
      mousemove(e, view) {
        const now = this.at?.getBoundingClientRect();
        if (now && this.at?.isConnected && now.top <= e.clientY && e.clientY < now.bottom)
          return this.show(this.at);
        const all = view.dom.querySelectorAll(".cm-talk-gutter .cm-gutterElement");
        for (const el of all) {
          const box = el.getBoundingClientRect();
          if (box.height && box.top <= e.clientY && e.clientY < box.bottom) return this.show(el);
        }
        this.show(null);
      },
      mouseleave() {
        this.show(null);
      },
    },
  },
);

export function talkMarks(opts: TalkOpts): Extension {
  return [
    boxes,
    near,
    gutter({
      class: "cm-talk-gutter",
      lineMarker: () => PLUS,
      domEventHandlers: {
        mousedown(view, line, e) {
          e.preventDefault();
          if ((e as MouseEvent).button !== 0 || !untrack(opts.file)) return false;
          pull(view, line.from, (at) => opts.add(at, quoted(view, at), false));
          return true;
        },
      },
    }),
    ViewPlugin.define((view) => {
      theirs.set(view, opts);
      let gone = false;
      const stop = createRoot((dispose) => {
        createEffect(() => {
          const rows = opts.rows();
          const wanted = seek();
          // Not while the editor is in the middle of an update of its own.
          queueMicrotask(() => {
            if (gone) return;
            const doc = view.state.doc;
            const set: Range<Decoration>[] = [];
            let target: number | undefined;
            for (const row of rows) {
              if (row.spot.to < 1 || row.spot.to > doc.lines) continue;
              const pos = doc.line(row.spot.to).to;
              set.push(
                Decoration.widget({ widget: new Box(row, opts), block: true, side: 1 }).range(pos),
              );
              if (row.key === wanted) target = doc.line(row.spot.from).from;
            }
            const effects: StateEffect<unknown>[] = [setBoxes.of(Decoration.set(set, true))];
            if (target !== undefined) {
              setSeek(null);
              effects.push(EditorView.scrollIntoView(target, { y: "center" }));
            }
            if (set.length || view.state.field(boxes).size) view.dispatch({ effects });
          });
        });
        return dispose;
      });
      return {
        destroy() {
          gone = true;
          stop();
        },
      };
    }),
  ];
}

/** Which rows go with a side; one text for both shows the old lines where they were. */
export const ofSide = (rows: Row[], side: Side) => rows.filter((r) => r.side === side);
