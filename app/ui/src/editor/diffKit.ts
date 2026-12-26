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
  getOriginalDoc,
  goToNextChunk,
  goToPreviousChunk,
  MergeView,
  originalDocChangeEffect,
  unifiedMergeView,
} from "@codemirror/merge";
import {
  ChangeSet,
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
  /** Says no when nothing came of it, so the button goes back to what it was. */
  run: () => undefined | Promise<boolean>;
}

export interface DiffInput {
  before: string;
  after: string;
  path: string;
  unified?: boolean;
  /** Which difference this is: another one starts afresh, folded and at its top. */
  of?: string;
  /** The number of the first line on either side, when the texts are a part of a file. */
  start?: { old: number; new: number };
  /** A right-click on lines (1-based) of one side; the selection's when it is inside one. */
  onMenu?: (side: "old" | "new", from: number, to: number, e: MouseEvent) => void;
  /** What can be done to each block: buttons between the sides, or above it when unified. */
  blockActions?: (block: Block, revert: BlockEdit) => BlockAction[];
  /** More for one side's editor; `both` when that one text shows the old lines too. */
  extra?: (side: "old" | "new", both: boolean) => Extension;
}
export interface DiffHandle {
  /** `new` and `deleted` have one side only. */
  kind: "changed" | "new" | "deleted" | "same";
  changes: number;
  added: number;
  removed: number;
  step(dir: 1 | -1): void;
  /** Shows new texts or actions in the same editors; null when it has to be built anew. */
  update(input: DiffInput): DiffHandle | null;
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

/** Removed lines in one text are drawn by the library as plain text; they get the same colours. */
function removedColours(path: string): Extension {
  if (!CODE.test(path)) return [];
  const colour = (view: EditorView) => {
    for (const del of view.dom.querySelectorAll<HTMLElement>(".cm-deletedLine > del")) {
      if (del.dataset.lit) continue;
      del.dataset.lit = "1";
      const text = del.textContent ?? "";
      if (!text) continue;
      del.replaceChildren(
        ...lineTokens(text).map((t) => {
          if (!t.cls) return document.createTextNode(t.text);
          const s = document.createElement("span");
          s.className = t.cls;
          s.textContent = t.text;
          return s;
        }),
      );
    }
  };
  return ViewPlugin.fromClass(
    class {
      constructor(v: EditorView) {
        this.later(v);
      }
      update(u: ViewUpdate) {
        this.later(u.view);
      }
      /** The blocks are on the page only after the update. */
      later(view: EditorView) {
        view.requestMeasure({ key: this, read: () => null, write: () => colour(view) });
      }
    },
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
    return tr.docChanged
      ? { lines: v.lines.map(tr.changes), numbers: v.numbers.map(tr.changes) }
      : v;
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
  place();
  return () => {
    watch.disconnect();
    map.remove();
  };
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
  const show = (on: boolean) => {
    b.className = on ? `${a.icon} on` : a.icon;
    b.setAttribute("aria-pressed", String(on));
    if (words) b.textContent = on ? "Kept" : "Keep";
  };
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
  b.addEventListener("click", () => {
    const done = a.run();
    if (a.icon !== "keep") return;
    // It shows at once; git's answer follows.
    show(!a.on);
    void done?.then((ok) => {
      if (!ok) show(!!a.on);
    });
  });
  return b;
}

/** What can be done to one block; the same key means the same block, texts and state. */
interface Doable {
  key: string;
  list: BlockAction[];
}

class Actions extends WidgetType {
  constructor(readonly all: Doable) {
    super();
  }
  override eq(other: Actions) {
    return other.all.key === this.all.key;
  }
  override toDOM() {
    const bar = document.createElement("div");
    bar.className = "df-actions";
    bar.append(...this.all.list.map((a) => actionButton(a, true)));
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
    return v.map(tr.changes);
  },
  provide: (f) => EditorView.decorations.from(f),
});
const setActions = StateEffect.define<DecorationSet>();

/** Unified: a quiet row above each block with what can be done to it. */
function addBlockActions(view: EditorView, chunks: readonly Chunk[], make: (c: Chunk) => Doable) {
  const doc = view.state.doc;
  const out: Range<Decoration>[] = [];
  for (const c of chunks) {
    const all = make(c);
    if (all.list.length)
      out.push(
        Decoration.widget({ widget: new Actions(all), block: true, side: -1 }).range(
          doc.lineAt(Math.min(c.fromB, doc.length)).from,
        ),
      );
  }
  view.dispatch({
    effects: setActions.of(Decoration.set(out, true)),
  });
}

function mountDiff(host: HTMLElement, input: DiffInput): DiffHandle {
  host.textContent = "";
  const { before, after, path } = input;
  /** What it shows now; an update puts a newer one here. */
  let shown = input;
  const numbers = (side: "old" | "new") => {
    const first = input.start?.[side] ?? 1;
    return lineNumbers(first > 1 ? { formatNumber: (n) => String(n + first - 1) } : {});
  };
  const base: Extension = [
    EditorView.editable.of(false),
    EditorState.readOnly.of(true),
    EditorView.lineWrapping,
    codeColours(path),
    marks,
    actionsField,
  ];
  const menu = (side: "old" | "new") =>
    EditorView.domEventHandlers({
      contextmenu: (e, view) => {
        const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
        if (!shown.onMenu || pos === null) return false;
        const doc = view.state.doc;
        const sel = view.state.selection.main;
        // Beside the selected text, on one of its lines, still means the selection.
        const inside = doc.lineAt(sel.from).from <= pos && pos <= doc.lineAt(sel.to).to;
        const span = !sel.empty && inside ? sel : { from: pos, to: pos };
        const from = doc.lineAt(span.from).number;
        const end = doc.lineAt(span.to);
        // A selection that ends at the start of a line does not hold that line.
        const to = end.from === span.to && end.number > from ? end.number - 1 : end.number;
        shown.onMenu(side, from, to, e);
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
        extensions: [
          numbers(after ? "new" : "old"),
          base,
          menu(after ? "new" : "old"),
          input.extra?.(after ? "new" : "old", false) ?? [],
        ],
      }),
    });
    host.dataset.kind = kind;
    const handle: DiffHandle = {
      kind,
      changes: kind === "same" ? 0 : 1,
      added: kind === "new" ? count(after) : 0,
      removed: kind === "deleted" ? count(before) : 0,
      step: () => {},
      update: (next) => {
        if (next.before !== before || next.after !== after || !alike(shown, next)) return null;
        shown = next;
        return handle;
      },
      destroy: () => view.destroy(),
    };
    return handle;
  }

  host.dataset.kind = "changed";
  let old = EditorState.create({ doc: before }).doc;
  let now = EditorState.create({ doc: after }).doc;
  const actions = (c: Chunk): Doable => {
    const [block, back] = [blockOf(now, c), revertEdit(old, now, c)];
    const list = shown.blockActions?.(block, back) ?? [];
    const state = list.map((a) => [a.label, a.on]);
    return { key: JSON.stringify([block, back, state]), list };
  };
  const collapse = { margin: 3, minSize: 6 };
  let focus: EditorView;
  let destroy: () => void;
  let merge: MergeView | undefined;
  /** The buttons between the sides, for the block they stand beside now. */
  const fill = (box: HTMLElement) => {
    const c = merge?.chunks[Number(box.dataset.chunk)];
    if (!c) return;
    const all = actions(c);
    if (box.dataset.key === all.key) return;
    box.dataset.key = all.key;
    box.replaceChildren(...all.list.map((a) => actionButton(a, false)));
  };
  if (input.unified) {
    const view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: after,
        extensions: [
          numbers("new"),
          base,
          menu("new"),
          input.extra?.("new", true) ?? [],
          unifiedMergeView({
            original: before,
            mergeControls: false,
            highlightChanges: false,
            gutter: false,
            collapseUnchanged: collapse,
          }),
          removedColours(path),
        ],
      }),
    });
    focus = view;
    destroy = () => view.destroy();
  } else {
    merge = new MergeView({
      parent: host,
      a: {
        doc: before,
        extensions: [numbers("old"), base, menu("old"), input.extra?.("old", false) ?? []],
      },
      b: {
        doc: after,
        extensions: [numbers("new"), base, menu("new"), input.extra?.("new", false) ?? []],
      },
      collapseUnchanged: collapse,
      highlightChanges: false,
      gutter: false,
      // The library keeps the buttons beside their blocks; what they do is ours.
      revertControls: input.blockActions ? "a-to-b" : undefined,
      renderRevertControl: () => {
        const box = document.createElement("div");
        box.className = "df-between";
        // It says which block this is only after we return.
        queueMicrotask(() => fill(box));
        return box;
      },
    });
    focus = merge.b;
    // A comment box that grows or goes leaves the other side as it was: line them up again.
    const [a, b] = [merge.a.contentDOM, merge.b.contentDOM];
    const level = new ResizeObserver(() => {
      if (Math.abs(a.offsetHeight - b.offsetHeight) > 1) merge?.reconfigure({});
    });
    level.observe(a);
    level.observe(b);
    destroy = () => {
      level.disconnect();
      merge?.destroy();
    };
  }

  let stopMap = () => {};
  /** Tones, counts, the map and the buttons, for the texts as they are now. */
  const paint = (texts: boolean): DiffHandle => {
    const chunks = getChunks(focus.state)?.chunks ?? [];
    if (texts) {
      if (merge) wash(merge.a, "del", chunks);
      handle.added = wash(focus, "add", chunks);
      handle.changes = chunks.length;
      handle.removed = 0;
      for (const c of chunks)
        if (c.fromA < c.toA)
          handle.removed +=
            old.lineAt(Math.min(Math.max(c.fromA, c.toA - 1), old.length)).number -
            old.lineAt(Math.min(c.fromA, old.length)).number +
            1;
      stopMap();
      stopMap = changeMap(host, focus, chunks);
    }
    if (input.unified) addBlockActions(focus, chunks, actions);
    else for (const box of host.querySelectorAll<HTMLElement>(".df-between")) fill(box);
    return { ...handle };
  };
  const handle: DiffHandle = {
    kind: "changed",
    changes: 0,
    added: 0,
    removed: 0,
    step(dir) {
      (dir > 0 ? goToNextChunk : goToPreviousChunk)(focus);
      focus.focus();
    },
    update(next) {
      const { before, after } = next;
      if (before === after || !before || !after || !alike(shown, next)) return null;
      shown = next;
      const [a, b] = [
        EditorState.create({ doc: before }).doc,
        EditorState.create({ doc: after }).doc,
      ];
      const [left, right] = [between(old, a), between(now, b)];
      old = a;
      now = b;
      if (left && merge) merge.a.dispatch({ changes: left });
      else if (left) {
        const was = getOriginalDoc(focus.state);
        const change = ChangeSet.of(left, was.length);
        focus.dispatch({ effects: originalDocChangeEffect(focus.state, change) });
      }
      if (right) focus.dispatch({ changes: right });
      return paint(!!left || !!right);
    },
    destroy() {
      stopMap();
      destroy();
    },
  };
  return paint(true);
}

/** Whether the same editors can show both. */
const alike = (a: DiffInput, b: DiffInput) =>
  a.path === b.path &&
  a.of === b.of &&
  !a.unified === !b.unified &&
  !a.blockActions === !b.blockActions &&
  !a.extra === !b.extra &&
  a.start?.old === b.start?.old &&
  a.start?.new === b.start?.new;

/** The one stretch that turns a text into another, or null when they are the same. */
function between(a: Text, b: Text): { from: number; to: number; insert: Text } | null {
  if (a.eq(b)) return null;
  const [x, y] = [a.toString(), b.toString()];
  const most = Math.min(x.length, y.length);
  let from = 0;
  while (from < most && x[from] === y[from]) from++;
  let end = 0;
  while (end < most - from && x[x.length - 1 - end] === y[y.length - 1 - end]) end++;
  return { from, to: x.length - end, insert: b.slice(from, y.length - end) };
}

/** Shows a difference in `host`, in the editors that are there when they can take it. */
export function showDiff(host: HTMLElement, last: DiffHandle | null, input: DiffInput): DiffHandle {
  const same = last?.update(input);
  if (same) return same;
  last?.destroy();
  return mountDiff(host, input);
}
