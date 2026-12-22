/**
 * The three columns of the conflict editor: mine, the result (which can be
 * typed in) and theirs, in one scroller with their lines level. What each
 * place holds is kept with the result's text, so undo brings back both.
 */
import { defaultKeymap, history, historyKeymap, invertedEffects } from "@codemirror/commands";
import {
  type ChangeDesc,
  EditorState,
  type Extension,
  type Range,
  StateEffect,
  StateField,
  type Text,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  keymap,
  lineNumbers,
  WidgetType,
} from "@codemirror/view";
import { codeColours } from "./diffKit";
import { merge3, placeIn, type Region, type Side, type Span } from "./merge3";

export type Take = "mine" | "theirs" | "both" | "base";
/** A place in the result: `from` starts its first line, `to` the line after it. */
interface Spot {
  from: number;
  to: number;
  /** It ends with the file, so no line follows it. */
  last: boolean;
  /** It holds no line at all. */
  none: boolean;
  /** What was chosen for a clash; empty while it is open. */
  how: Take | "typed" | "";
}

export interface ConflictInput {
  path: string;
  base: string[];
  mine: string[];
  theirs: string[];
  /** Goes on from here instead of a fresh merge. */
  draft?: ConflictDraft;
  /** The file as it was answered already. */
  answer?: string[];
  /** Who last changed these lines of a side, shown beside the button. */
  who?: (side: Side, lines: Span) => Promise<string>;
  onChange: (open: number) => void;
}
export interface ConflictDraft {
  text: string;
  spots: Spot[];
}
export interface ConflictHandle {
  clashes: number;
  text(): string;
  draft(): ConflictDraft;
  take(how: Take): void;
  takeAll(how: Side): void;
  step(dir: 1 | -1, openOnly?: boolean): void;
  showBase(on: boolean): void;
  destroy(): void;
}

const moved = (list: Spot[], ch: ChangeDesc): Spot[] =>
  list.map((s) => ({
    ...s,
    from: ch.mapPos(s.from, -1),
    to: s.last ? ch.newLength : ch.mapPos(s.to, -1),
  }));
const setSpots = StateEffect.define<Spot[]>({ map: moved });
const spotsField = StateField.define<Spot[]>({
  create: () => [],
  update(list, tr) {
    for (const e of tr.effects) if (e.is(setSpots)) return e.value;
    if (!tr.docChanged) return list;
    const next = moved(list, tr.changes);
    tr.changes.iterChangedRanges((from, to) => {
      list.forEach((s, i) => {
        const n = next[i];
        if (n && from <= s.to && to >= s.from && !(from === s.to && !s.last && s.to > s.from))
          n.how = "typed";
      });
    });
    return next;
  },
});
const setShown = StateEffect.define<boolean>();
const baseShown = StateField.define<boolean>({
  create: () => false,
  update(v, tr) {
    for (const e of tr.effects) if (e.is(setShown)) return e.value;
    return v;
  },
});
const setMarks = StateEffect.define<DecorationSet>();
const marksField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(v, tr) {
    for (const e of tr.effects) if (e.is(setMarks)) return e.value;
    return v.map(tr.changes);
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** Empty height, so the columns stay level. */
class Gap extends WidgetType {
  constructor(
    readonly n: number,
    /** The height of a line: what is out of sight is placed by it, so it must be exact. */
    readonly line: number,
  ) {
    super();
  }
  override eq(o: Gap) {
    return o.n === this.n && o.line === this.line;
  }
  override get estimatedHeight() {
    return this.n * this.line;
  }
  toDOM() {
    const el = document.createElement("div");
    el.className = "cf-gap";
    el.style.setProperty("--n", String(this.n));
    return el;
  }
}
/** The lines as they were before either change. */
class Before extends WidgetType {
  constructor(
    readonly text: string,
    readonly line: number,
  ) {
    super();
  }
  override eq(o: Before) {
    return o.text === this.text && o.line === this.line;
  }
  override get estimatedHeight() {
    return this.text.split("\n").length * this.line;
  }
  toDOM() {
    const el = document.createElement("div");
    el.className = "cf-before";
    el.textContent = this.text;
    el.title = "How it was before either change";
    return el;
  }
}
interface RowButton {
  label: string;
  title: string;
  on: boolean;
  run: () => void;
}
/** The line above a clash: its state or its author, and what can be taken. */
class Row extends WidgetType {
  constructor(
    readonly text: string,
    readonly cls: string,
    readonly buttons: RowButton[],
    readonly who?: Promise<string>,
  ) {
    super();
  }
  override eq(o: Row) {
    return (
      o.text === this.text &&
      o.cls === this.cls &&
      o.buttons.every((b, i) => b.on === this.buttons[i]?.on)
    );
  }
  override get estimatedHeight() {
    return 28;
  }
  override ignoreEvent() {
    return true;
  }
  toDOM() {
    const el = document.createElement("div");
    el.className = `cf-row ${this.cls}`;
    const text = document.createElement("span");
    text.className = "cf-said";
    text.textContent = this.text;
    void this.who?.then((w) => {
      text.textContent = w;
      text.title = w;
    });
    const buttons = this.buttons.map((b) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn sm";
      btn.classList.toggle("on", b.on);
      btn.setAttribute("aria-pressed", String(b.on));
      btn.textContent = b.label;
      btn.title = b.title;
      // The caret stays where it is.
      btn.addEventListener("mousedown", (e) => e.preventDefault());
      btn.addEventListener("click", b.run);
      return btn;
    });
    el.append(...(this.cls.includes("theirs") ? [...buttons, text] : [text, ...buttons]));
    return el;
  }
}

