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
  type Text,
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
import type { Block } from "./blocks";
import { revertEdit } from "./changeMarks";
import { lineTokens } from "./hoverText";

/** Puts a block of the new side back to the old text. Offsets are of `after`. */
export interface BlockEdit {
  from: number;
  to: number;
  insert: string;
}
export interface BlockAction {
  label: string;
  /** The longer story, on hover. */
  title: string;
  icon: "revert" | "keep";
  /** Already so (a kept block). */
  on?: boolean;
  run: () => void;
}

export interface DiffInput {
  before: string;
  after: string;
  path: string;
  unified?: boolean;
  /** A right-click on lines (1-based) of one side; the selection's when it is inside one. */
  onMenu?: (side: "old" | "new", from: number, to: number, e: MouseEvent) => void;
  /** What can be done to each block: buttons between the sides, or above it when unified. */
  blockActions?: (block: Block, revert: BlockEdit) => BlockAction[];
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
export function codeColours(path: string): Extension {
  if (!CODE.test(path)) return [];
  const paint = (view: EditorView): DecorationSet => {
    const out: Range<Decoration>[] = [];
    for (const { from, to } of view.visibleRanges) {
      for (let at = from; at <= to; ) {
        const line = view.state.doc.lineAt(at);
        let o = line.from;
        for (const t of lineTokens(line.text)) {
          if (t.cls) out.push(Decoration.mark({ class: t.cls }).range(o, o + t.text.length));
          o += t.text.length;
        }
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

const ICON = {
  revert: "M5 12h13M12 6l6 6-6 6",
  keep: "M5 12l5 5 9-10",
};

function actionButton(a: BlockAction, words: boolean): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.className = a.on ? `${a.icon} on` : a.icon;
  b.title = a.title;
  b.setAttribute("aria-label", a.title);
  if (a.icon === "keep") b.setAttribute("aria-pressed", String(!!a.on));
  if (words) b.textContent = a.label;
  else {
    const NS = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(NS, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    const path = document.createElementNS(NS, "path");
    path.setAttribute("d", ICON[a.icon]);
    svg.append(path);
    b.append(svg);
  }
  // The merge view has its own idea of a press here; ours is the click.
  b.addEventListener("mousedown", (e) => {
    e.preventDefault();
    e.stopPropagation();
  });
  b.addEventListener("click", a.run);
  return b;
}

class Actions extends WidgetType {
  constructor(readonly list: BlockAction[]) {
    super();
  }
  override toDOM() {
    const bar = document.createElement("div");
    bar.className = "df-actions";
    bar.append(...this.list.map((a) => actionButton(a, true)));
    return bar;
  }
  override ignoreEvent() {
    return true;
  }
}

function blockOf(doc: Text, c: Chunk): Block {
  const from = c.fromB > doc.length ? doc.lines + 1 : doc.lineAt(c.fromB).number;
  return { from, to: c.toB > c.fromB ? doc.lineAt(Math.min(c.endB, doc.length)).number : from - 1 };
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

/** Unified: a quiet row above each block with what can be done to it. */
function addBlockActions(
  view: EditorView,
  chunks: readonly Chunk[],
  make: (c: Chunk) => BlockAction[],
) {
  const doc = view.state.doc;
  const out: Range<Decoration>[] = [];
  for (const c of chunks) {
    const list = make(c);
    if (list.length)
      out.push(
        Decoration.widget({ widget: new Actions(list), block: true, side: -1 }).range(
          doc.lineAt(Math.min(c.fromB, doc.length)).from,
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
  const menu = (side: "old" | "new") =>
    EditorView.domEventHandlers({
      contextmenu: (e, view) => {
        const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
        if (!input.onMenu || pos === null) return false;
        const doc = view.state.doc;
        const sel = view.state.selection.main;
        // Beside the selected text, on one of its lines, still means the selection.
        const inside = doc.lineAt(sel.from).from <= pos && pos <= doc.lineAt(sel.to).to;
        const span = !sel.empty && inside ? sel : { from: pos, to: pos };
        const from = doc.lineAt(span.from).number;
        const end = doc.lineAt(span.to);
        // A selection that ends at the start of a line does not hold that line.
        const to = end.from === span.to && end.number > from ? end.number - 1 : end.number;
        input.onMenu(side, from, to, e);
        return true;
      },
    });
  const count = (t: string) => (t ? t.replace(/\n$/, "").split("\n").length : 0);

  if (before === after || !before || !after) {
    const kind = before === after ? "same" : before ? "deleted" : "new";
    const view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: after || before,
        extensions: [base, menu(after ? "new" : "old")],
      }),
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
  const old = EditorState.create({ doc: before }).doc;
  const now = EditorState.create({ doc: after }).doc;
  const make = input.blockActions;
  const actions = (c: Chunk) => make?.(blockOf(now, c), revertEdit(old, now, c)) ?? [];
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
          menu("new"),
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
    const merge: MergeView = new MergeView({
      parent: host,
      a: { doc: before, extensions: [base, menu("old")] },
      b: { doc: after, extensions: [base, menu("new")] },
      collapseUnchanged: collapse,
      highlightChanges: false,
      gutter: false,
      // The library keeps the buttons beside their blocks; what they do is ours.
      revertControls: make ? "a-to-b" : undefined,
      renderRevertControl: () => {
        const box = document.createElement("div");
        box.className = "df-between";
        // It says which block this is only after we return.
        queueMicrotask(() => {
          const c = merge.chunks[Number(box.dataset.chunk)];
          if (c) box.append(...actions(c).map((a) => actionButton(a, false)));
        });
        return box;
      },
    });
    wash(merge.a, "del", merge.chunks);
    focus = merge.b;
    destroy = () => merge.destroy();
  }
  const chunks = getChunks(focus.state)?.chunks ?? [];
  const added = wash(focus, "add", chunks);
  for (const c of chunks)
    if (c.fromA < c.toA)
      removed +=
        old.lineAt(Math.min(Math.max(c.fromA, c.toA - 1), old.length)).number -
        old.lineAt(Math.min(c.fromA, old.length)).number +
        1;
  const stopMap = changeMap(host, focus, chunks);
  if (make && input.unified) addBlockActions(focus, chunks, actions);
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
