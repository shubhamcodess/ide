/** The numbers of a recording behind the lines of one's own code. */
import { type Extension, type Range, StateEffect, StateField, type Text } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  ViewPlugin,
  WidgetType,
} from "@codemirror/view";
import { createEffect, createRoot, on } from "solid-js";
import { openView } from "../core/layout";
import { type HotLine, inCode, lineNote, shown } from "../core/perf";

class Note extends WidgetType {
  constructor(
    readonly text: string,
    readonly much: boolean,
  ) {
    super();
  }
  override eq(o: Note) {
    return o.text === this.text && o.much === this.much;
  }
  toDOM() {
    const el = document.createElement("span");
    el.className = this.much ? "cm-hot much" : "cm-hot";
    el.dataset.text = this.text;
    el.title = "From the recording that is shown in Performance";
    el.onclick = () => openView("performance", { singleton: true, where: "bottom" });
    return el;
  }
  override ignoreEvent() {
    return true;
  }
}
const setHot = StateEffect.define<{ lines: HotLine[]; samples: number }>();

export function notesOf(doc: Text, lines: HotLine[], samples: number): DecorationSet {
  const out: Range<Decoration>[] = [];
  for (const l of lines) {
    const text = lineNote(l, samples);
    if (!text || l.line < 1 || l.line > doc.lines) continue;
    const widget = new Note(text, l.samples >= samples * 0.1 && l.samples > 0);
    out.push(Decoration.widget({ widget, side: 1 }).range(doc.line(l.line).to));
  }
  return Decoration.set(out, true);
}
export const hotField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(set, tr) {
    for (const e of tr.effects)
      if (e.is(setHot)) return notesOf(tr.state.doc, e.value.lines, e.value.samples);
    if (!tr.docChanged || !set.size) return set;
    let next = set.map(tr.changes);
    const { doc } = tr.state;
    // What is typed now was not recorded.
    tr.changes.iterChangedRanges((_a, _b, from, to) => {
      const first = doc.lineAt(from);
      const typed = from > first.from || to < first.to;
      if (typed)
        next = next.update({ filterFrom: first.from, filterTo: first.to, filter: () => false });
    });
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});
export { setHot };

export function hotLines(file: string): Extension {
  return [
    hotField,
    ViewPlugin.define((view) => {
      let gone = false;
      const load = () => {
        const s = inCode() ? shown() : null;
        const lines = s?.profile.lines[file] ?? [];
        if (gone || (!lines.length && !view.state.field(hotField).size)) return;
        view.dispatch({ effects: setHot.of({ lines, samples: s?.profile.samples ?? 0 }) });
      };
      const dispose = createRoot((d) => {
        createEffect(on([shown, inCode], () => void setTimeout(load, 0)));
        return d;
      });
      return {
        destroy() {
          gone = true;
          dispose();
        },
      };
    }),
  ];
}
