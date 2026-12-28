/**
 * Shows what an answer speaks of: the lines come into view and light up twice,
 * softly. A place that names a method means all of the method.
 */
import { EditorSelection, StateEffect, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import type { OutlineItem } from "./doc";
import { methodAt } from "./history";

/** As long as the light in views.css takes. */
const LASTS = 1700;
const lit = Decoration.line({ class: "cm-spot" });
const setSpot = StateEffect.define<{ from: number; to: number } | null>();
const field = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    for (const e of tr.effects)
      if (e.is(setSpot)) return e.value ? linesOf(tr.state.doc, e.value) : Decoration.none;
    // Who writes has seen it.
    return tr.docChanged ? Decoration.none : deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});
function linesOf(doc: Text, s: { from: number; to: number }): DecorationSet {
  const all = [];
  for (let n = s.from; n <= s.to; n++) all.push(lit.range(doc.line(n).from));
  return Decoration.set(all);
}

/** The lines (from 1) that a place means: a method whose head it names, or what it says. */
export function meantLines(outline: OutlineItem[], line: number, to = line) {
  if (to > line) return { from: line, to };
  const m = methodAt(outline, line - 1);
  if (!m || m.generated || line - 1 > m.selection.start.line) return { from: line, to: line };
  return { from: m.range.start.line + 1, to: m.range.end.line + 1 };
}

const timers = new WeakMap<EditorView, ReturnType<typeof setTimeout>>();
export function showSpot(view: EditorView, outline: OutlineItem[], line: number, to: number) {
  const { doc } = view.state;
  const inside = (n: number) => Math.max(1, Math.min(n, doc.lines));
  const m = meantLines(outline, line, to);
  const s = { from: inside(m.from), to: inside(Math.max(m.from, m.to)) };
  const [top, end] = [doc.line(s.from).from, doc.line(s.to).to];
  const box = view.scrollDOM.getBoundingClientRect();
  const [a, b] = [view.coordsAtPos(top), view.coordsAtPos(end)];
  // Lines that stay at the top while one scrolls cover some of it.
  const room = Math.min(view.defaultLineHeight * 5, box.height / 3);
  const seen = !!a && !!b && a.top >= box.top + room && b.bottom <= box.bottom;
  view.dispatch({
    effects: [
      ...(view.state.field(field, false) ? [] : [StateEffect.appendConfig.of(field)]),
      // Taken away first, so that the same place lights up again.
      setSpot.of(null),
    ],
  });
  view.dispatch({
    effects: [
      setSpot.of(s),
      ...(seen
        ? []
        : // From its end to its start: of what is too long, the start is shown.
          [
            EditorView.scrollIntoView(EditorSelection.range(end, top), {
              y: "center",
              yMargin: room,
            }),
          ]),
    ],
  });
  clearTimeout(timers.get(view));
  timers.set(
    view,
    setTimeout(() => {
      if (view.dom.isConnected) view.dispatch({ effects: setSpot.of(null) });
    }, LASTS),
  );
}
