/**
 * Comments of the code drawn as text (ADR-0068): `/** … *\/` as a small page in
 * place of its lines, `//` without its slashes. The text of the file stays as
 * it is; the cursor in a comment, a double click or the icon beside it shows
 * the source.
 */
import {
  type EditorState,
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
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { type Comment, commentsOf, docOf, isProse } from "../kit/doc/comments";
import { el, type Ways } from "../kit/doc/draw";
import { drawDoc } from "../kit/doc/drawComment";
import { iconElement } from "../kit/icons";
import { lineTokens } from "./hoverText";
import { gutterIcons } from "./iconGutter";
import { setReadComments } from "./state";
import { markPattern, marks } from "./todos";

/** Beyond this the file is shown as it is. */
const MOST = 3_000_000;

/** Turns one comment to its source, or back. */
const turn = StateEffect.define<number>({ map: (at, c) => c.mapPos(at) });

interface Found {
  all: Comment[];
  /** Whole-line comments that can be drawn. */
  whole: Comment[];
  /** Where comments start that the person turned to source. */
  source: number[];
  deco: DecorationSet;
  icons: RangeSet<GutterMarker>;
}

class Icon extends GutterMarker {
  constructor(readonly drawn: boolean) {
    super();
  }
  eq(o: Icon) {
    return o.drawn === this.drawn;
  }
  toDOM() {
    const e = el("span", "cm-mark cm-read", iconElement(this.drawn ? "markup" : "page", 14));
    e.title = this.drawn
      ? "Show the source of this comment (right-click: of all)"
      : "Show this comment as text (right-click: all)";
    return e;
  }
}
const SOURCE = new Icon(true);
const DRAWN = new Icon(false);

class Page extends WidgetType {
  constructor(
    readonly text: string,
    readonly indent: number,
    readonly kotlin: boolean,
    readonly go: (at: number, e: MouseEvent) => void,
    readonly web: (url: string) => void,
  ) {
    super();
  }
  eq(o: Page) {
    return o.text === this.text && o.indent === this.indent;
  }
  get estimatedHeight() {
    return Math.max(1, this.text.split("\n").length - 2) * 19;
  }
  toDOM(view: EditorView) {
    const box = el("div", "cm-doc");
    box.style.setProperty("--indent", `${this.indent}ch`);
    const from = () => view.state.doc.lineAt(view.posAtDOM(box)).from + leadOf(this.text);
    const ways: Ways = {
      open: (url, e) => {
        const at = /^sym:(\d+)$/.exec(url);
        if (at) this.go(from() + Number(at[1]), e);
        else this.web(url);
      },
      paint: (code) => {
        const out = document.createDocumentFragment();
        code.split("\n").forEach((line, i) => {
          if (i) out.append("\n");
          for (const t of lineTokens(line)) out.append(t.cls ? el("span", t.cls, t.text) : t.text);
        });
        return out;
      },
    };
    const raw = this.text.trimStart();
    try {
      const page = drawDoc(docOf(raw, this.kotlin), ways);
      if (!page.textContent?.trim()) throw new Error("empty");
      if (!raw.startsWith("/**")) page.classList.add("quiet");
      box.append(page);
    } catch {
      // Whatever it holds, it is never lost from view.
      box.append(el("pre", "", raw));
    }
    box.addEventListener("dblclick", (e) => {
      e.preventDefault();
      const at = from();
      const text = raw.search(/[^/*\s]/);
      view.dispatch({ selection: { anchor: at + Math.max(2, text) } });
      view.focus();
    });
    return box;
  }
}
const leadOf = (t: string) => t.length - t.trimStart().length;

/** Its lines hold nothing else. */
function whole(state: EditorState, c: Comment): boolean {
  if (c.kind === "line") return false;
  const a = state.doc.lineAt(c.from);
  const b = state.doc.lineAt(c.to);
  return !a.text.slice(0, c.from - a.from).trim() && !b.text.slice(c.to - b.from).trim();
}

export function commentPages(opts: {
  kotlin: boolean;
  go: (at: number, e: MouseEvent) => void;
  web: (url: string) => void;
}): Extension {
  const find = (state: EditorState) => {
    const text = state.doc.length > MOST ? "" : state.doc.toString();
    const all = commentsOf(text).filter((c) => text.slice(c.from, c.to).length > 4);
    return {
      all,
      // One that is being written ends nowhere, and is none yet.
      whole: all.filter((c) => whole(state, c)),
    };
  };
  const draw = (
    state: EditorState,
    f: { all: Comment[]; whole: Comment[] },
    source: number[],
  ): Found => {
    const deco: Range<Decoration>[] = [];
    const icons: Range<GutterMarker>[] = [];
    for (const c of f.whole) {
      const line = state.doc.lineAt(c.from);
      if (source.includes(c.from) || within(state, c)) {
        icons.push(DRAWN.range(line.from));
        continue;
      }
      const to = state.doc.lineAt(c.to).to;
      let indent = 0;
      for (const ch of line.text.slice(0, c.from - line.from))
        indent += ch === "\t" ? state.tabSize : 1;
      deco.push(
        Decoration.replace({
          block: true,
          widget: new Page(state.sliceDoc(line.from, c.to), indent, opts.kotlin, opts.go, opts.web),
        }).range(line.from, to),
      );
    }
    return { ...f, source, deco: Decoration.set(deco), icons: RangeSet.of(icons) };
  };
  const field = StateField.define<Found>({
    create: (s) => draw(s, find(s), []),
    update(old, tr) {
      let source = old.source;
      if (tr.docChanged) source = source.map((p) => tr.changes.mapPos(p, 1));
      for (const e of tr.effects)
        if (e.is(turn))
          source = source.includes(e.value)
            ? source.filter((p) => p !== e.value)
            : [...source, e.value];
      if (!tr.docChanged) {
        const open = (s: EditorState) => old.whole.findIndex((c) => within(s, c));
        if (source === old.source && (!tr.selection || open(tr.startState) === open(tr.state)))
          return old;
        return draw(tr.state, old, source);
      }
      return draw(tr.state, find(tr.state), source);
    },
    provide: (f) => EditorView.decorations.from(f, (v) => v.deco),
  });

  /** The comment of the clicked line, drawn or not. */
  const at = (view: EditorView, from: number) =>
    view.state.field(field).whole.find((c) => view.state.doc.lineAt(c.from).from === from);
  return [
    field,
    lines(field),
    gutterIcons.of({
      icon: ".cm-read",
      markers: (v) => v.state.field(field).icons,
      widget: (_, w) => (w instanceof Page ? SOURCE : null),
      mousedown(view, line, e) {
        const c = at(view, line.from);
        if (!c || (e as MouseEvent).button) return false;
        e.preventDefault();
        const source = view.state.field(field).source.includes(c.from);
        // Shown for the cursor in it: the cursor goes before it.
        if (within(view.state, c))
          view.dispatch({
            selection: { anchor: c.from },
            effects: source ? turn.of(c.from) : [],
          });
        else view.dispatch({ effects: turn.of(c.from) });
        return true;
      },
      contextmenu(_v, _l, e) {
        e.preventDefault();
        setReadComments(false);
        return true;
      },
    }),
  ];
}

/** The cursor, or an end of the selection, stands in it. */
const within = (state: EditorState, c: Comment) =>
  state.selection.ranges.some(
    (r) => (r.head > c.from && r.head < c.to) || (r.anchor > c.from && r.anchor < c.to),
  );

const HIDE = Decoration.replace({});
const NOTE = Decoration.mark({ class: "cm-said" });
const TODO = Decoration.mark({ class: "cm-todo" });
const CODE = Decoration.mark({ class: "cm-said-code" });

/** `//` in view: its slashes go, except where the cursor is. */
const lines = (field: StateField<Found>) =>
  ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(view: EditorView) {
        this.decorations = this.build(view);
      }
      update(u: ViewUpdate) {
        if (u.docChanged || u.viewportChanged || u.selectionSet)
          this.decorations = this.build(u.view);
      }
      build(view: EditorView): DecorationSet {
        const { state } = view;
        const all = state.field(field).all;
        const out: Range<Decoration>[] = [];
        const at = new Set(state.selection.ranges.map((r) => state.doc.lineAt(r.head).from));
        for (const { from, to } of view.visibleRanges) {
          for (let i = after(all, from); i < all.length; i++) {
            const c = all[i];
            if (!c || c.from > to) break;
            if (c.kind !== "line") continue;
            const text = state.sliceDoc(c.from, c.to);
            if (!isProse(text)) continue;
            const lead = /^\/\/+\s*/.exec(text)?.[0].length ?? 2;
            const on = at.has(state.doc.lineAt(c.from).from);
            if (!on) out.push(HIDE.range(c.from, c.from + lead));
            out.push(NOTE.range(c.from + lead, c.to));
            const word = new RegExp(markPattern(marks())).exec(text);
            if (word)
              out.push(TODO.range(c.from + word.index, c.from + word.index + word[0].length));
            for (const m of text.matchAll(/`[^`]+`/g)) {
              const a = c.from + m.index;
              const z = a + m[0].length;
              out.push(CODE.range(a, z));
              if (!on) out.push(HIDE.range(a, a + 1), HIDE.range(z - 1, z));
            }
          }
        }
        return Decoration.set(out, true);
      }
    },
    { decorations: (v) => v.decorations },
  );

/** The first comment that ends behind a place. */
function after(all: Comment[], at: number): number {
  let lo = 0;
  let hi = all.length;
  while (lo < hi) {
    const m = (lo + hi) >> 1;
    if ((all[m]?.to ?? 0) < at) lo = m + 1;
    else hi = m;
  }
  return lo;
}

/** With drawing off: an icon beside each comment that turns it on. */
export const commentSources: Extension = (() => {
  const marks = (state: EditorState) => {
    const text = state.doc.length > MOST ? "" : state.doc.toString();
    return RangeSet.of(
      commentsOf(text)
        .filter((c) => c.kind === "doc" && whole(state, c))
        .map((c) => DRAWN.range(state.doc.lineAt(c.from).from)),
    );
  };
  const field = StateField.define<RangeSet<GutterMarker>>({
    create: marks,
    update: (old, tr) => (tr.docChanged ? marks(tr.state) : old),
  });
  const on = (_v: EditorView, _l: { from: number }, e: Event) => {
    e.preventDefault();
    setReadComments(true);
    return true;
  };
  return [
    field,
    gutterIcons.of({
      icon: ".cm-read",
      markers: (v) => v.state.field(field),
      mousedown: on,
      contextmenu: on,
    }),
  ];
})();
