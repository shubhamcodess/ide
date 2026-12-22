/**
 * Run icons in the gutter (IntelliJ): a ▶ beside each test class and test
 * method of the file, from the test module's lenses (`test.lenses`); a click
 * runs that test. Main methods wait for run configurations (U5).
 */
import { type Extension, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type EditorView, GutterMarker, gutter } from "@codemirror/view";
import { call } from "../core/rpc";
import { type Lens, projectOf, runLens } from "./codeTools";

const setLenses = StateEffect.define<Lens[]>();

class RunMarker extends GutterMarker {
  constructor(readonly lens: Lens) {
    super();
  }
  override eq(o: RunMarker) {
    return o.lens.line === this.lens.line && o.lens.title === this.lens.title;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = "cm-run-mark";
    el.textContent = "▶";
    el.title = this.lens.title;
    el.setAttribute("aria-label", this.lens.title);
    return el;
  }
}

const lensField = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) {
      if (!e.is(setLenses)) continue;
      const doc = tr.state.doc;
      const marks = e.value
        .filter((l) => l.run && !l.disabled && l.kind !== "main" && l.line < doc.lines)
        .sort((a, b) => a.line - b.line)
        .map((l) => new RunMarker(l).range(doc.line(l.line + 1).from));
      return RangeSet.of(marks, true);
    }
    return set.map(tr.changes);
  },
});

export const runGutter: Extension = [
  lensField,
  gutter({
    class: "cm-run-gutter",
    markers: (v) => v.state.field(lensField),
    domEventHandlers: {
      mousedown(view, line) {
        let hit: Lens | null = null;
        view.state.field(lensField).between(line.from, line.from, (_f, _t, m) => {
          hit = (m as RunMarker).lens;
        });
        if (!hit) return false;
        void runLens(hit);
        return true;
      },
    },
  }),
];

/** Fetches the file's lenses and shows them (quietly nothing when tests are unknown). */
export async function refreshRunLenses(view: EditorView, file: string) {
  try {
    const project = await projectOf(file);
    if (!project) return;
    const r = await call<{ lenses: Lens[] }>("test.lenses", { path: project, file });
    view.dispatch({ effects: setLenses.of(r.lenses ?? []) });
  } catch {
    // Not a test project, or the build is unknown: no icons.
  }
}