/** Line numbers (0-based, end not included) a place covers now. */
function spanOf(doc: Text, s: Spot): Span {
  if (s.none && s.last) return [doc.lines, doc.lines];
  const from = doc.lineAt(Math.min(s.from, doc.length)).number - 1;
  if (s.last) return [from, doc.lines];
  return [from, Math.max(from, doc.lineAt(Math.min(s.to, doc.length)).number - 1)];
}

function spotsOf(doc: Text, regions: Region[], clash: Spot["how"]): Spot[] {
  const start = (line: number) => (line >= doc.lines ? doc.length : doc.line(line + 1).from);
  return regions.map((r) => ({
    from: start(r.result[0]),
    to: start(r.result[1]),
    last: r.result[1] >= doc.lines,
    none: r.result[0] === r.result[1],
    how: r.kind === "clash" ? clash : r.kind === "theirs" ? "theirs" : "mine",
  }));
}

export function mountConflict(host: HTMLElement, input: ConflictInput): ConflictHandle {
  host.textContent = "";
  const merged = merge3(input.base, input.mine, input.theirs);
  const { regions } = merged;
  const clashAt = regions.flatMap((r, i) => (r.kind === "clash" ? [i] : []));
  const texts = { mine: input.mine, theirs: input.theirs, base: input.base };
  const whoIs = new Map<string, Promise<string>>();
  const who = (side: Side, i: number) => {
    const span = regions[i]?.[side];
    if (!input.who || !span || span[0] === span[1]) return undefined;
    const key = `${side}${i}`;
    let p = whoIs.get(key);
    if (!p) {
      p = input.who(side, span).catch(() => "");
      whoIs.set(key, p);
    }
    return p;
  };

  const look: Extension = [lineNumbers(), codeColours(input.path), marksField];
  const pane = (cls: string, label: string) => {
    const el = document.createElement("div");
    el.className = `cf-pane ${cls}`;
    el.setAttribute("aria-label", label);
    host.append(el);
    return el;
  };
  const still = (side: Side) =>
    new EditorView({
      parent: pane(side, side === "mine" ? "Mine" : "Theirs"),
      state: EditorState.create({
        doc: input[side].join("\n"),
        extensions: [look, EditorView.editable.of(false), EditorState.readOnly.of(true)],
      }),
    });

  const mine = still("mine");
  const start = input.answer
    ? { lines: input.answer, regions: placeIn(merged, input.answer), clash: "typed" as const }
    : { ...merged, clash: "" as const };
  const doc = input.draft?.text ?? start.lines.join("\n");
  const result = new EditorView({
    parent: pane("result", "Result"),
    state: EditorState.create({
      doc,
      extensions: [
        look,
        spotsField.init((s) => input.draft?.spots ?? spotsOf(s.doc, start.regions, start.clash)),
        baseShown,
        history(),
        // What was chosen goes back together with the text.
        invertedEffects.of((tr) =>
          tr.docChanged || tr.effects.some((e) => e.is(setSpots))
            ? [setSpots.of(tr.startState.field(spotsField))]
            : [],
        ),
        keymap.of([...defaultKeymap, ...historyKeymap]),
        EditorView.contentAttributes.of({ "aria-label": "Result", spellcheck: "false" }),
        EditorView.updateListener.of((u) => {
          if (u.startState.field(spotsField) === u.state.field(spotsField) && !u.docChanged) {
            if (u.startState.field(baseShown) === u.state.field(baseShown)) return;
          }
          // The columns are drawn once this update is over.
          queueMicrotask(draw);
        }),
      ],
    }),
  });
  const theirs = still("theirs");
  const views = { mine, theirs };
  let gone = false;

  const take = (i: number, how: Take) => {
    const r = regions[i];
    const list = result.state.field(spotsField);
    const s = list[i];
    if (!r || !s) return;
    const lines =
      how === "both"
        ? [...input.mine.slice(...r.mine), ...input.theirs.slice(...r.theirs)]
        : texts[how].slice(...r[how]);
    const d = result.state.doc;
    const [lo, hi] = spanOf(d, s);
    const start = lo >= d.lines ? d.length + 1 : d.line(lo + 1).from;
    let from = start;
    let to = hi >= d.lines ? d.length : d.line(hi + 1).from;
    let insert = lines.map((l) => `${l}\n`).join("");
    if (hi >= d.lines) {
      // At the end of the file the line break stands before, not after.
      from = lo > 0 ? start - 1 : 0;
      insert = lo > 0 ? lines.map((l) => `\n${l}`).join("") : lines.join("\n");
      to = d.length;
    }
    const changes = result.state.changes({ from, to, insert });
    const next = moved(list, changes);
    const last = hi >= d.lines;
    next[i] = {
      from: Math.min(start, changes.newLength),
      to: last ? changes.newLength : start + insert.length,
      last,
      none: !lines.length,
      how,
    };
    result.dispatch({ changes, effects: setSpots.of(next), userEvent: "input.take" });
  };

  function draw() {
    if (gone) return;
    const state = result.state;
    const spots = state.field(spotsField);
    const withBase = state.field(baseShown);
    const line = Number.parseFloat(getComputedStyle(result.contentDOM).lineHeight) || 20;
    const out: Record<"mine" | "theirs" | "result", Range<Decoration>[]> = {
      mine: [],
      theirs: [],
      result: [],
    };
    const docs = { mine: mine.state.doc, theirs: theirs.state.doc, result: state.doc };
    type Col = keyof typeof docs;
    const cols: Col[] = ["mine", "result", "theirs"];
    /** Above that line, or below the last one; `order` sorts what shares a place. */
    const put = (col: Col, above: number, order: number, widget: WidgetType) => {
      const d = docs[col];
      const end = above >= d.lines;
      out[col].push(
        Decoration.widget({ widget, block: true, side: end ? order : order - 10 }).range(
          end ? d.length : d.line(above + 1).from,
        ),
      );
    };
    const level = (at: Record<Col, number>, n: Record<Col, number>, order: number) => {
      const most = Math.max(n.mine, n.result, n.theirs);
      for (const c of cols) if (most > n[c]) put(c, at[c], order, new Gap(most - n[c], line));
    };
    let done: Record<Col, number> = { mine: 0, result: 0, theirs: 0 };
    let clash = 0;
    regions.forEach((r, i) => {
      const s = spots[i];
      if (!s) return;
      const span = { mine: r.mine, theirs: r.theirs, result: spanOf(state.doc, s) };
      const from = { mine: span.mine[0], result: span.result[0], theirs: span.theirs[0] };
      const to = { mine: span.mine[1], result: span.result[1], theirs: span.theirs[1] };
      // Lines typed between two places move everything after them.
      level(
        from,
        {
          mine: from.mine - done.mine,
          result: from.result - done.result,
          theirs: from.theirs - done.theirs,
        },
        1,
      );
      const open = r.kind === "clash" && !s.how;
      const tall = {
        mine: to.mine - from.mine,
        result: to.result - from.result,
        theirs: to.theirs - from.theirs,
      };
      if (r.kind === "clash") {
        clash++;
        const cls = open ? "open" : "done";
        const b = (label: string, how: Take, title: string): RowButton => ({
          label,
          title,
          on: s.how === how,
          run: () => take(i, how),
        });
        put(
          "mine",
          from.mine,
          2,
          new Row(
            tall.mine ? "" : "Deleted here",
            `${cls} mine`,
            [b("Take mine →", "mine", "Take these lines (⌥1)")],
            who("mine", i),
          ),
        );
        put(
          "result",
          from.result,
          2,
          new Row(`${open ? "Clash" : "Settled"} ${clash} of ${clashAt.length}`, `${cls} result`, [
            b("Both", "both", "Mine first, then theirs (⌥2)"),
            b("Before", "base", "As it was before either change"),
          ]),
        );
        put(
          "theirs",
          from.theirs,
          2,
          new Row(
            tall.theirs ? "" : "Deleted here",
            `${cls} theirs`,
            [b("← Take theirs", "theirs", "Take these lines (⌥3)")],
            who("theirs", i),
          ),
        );
        if (withBase && r.base[1] > r.base[0]) {
          put("result", from.result, 3, new Before(input.base.slice(...r.base).join("\n"), line));
          tall.result += r.base[1] - r.base[0];
        }
      }
      const tone = r.kind === "clash" ? (open ? "cf-open" : "cf-done") : "cf-auto";
      for (const c of cols) {
        // A side that did not change here has nothing to show.
        if (c !== "result" && r.kind !== "clash" && r.kind !== "same" && r.kind !== c) continue;
        for (let l = from[c]; l < Math.min(to[c], docs[c].lines); l++)
          out[c].push(Decoration.line({ class: tone }).range(docs[c].line(l + 1).from));
      }
      level(to, tall, 4);
      done = to;
    });
    for (const c of cols) {
      const view = c === "result" ? result : views[c];
      view.dispatch({ effects: setMarks.of(Decoration.set(out[c], true)) });
    }
    input.onChange(clashAt.filter((i) => !spots[i]?.how).length);
  }

  /** The clash at or nearest after the caret. */
  let current = clashAt[0] ?? -1;
  const step = (dir: 1 | -1, openOnly = false) => {
    const spots = result.state.field(spotsField);
    const list = openOnly ? clashAt.filter((i) => !spots[i]?.how) : clashAt;
    if (!list.length) return;
    const pos = list.findIndex((i) => i >= current);
    const on = list[pos] === current;
    const n = dir > 0 ? (pos < 0 ? 0 : on ? pos + 1 : pos) : pos < 0 ? list.length - 1 : pos - 1;
    current = list[(n + list.length) % list.length] ?? current;
    show(current);
  };
  const show = (i: number) => {
    const s = result.state.field(spotsField)[i];
    if (!s) return;
    const at = Math.min(s.from, result.state.doc.length);
    result.dispatch({ selection: { anchor: at } });
    result.focus();
    // The columns scroll together in the host, not in the editor.
    requestAnimationFrame(() => {
      const top = result.lineBlockAt(at).top;
      host.scrollTo({ top: Math.max(0, top - host.clientHeight / 3) });
    });
  };

  // Sideways too: one column moved, all moved.
  const scrollers = [mine, result, theirs].map((v) => v.scrollDOM);
  const sideways = (e: Event) => {
    const x = (e.target as HTMLElement).scrollLeft;
    for (const s of scrollers) if (s.scrollLeft !== x) s.scrollLeft = x;
  };
  for (const s of scrollers) s.addEventListener("scroll", sideways, { passive: true });

  // The rows over a clash stay in the seen part of their column.
  const fit = new ResizeObserver(() => {
    for (const v of [mine, result, theirs]) {
      const left = v.scrollDOM.querySelector<HTMLElement>(".cm-gutters")?.offsetWidth ?? 0;
      v.dom.style.setProperty("--cf-left", `${left}px`);
      v.dom.style.setProperty("--cf-w", `${v.scrollDOM.clientWidth - left}px`);
    }
  });
  for (const v of [mine, result, theirs]) {
    fit.observe(v.scrollDOM);
    const g = v.scrollDOM.querySelector(".cm-gutters");
    if (g) fit.observe(g);
  }

  draw();
  return {
    clashes: clashAt.length,
    text: () => result.state.doc.toString(),
    draft: () => ({
      text: result.state.doc.toString(),
      spots: result.state.field(spotsField),
    }),
    take: (how) => {
      if (current >= 0) take(current, how);
    },
    takeAll: (how) => {
      for (const i of clashAt) take(i, how);
    },
    step,
    showBase: (on) => result.dispatch({ effects: setShown.of(on) }),
    destroy: () => {
      gone = true;
      fit.disconnect();
      mine.destroy();
      result.destroy();
      theirs.destroy();
    },
  };
}
