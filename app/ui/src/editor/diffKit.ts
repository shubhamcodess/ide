/**
 * The one way the app shows a difference (docs/ui.md §9b): compare with HEAD,
 * two files, refactorings, and later agent edits and pull requests. A changed
 * line gets a soft wash of the theme's add or remove tone and its number the
 * same tone; only the words that differ get a stronger one. The code keeps its
 * colours. A new or deleted file is one calm page, not an empty half.
 */
import {
  type Chunk,
  getChunks,
  goToNextChunk,
  goToPreviousChunk,
  MergeView,
  unifiedMergeView,
} from "@codemirror/merge";
import {
  EditorState,
  type Extension,
  type Range,
  RangeSet,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  GutterMarker,
  lineNumberMarkers,
  lineNumbers,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { tokens } from "./hoverText";

export interface DiffInput {
  before: string;
  after: string;
  path: string;
  unified?: boolean;
  /** Actions shown above each block of changes (new-side line numbers, 1-based). */
  blockActions?: (block: { from: number; to: number }) => { label: string; run: () => void }[];
}
export interface DiffHandle {
  /** `new` and `deleted` have one side only. */
  kind: "changed" | "new" | "deleted" | "same";
  changes: number;
  added: number;
  removed: number;
  step(dir: 1 | -1): void;
  destroy(): void;
}

const CODE = /\.(java|kts?|groovy|gradle|scala|[cm]?[jt]sx?|go|rs|c|cc|cpp|h|hpp|cs|swift)$/i;

/** Code colours for the visible lines, by a small lexer (both sides are plain texts, not files). */
function codeColours(path: string): Extension {
  if (!CODE.test(path)) return [];
  const paint = (view: EditorView): DecorationSet => {
    const out: Range<Decoration>[] = [];
    for (const { from, to } of view.visibleRanges) {
      for (let at = from; at <= to; ) {
        const line = view.state.doc.lineAt(at);
        const note = line.text.match(/^\s*(\/\*|\*)|\/\/(?=(?:[^"]*"[^"]*")*[^"]*$)/);
        const code = note ? line.text.slice(0, note.index) : line.text;
        let o = line.from;
        const list = tokens(code);
        list.forEach((t, i) => {
          const call = !t.cls && /^[\w$]+$/.test(t.text) && list[i + 1]?.text === "(";
          const cls = call ? "t-fn" : t.cls;
          if (cls) out.push(Decoration.mark({ class: cls }).range(o, o + t.text.length));
          o += t.text.length;
        });
        if (note && code.length < line.text.length)
          out.push(Decoration.mark({ class: "t-comment" }).range(line.from + code.length, line.to));
        at = line.to + 1;
      }
    }
    return Decoration.set(out, true);
  };
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(v: EditorView) {
        this.decorations = paint(v);
      }
      update(u: ViewUpdate) {
        if (u.viewportChanged || u.docChanged) this.decorations = paint(u.view);
      }
    },
    { decorations: (p) => p.decorations },
  );
}

class Tone extends GutterMarker {
  constructor(override readonly elementClass: string) {
    super();
  }
}
const TONE = { add: new Tone("df-num add"), del: new Tone("df-num del") };

const setMarks = StateEffect.define<{ lines: DecorationSet; numbers: RangeSet<GutterMarker> }>();
const marks = StateField.define<{ lines: DecorationSet; numbers: RangeSet<GutterMarker> }>({
  create: () => ({ lines: Decoration.none, numbers: RangeSet.empty }),
  update(v, tr) {
    for (const e of tr.effects) if (e.is(setMarks)) return e.value;
    return v;
  },
  provide: (f) => [
    EditorView.decorations.from(f, (v) => v.lines),
    lineNumberMarkers.from(f, (v) => v.numbers),
  ],
});

/** Washes one side's changed lines and words; returns how many lines changed. */
function wash(view: EditorView, side: "add" | "del", chunks: readonly Chunk[]): number {
  const doc = view.state.doc;
  const lines: Range<Decoration>[] = [];
  const numbers: Range<GutterMarker>[] = [];
  let n = 0;
  for (const c of chunks) {
    const [from, to] = side === "add" ? [c.fromB, c.toB] : [c.fromA, c.toA];
    if (from >= to) continue;
    const both = c.fromA < c.toA && c.fromB < c.toB;
    const end = Math.min(to, doc.length);
    for (let at = Math.min(from, doc.length); ; ) {
      const line = doc.lineAt(at);
      lines.push(Decoration.line({ class: `df-line ${side}` }).range(line.from));
      numbers.push(TONE[side].range(line.from));
      n++;
      at = line.to + 1;
      if (at >= end) break;
    }
    // Words only where both sides have the line; a whole new line needs no second tone.
    if (both)
      for (const d of c.changes) {
        const a = from + (side === "add" ? d.fromB : d.fromA);
        const b = Math.min(from + (side === "add" ? d.toB : d.toA), doc.length);
        // Line by line, without indentation; a line that is new as a whole has its wash already.
        for (let at = a; at < b; ) {
          const line = doc.lineAt(at);
          const text = line.from + (line.text.length - line.text.trimStart().length);
          const x = Math.max(at, text);
          const y = Math.min(b, line.to);
          const whole = x <= text && y >= line.from + line.text.trimEnd().length;
          if (x < y && !whole)
            lines.push(Decoration.mark({ class: `df-word ${side}` }).range(x, y));
          at = line.to + 1;
        }
      }
  }
  view.dispatch({
    effects: setMarks.of({
      lines: Decoration.set(lines, true),
      numbers: RangeSet.of(numbers, true),
    }),
  });
  return n;
}

/**
 * Where the changes are, at the right edge, as drawn: folds, wrapped lines and
 * spacers count, so in a short file a mark sits beside its change.
 */
function changeMap(host: HTMLElement, view: EditorView, chunks: readonly Chunk[]): () => void {
  const map = document.createElement("div");
  map.className = "df-map";
  map.setAttribute("aria-hidden", "true");
  const end = view.state.doc.length;
  const ticks = chunks.map((c) => {
    const tick = document.createElement("span");
    tick.className = c.fromA === c.toA ? "add" : c.fromB === c.toB ? "del" : "both";
    tick.addEventListener("mousedown", (e) => {
      e.preventDefault();
      view.dispatch({
        effects: EditorView.scrollIntoView(Math.min(c.fromB, end), { y: "center" }),
      });
    });
    map.append(tick);
    return { c, tick };
  });
  host.append(map);
  const place = () => {
    const scroller = host.querySelector<HTMLElement>(":scope > .cm-mergeView") ?? view.scrollDOM;
    const total = Math.max(scroller.scrollHeight, scroller.clientHeight, 1);
    const lead = view.documentTop - scroller.getBoundingClientRect().top + scroller.scrollTop;
    const scale = scroller.clientHeight / total;
    for (const { c, tick } of ticks) {
      const top = view.lineBlockAt(Math.min(c.fromB, end)).top;
      const last = view.lineBlockAt(Math.min(Math.max(c.fromB, c.toB - 1), end));
      const height = c.fromB === c.toB ? 0 : last.bottom - top;
      tick.style.top = `${(lead + top) * scale}px`;
      tick.style.height = `${Math.max(3, height * scale)}px`;
    }
  };
  const watch = new ResizeObserver(() => requestAnimationFrame(place));
  watch.observe(view.contentDOM);
  watch.observe(host);
  return () => watch.disconnect();
}

class Actions extends WidgetType {
  constructor(readonly list: { label: string; run: () => void }[]) {
    super();
  }
  override toDOM() {
    const bar = document.createElement("div");
    bar.className = "df-actions";
    for (const a of this.list) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = a.label;
      b.addEventListener("mousedown", (e) => e.preventDefault());
      b.addEventListener("click", a.run);
      bar.append(b);
    }
    return bar;
  }
  override ignoreEvent() {
    return true;
  }
}

const actionsField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(v, tr) {
    for (const e of tr.effects) if (e.is(setActions)) return e.value;
    return v;
  },
  provide: (f) => EditorView.decorations.from(f),
});
const setActions = StateEffect.define<DecorationSet>();

/** A quiet row above each block with what can be done to it (stage, unstage). */
function addBlockActions(
  view: EditorView,
  chunks: readonly Chunk[],
  make: NonNullable<DiffInput["blockActions"]>,
) {
  const doc = view.state.doc;
  const out: Range<Decoration>[] = [];
  for (const c of chunks) {
    const at = Math.min(c.fromB, doc.length);
    const first = doc.lineAt(at).number;
    const last = c.toB > c.fromB ? doc.lineAt(Math.min(c.toB - 1, doc.length)).number : first;
    const list = make({ from: first, to: last });
    if (list.length)
      out.push(
        Decoration.widget({ widget: new Actions(list), block: true, side: -1 }).range(
          doc.lineAt(at).from,
        ),
      );
  }
  view.dispatch({
    effects: [StateEffect.appendConfig.of(actionsField), setActions.of(Decoration.set(out, true))],
  });
}

export function mountDiff(host: HTMLElement, input: DiffInput): DiffHandle {
  host.textContent = "";
  const { before, after, path } = input;
  const base: Extension = [
    lineNumbers(),
    EditorView.editable.of(false),
    EditorState.readOnly.of(true),
    EditorView.lineWrapping,
    codeColours(path),
    marks,
  ];
  const count = (t: string) => (t ? t.replace(/\n$/, "").split("\n").length : 0);

  if (before === after || !before || !after) {
    const kind = before === after ? "same" : before ? "deleted" : "new";
    const view = new EditorView({
      parent: host,
      state: EditorState.create({ doc: after || before, extensions: base }),
    });
    host.dataset.kind = kind;
    return {
      kind,
      changes: kind === "same" ? 0 : 1,
      added: kind === "new" ? count(after) : 0,
      removed: kind === "deleted" ? count(before) : 0,
      step: () => {},
      destroy: () => view.destroy(),
    };
  }

  host.dataset.kind = "changed";
  const collapse = { margin: 3, minSize: 6 };
  let focus: EditorView;
  let destroy: () => void;
  let removed = 0;
  if (input.unified) {
    const view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: after,
        extensions: [
          base,
          unifiedMergeView({
            original: before,
            mergeControls: false,
            highlightChanges: false,
            gutter: false,
            collapseUnchanged: collapse,
          }),
        ],
      }),
    });
    focus = view;
    destroy = () => view.destroy();
  } else {
    const merge = new MergeView({
      parent: host,
      a: { doc: before, extensions: base },
      b: { doc: after, extensions: base },
      collapseUnchanged: collapse,
      highlightChanges: false,
      gutter: false,
    });
    wash(merge.a, "del", merge.chunks);
    focus = merge.b;
    destroy = () => merge.destroy();
  }
  const chunks = getChunks(focus.state)?.chunks ?? [];
  const added = wash(focus, "add", chunks);
  const old = EditorState.create({ doc: before }).doc;
  for (const c of chunks)
    if (c.fromA < c.toA)
      removed +=
        old.lineAt(Math.min(Math.max(c.fromA, c.toA - 1), old.length)).number -
        old.lineAt(Math.min(c.fromA, old.length)).number +
        1;
  const stopMap = changeMap(host, focus, chunks);
  if (input.blockActions) addBlockActions(focus, chunks, input.blockActions);
  return {
    kind: "changed",
    changes: chunks.length,
    added,
    removed,
    step(dir) {
      (dir > 0 ? goToNextChunk : goToPreviousChunk)(focus);
      focus.focus();
    },
    destroy() {
      stopMap();
      destroy();
    },
  };
}
