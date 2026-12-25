/**
 * Between the code, in quiet letters: the names of parameters beside values
 * that do not say what they are, and types that are left out. The language
 * server is asked for what is in view, after it has checked the text; what is
 * known stays where it is while one types.
 */
import { type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";
import { call } from "../core/rpc";
import type { LspFile } from "./lsp";
import { inlaysOn } from "./state";

export interface Inlay {
  line: number;
  character: number;
  kind: "name" | "type";
  text: string;
}

/** A long type is cut; the whole of it is in the hint. */
const LONGEST = 34;
/** Asked for beyond what is in view, so that a small scroll asks nothing. */
const AROUND = 40;

class Word extends WidgetType {
  constructor(
    readonly kind: Inlay["kind"],
    readonly text: string,
  ) {
    super();
  }
  override eq(o: Word) {
    return o.kind === this.kind && o.text === this.text;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = `cm-inlay ${this.kind}`;
    const short = this.text.length > LONGEST ? `${this.text.slice(0, LONGEST - 1)}…` : this.text;
    // Drawn by the style sheet, so it is never part of the text there.
    el.dataset.text = this.kind === "name" ? `${short}:` : `: ${short}`;
    if (short !== this.text) el.title = this.text;
    el.setAttribute("aria-hidden", "true");
    return el;
  }
}

interface Shown {
  from: number;
  to: number;
  set: DecorationSet;
}
const setInlays = StateEffect.define<Shown | null>();
export const inlayField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(set, tr) {
    let now = tr.docChanged ? set.map(tr.changes) : set;
    for (const e of tr.effects)
      if (e.is(setInlays))
        now = e.value
          ? now.update({
              filterFrom: e.value.from,
              filterTo: e.value.to,
              filter: () => false,
              add: read(e.value.set),
              sort: true,
            })
          : Decoration.none;
    return now;
  },
  provide: (f) => EditorView.decorations.from(f),
});

function read(set: DecorationSet): Range<Decoration>[] {
  const out: Range<Decoration>[] = [];
  for (const it = set.iter(); it.value; it.next()) out.push(it.value.range(it.from, it.to));
  return out;
}

/** What the server said as marks in the text; a place that is no longer there is left out. */
export function inlaysAsMarks(doc: EditorView["state"]["doc"], list: Inlay[]): DecorationSet {
  const out: Range<Decoration>[] = [];
  for (const h of list) {
    if (h.line >= doc.lines) continue;
    const line = doc.line(h.line + 1);
    if (h.character > line.length) continue;
    out.push(
      Decoration.widget({
        widget: new Word(h.kind, h.text),
        // A name goes with the value after it, a type with the name before it.
        side: h.kind === "name" ? 1 : -1,
      }).range(line.from + h.character),
    );
  }
  return out.length ? RangeSet.of(out, true) : Decoration.none;
}

const live = new WeakMap<EditorView, Inlays>();
export const inlayWords: Extension = [
  inlayField,
  EditorView.updateListener.of((u) => {
    if (u.viewportChanged && !u.docChanged) live.get(u.view)?.scrolled();
  }),
];

/** Keeps those of one editor up to date. */
export class Inlays {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private asked = 0;
  /** The text the server has checked, and the lines of it that were asked about. */
  private checked: EditorView["state"]["doc"] | null = null;
  private known: { first: number; last: number } | null = null;
  constructor(
    private readonly view: EditorView,
    private readonly lsp: LspFile,
  ) {
    live.set(view, this);
  }

  /** The server has checked the text. */
  refresh() {
    this.checked = this.view.state.doc;
    this.known = null;
    this.soon(150);
  }

  clear() {
    this.asked++;
    this.known = null;
    clearTimeout(this.timer);
    this.view.dispatch({ effects: setInlays.of(null) });
  }

  scrolled() {
    if (this.checked) this.soon(200);
  }

  private soon(ms: number) {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.read(), ms);
  }

  private async read() {
    const { view, lsp, checked, known } = this;
    if (!lsp.ready || !inlaysOn() || !checked?.eq(view.state.doc)) return;
    const { doc } = view.state;
    const seen = {
      first: doc.lineAt(view.viewport.from).number,
      last: doc.lineAt(view.viewport.to).number,
    };
    if (known && known.first <= seen.first && known.last >= seen.last) return;
    const first = Math.max(1, seen.first - AROUND);
    const last = Math.min(doc.lines, seen.last + AROUND);
    const mine = ++this.asked;
    try {
      const r = await call<{ hints: Inlay[] }>(
        "lsp.inlays",
        { path: lsp.path, from: first - 1, to: last - 1 },
        30_000,
      );
      if (mine !== this.asked || !view.state.doc.eq(doc)) return;
      this.known = { first, last };
      view.dispatch({
        effects: setInlays.of({
          from: doc.line(first).from,
          to: doc.line(last).to,
          set: inlaysAsMarks(doc, r.hints),
        }),
      });
    } catch {
      // A convenience; the next check asks again.
    }
  }

  destroy() {
    this.asked++;
    this.checked = null;
    clearTimeout(this.timer);
  }
}
