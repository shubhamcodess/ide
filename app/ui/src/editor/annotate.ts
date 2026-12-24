/**
 * Who last changed each line (U4). One reading of `git blame` serves the
 * column beside the line numbers (asked for per file), the author at the end
 * of the current line, the authors above classes and methods, and the status
 * bar. It is read once per open file, after the file is on screen, and never
 * when all of these are off.
 */
import {
  type ChangeDesc,
  Compartment,
  type EditorState,
  type Extension,
  Facet,
  MapMode,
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
  gutter,
  showTooltip,
  type Tooltip,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { ago } from "../core/estate";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { iconElement } from "../kit/icons";
import { openLog } from "./branches";
import { headOf } from "./compare";
import { openHistory } from "./history";
import { issuesTouched, worstOn } from "./issues";
import { diffLines } from "./lineDiff";
import { gitTick, setLineWho, whoAbove, whoAtLine } from "./state";
import { outlineField, SCOPES, setOutline } from "./sticky";
import { countsTouched, declarations, endText, inRows, usesElement, usesOf } from "./usages";
import { WhoCard } from "./WhoCard";
import { ages, authorsOf, shortName } from "./whoText";

interface Commit {
  author: string;
  email: string;
  time: number;
  summary: string;
  /** The file's path in that commit, and the version before it. */
  path: string;
  previous?: string;
  previous_path?: string;
}
interface Blame {
  lines: { line: number; sha: string }[];
  commits: Record<string, Commit>;
}
export interface Note {
  /** The line, 1-based. */
  line: number;
  sha: string;
  /** Said on the first line of a run from one commit only. */
  first: boolean;
}

/** Lines of a blame as notes; lines not committed yet have none. */
export function notesOf(lines: Blame["lines"]): Note[] {
  let last = "";
  return lines.flatMap((l) => {
    const first = l.sha !== last;
    last = l.sha;
    return /^0+$/.test(l.sha) ? [] : [{ line: l.line, sha: l.sha, first }];
  });
}

const [annotated, setAnnotated] = createSignal<ReadonlySet<string>>(new Set());
export const isAnnotated = (file: string) => annotated().has(file);
export function toggleAnnotate(file: string) {
  const next = new Set(annotated());
  if (!next.delete(file)) next.add(file);
  setAnnotated(next);
}

class Who extends GutterMarker {
  /** The newer among the file's commits, the stronger the tint. */
  override readonly elementClass: string;
  constructor(
    readonly sha: string,
    readonly first: boolean,
    readonly c: Commit,
    age: number,
  ) {
    super();
    this.elementClass = `cm-age-${age}`;
  }
  override eq(o: Who) {
    return o.sha === this.sha && o.first === this.first && o.elementClass === this.elementClass;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = "cm-who";
    if (this.first) {
      const who = document.createElement("span");
      who.className = "cm-who-name";
      who.textContent = this.c.author;
      el.append(who, ago(this.c.time));
    }
    return el;
  }
}

/** Notes after an edit that adds or removes lines: each stays with its own line, one per line. */
export function moveNotes(set: RangeSet<GutterMarker>, by: ChangeDesc, doc: Text) {
  const out: Range<GutterMarker>[] = [];
  let last = -1;
  for (const i = set.iter(); i.value; i.next()) {
    if (by.mapPos(i.from, 1, MapMode.TrackDel) === null && i.from > 0) continue;
    const at = doc.lineAt(Math.min(by.mapPos(i.from, 1), doc.length)).from;
    if (at > last) out.push(i.value.range(at));
    last = Math.max(last, at);
  }
  return RangeSet.of(out);
}

/** Notes of one text on another: a line that is the same on both keeps its note. */
export function carryNotes(set: RangeSet<GutterMarker>, old: Text, now: Text) {
  const edits = diffLines(old.toJSON(), now.toJSON());
  const out: Range<GutterMarker>[] = [];
  let next = 0;
  let shift = 0;
  for (const i = set.iter(); i.value; i.next()) {
    const line = old.lineAt(i.from).number - 1;
    for (let e = edits[next]; e && e.a[1] <= line; e = edits[++next]) shift = e.b[1] - e.a[1];
    const e = edits[next];
    if (e && e.a[0] <= line) continue;
    const at = line + shift + 1;
    if (at <= now.lines) out.push(i.value.range(now.line(at).from));
  }
  return RangeSet.of(out);
}

const setNotes = StateEffect.define<RangeSet<GutterMarker>>();
const notes = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) if (e.is(setNotes)) return e.value;
    if (!tr.docChanged) return set;
    // Typing within lines is the usual case and stays cheap.
    return tr.startState.doc.lines === tr.newDoc.lines
      ? set.map(tr.changes)
      : moveNotes(set, tr.changes, tr.newDoc);
  },
});

/** Whether git has answered: before that, a line without a note says nothing. */
const known = StateField.define<boolean>({
  create: () => false,
  update: (v, tr) => v || tr.effects.some((e) => e.is(setNotes)),
});

/** The note of the line starting at `from`. */
function noteAt(state: EditorState, from: number): Who | null {
  let found: Who | null = null;
  state.field(notes, false)?.between(from, from, (_f, _t, m) => {
    if (m instanceof Who) found = m;
    return false;
  });
  return found;
}

// ------------------------------------------------------------ the card

const setTip = StateEffect.define<Tooltip | null>();
const tipField = StateField.define<Tooltip | null>({
  create: () => null,
  update(tip, tr) {
    for (const e of tr.effects) if (e.is(setTip)) return e.value;
    return tr.docChanged ? null : tip;
  },
  provide: (f) => showTooltip.from(f),
});

const OPEN_AFTER = 350;
/** Long enough to move from the name to the card. */
const CLOSE_AFTER = 250;

/** Opens a commit's card while the pointer rests on its name, and closes it once it has left both. */
class Card {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private shown = "";
  constructor(private readonly place: () => { root: string; file: string } | null) {}

  over(view: EditorView, pos: number, who: Who) {
    clearTimeout(this.timer);
    const key = `${pos}:${who.sha}`;
    if (this.shown === key) return;
    const { doc } = view.state;
    this.timer = setTimeout(() => {
      const at = this.place();
      // Typing meanwhile means the pointer only happens to rest here.
      if (!at || view.state.doc !== doc || !view.dom.isConnected || pos > view.state.doc.length)
        return;
      this.shown = key;
      view.dispatch({ effects: setTip.of(this.tip(view, pos, who, at)) });
    }, OPEN_AFTER);
  }
  out(view: EditorView) {
    clearTimeout(this.timer);
    if (this.shown) this.timer = setTimeout(() => this.close(view), CLOSE_AFTER);
  }
  close(view: EditorView) {
    clearTimeout(this.timer);
    this.shown = "";
    if (view.state.field(tipField, false)) view.dispatch({ effects: setTip.of(null) });
  }
  stop() {
    clearTimeout(this.timer);
  }

  private tip(
    view: EditorView,
    pos: number,
    who: Who,
    at: { root: string; file: string },
  ): Tooltip {
    const { c, sha } = who;
    const act = (run: () => void) => () => {
      this.close(view);
      run();
    };
    return {
      pos,
      above: false,
      create: () => {
        const dom = document.createElement("div");
        dom.className = "hover-card who-card";
        dom.addEventListener("mouseenter", () => clearTimeout(this.timer));
        dom.addEventListener("mouseleave", () => this.out(view));
        const line = view.state.doc.lineAt(Math.min(pos, view.state.doc.length)).number;
        const dispose = render(
          () =>
            WhoCard({
              root: at.root,
              sha,
              author: c.author,
              email: c.email,
              time: c.time,
              summary: c.summary,
              actions: [
                {
                  label: "What changed",
                  title: "This file, before and after the commit",
                  run: act(() => showChange(at.root, sha, c)),
                },
                {
                  label: "The whole commit",
                  title: "Show it in the Git log",
                  run: act(() => openLog(at.root, sha)),
                },
                {
                  label: "History of this line",
                  run: act(() => void openHistory(at.file, { from: line, to: line })),
                },
              ],
            }),
          dom,
        );
        return { dom, destroy: dispose };
      },
    };
  }
}

/** The file before and after a commit. */
function showChange(root: string, sha: string, c: Commit) {
  openView("diff", {
    props: {
      title: `${c.path.split("/").pop()} (${sha.slice(0, 8)})`,
      mode: "commit",
      root,
      path: c.path,
      old: c.previous_path ?? "",
      rev: sha,
      base: c.previous ?? "",
    },
  });
}

// ------------------------------------------- at the end of the current line

/** The words are drawn by CSS, so they are never part of the line's text. */
class LineWho extends WidgetType {
  constructor(
    readonly text: string,
    /** Letters of the usage count before it. */
    readonly after: number,
  ) {
    super();
  }
  override eq(o: LineWho) {
    return o.text === this.text && o.after === this.after;
  }
  toDOM() {
    const el = document.createElement("span");
    el.className = "cm-line-who";
    if (this.after) el.style.setProperty("--after", `${this.after + 2}ch`);
    el.dataset.text = this.text;
    return el;
  }
  override ignoreEvent() {
    return false;
  }
}

const NOT_YET = "Not committed yet";

const currentLine = (file: string, root: () => string | undefined, card: Card) =>
  ViewPlugin.fromClass(
    class {
      decorations: DecorationSet = Decoration.none;
      constructor(view: EditorView) {
        this.decorations = this.build(view.state);
      }
      update(u: ViewUpdate) {
        if (
          u.docChanged ||
          u.selectionSet ||
          issuesTouched(u.transactions) ||
          u.transactions.some(countsTouched) ||
          u.startState.field(notes, false) !== u.state.field(notes, false)
        )
          this.decorations = this.build(u.state);
      }
      build(state: EditorState): DecorationSet {
        const line = state.doc.lineAt(state.selection.main.head);
        const at = root();
        const who = noteAt(state, line.from);
        if (!at || !state.field(known, false) || (!who && !line.text.trim())) {
          setLineWho(file, undefined);
          return Decoration.none;
        }
        const when = who ? `${shortName(who.c.author)}, ${ago(who.c.time)}` : NOT_YET;
        setLineWho(file, {
          text: when,
          title: who ? `${who.c.summary}\nClick to show the commit` : "This line is your own work",
          show: who ? () => openLog(at, who.sha) : undefined,
        });
        const text = who ? `${when} · ${who.c.summary}` : when;
        // One note per line: a problem comes first, and the status bar still says who.
        if (worstOn(state, line)) return Decoration.none;
        return Decoration.set(
          Decoration.widget({
            widget: new LineWho(text, endText(state, line.to).length),
            side: 2,
          }).range(line.to),
        );
      }
      destroy() {
        setLineWho(file, undefined);
      }
    },
    {
      decorations: (v) => v.decorations,
      eventHandlers: {
        mouseover(e, view) {
          if (!(e.target instanceof Element) || !e.target.closest(".cm-line-who")) return;
          const line = view.state.doc.lineAt(view.state.selection.main.head);
          const who = noteAt(view.state, line.from);
          if (who) card.over(view, line.to, who);
        },
        mouseout(e, view) {
          if (e.target instanceof Element && e.target.closest(".cm-line-who")) card.out(view);
        },
      },
    },
  );

// ------------------------------------------------ above classes and methods

/** The authors' rows, for the run buttons that stand on the same line of code. */
export const authorRows = Facet.define<DecorationSet>();
/** Where run buttons stand: they take the authors into their own row. */
export const runRows = Facet.define<RangeSet<GutterMarker>>();
const standsIn = (sets: readonly RangeSet<GutterMarker>[], at: number) => {
  let hit = false;
  for (const s of sets)
    s.between(at, at, () => {
      hit = true;
    });
  return hit;
};

export class Authors extends WidgetType {
  constructor(
    readonly text: string,
    readonly indent: number,
    readonly from: number,
    readonly to: number,
    readonly name: string,
    readonly file: string,
    /** How often it is used, and what to ask for on a click. */
    readonly uses: string,
    readonly key: string,
  ) {
    super();
  }
  override eq(o: Authors) {
    return (
      o.text === this.text &&
      o.uses === this.uses &&
      o.key === this.key &&
      o.indent === this.indent &&
      o.from === this.from &&
      o.to === this.to
    );
  }
  override get estimatedHeight() {
    return 18;
  }
  toDOM(view: EditorView) {
    const el = document.createElement("div");
    el.className = "cm-authors";
    el.style.paddingLeft = `calc(${this.indent}ch + 6px)`;
    // Its place is held while git is still reading, so the code never moves down.
    if (!this.text) return el;
    if (this.text === NOT_YET) {
      const mine = document.createElement("span");
      mine.append(iconElement("user", 11), this.text);
      el.append(mine);
      this.addUses(el, view);
      return el;
    }
    const b = document.createElement("button");
    b.type = "button";
    b.tabIndex = -1;
    b.append(iconElement("user", 11), this.text);
    b.title = `History of ${this.name}`;
    b.addEventListener("mousedown", (e) => {
      e.preventDefault();
      void openHistory(this.file, { from: this.from, to: this.to, name: this.name });
    });
    el.append(b);
    this.addUses(el, view);
    return el;
  }
  /** After the author, so that a count that comes later moves nothing. */
  private addUses(el: HTMLElement, view: EditorView) {
    if (this.uses) el.append(usesElement(view, this.key, this.uses, "button"));
  }
  override ignoreEvent() {
    return true;
  }
}

function authorsAbove(state: EditorState, file: string): DecorationSet {
  const { doc } = state;
  const set = state.field(notes, false);
  if (!set) return Decoration.none;
  const read = state.field(known, false);
  const out: Range<Decoration>[] = [];
  const taken = new Set<number>();
  for (const d of declarations(state.field(outlineField, false) ?? [])) {
    const it = d.item;
    if (SCOPES.test(it.kind)) {
      const from = it.range.start.line + 1;
      const to = Math.min(it.range.end.line + 1, doc.lines);
      if (from <= to && !taken.has(from)) {
        taken.add(from);
        const lines: { who: string; time: number; sha: string }[] = [];
        set.between(doc.line(from).from, doc.line(to).to, (_f, _t, m) => {
          if (m instanceof Who) lines.push({ who: m.c.author, time: m.c.time, sha: m.sha });
        });
        const { names, last } = authorsOf(lines);
        const start = doc.line(from);
        const more = names.length > 1 ? ` and ${names.length - 1} more` : "";
        const text = last
          ? `${shortName(names[0] ?? "")}${more}, ${ago(last.time)}`
          : read
            ? NOT_YET
            : "";
        out.push(
          Decoration.widget({
            block: true,
            side: -1,
            widget: new Authors(
              text,
              /^[\t ]*/.exec(start.text)?.[0].replaceAll("\t", " ".repeat(state.tabSize)).length ??
                0,
              from,
              to,
              it.name,
              file,
              text ? usesOf(state, d) : "",
              d.key,
            ),
          }).range(start.from),
        );
      }
    }
  }
  return Decoration.set(out, true);
}

const above = (file: string) =>
  StateField.define<DecorationSet>({
    create: (state) => authorsAbove(state, file),
    update(set, tr) {
      if (tr.effects.some((e) => e.is(setNotes) || e.is(setOutline)) || countsTouched(tr))
        return authorsAbove(tr.state, file);
      return tr.docChanged ? set.map(tr.changes) : set;
    },
    provide: (f) => [
      authorRows.from(f),
      EditorView.decorations.compute([f, runRows], (state) => {
        const taken = state.facet(runRows);
        const set = state.field(f);
        return taken.some((t) => t.size)
          ? set.update({ filter: (from) => !standsIn(taken, from) })
          : set;
      }),
    ],
  });

// -------------------------------------------------------------- per editor

interface Read {
  tick: number;
  saved: Text;
  root: string;
  notes: RangeSet<GutterMarker>;
}
/** Files git had nothing to say about: no place is held there the next time. */
const nobody = new Set<string>();
/** What was read of the last files, so going between tabs reads nothing again. */
const reads = new Map<string, Read>();
const KEEP = 30;

export class Annotations {
  private readonly slot = new Compartment();
  readonly extension: Extension = this.slot.of([]);
  private view: EditorView | null = null;
  private asked = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private on = "";
  /** What git said, on the text it read. */
  private base: Read | null = null;
  private readonly card = new Card(() =>
    this.base ? { root: this.base.root, file: this.file } : null,
  );

  constructor(
    private readonly file: string,
    /** The text on disk, which is what git reads. */
    private readonly saved: () => Text,
  ) {}

  attach(view: EditorView) {
    this.view = view;
  }

  /** What the person wants to see here, as one word to compare. */
  private wanted() {
    return [isAnnotated(this.file) && "side", whoAtLine() && "line", whoAbove() && "above"]
      .filter(Boolean)
      .join(" ");
  }

  private parts(on: string): Extension {
    if (!on) return [];
    const { card, file } = this;
    const at = (line: { from: number }, v: EditorView) => noteAt(v.state, line.from);
    return [
      notes,
      known,
      tipField,
      on.includes("side")
        ? gutter({
            class: "cm-who-gutter",
            markers: (v) => v.state.field(notes),
            domEventHandlers: {
              mousedown: (v, line) => {
                const who = at(line, v);
                if (who && this.base) openLog(this.base.root, who.sha);
                return true;
              },
              mousemove: (v, line) => {
                const who = at(line, v);
                if (who) card.over(v, line.from, who);
                else card.out(v);
                return false;
              },
              mouseleave: (v) => {
                card.out(v);
                return false;
              },
            },
          })
        : [],
      on.includes("line") ? currentLine(file, () => this.base?.root, card) : [],
      on.includes("above") ? [inRows.of(true), above(file)] : [],
    ];
  }

  /** Shows, refreshes or removes the notes, as the person asked. */
  async sync() {
    const mine = ++this.asked;
    const view = this.view;
    if (!view) return;
    const on = this.wanted();
    if (!on) {
      this.base = null;
      this.show(view, "");
      return;
    }
    // At once, so that the rows above methods have their place from the first paint.
    if (!this.on && !nobody.has(this.file)) this.show(view, on);
    try {
      const read = await this.read();
      if (mine !== this.asked || view !== this.view) return;
      this.base = read;
      nobody.delete(this.file);
      this.show(view, on);
      await this.align();
    } catch (e) {
      if (mine !== this.asked || view !== this.view) return;
      // Outside Git, or not added yet: nobody to name. Said only where it was asked for.
      this.base = null;
      nobody.add(this.file);
      this.show(view, "");
      if (!isAnnotated(this.file)) return;
      toggleAnnotate(this.file);
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
  }

  private show(view: EditorView, on: string) {
    if (this.on === on) return;
    this.on = on;
    this.card.close(view);
    view.dispatch({ effects: this.slot.reconfigure(this.parts(on)) });
  }

  private async read(): Promise<Read> {
    const tick = gitTick();
    const saved = this.saved();
    const had = reads.get(this.file);
    if (had && had.tick === tick && had.saved.eq(saved)) return had;
    const { repo } = await headOf(this.file);
    if (!repo) throw new Error("This file is not in a Git repository.");
    const b = await call<Blame>("git.blame", { ...repo }, 60_000);
    const age = ages(Object.values(b.commits).map((c) => c.time));
    const marks = notesOf(b.lines).flatMap((n) => {
      const c = b.commits[n.sha];
      return c && n.line <= saved.lines
        ? [new Who(n.sha, n.first, c, age.get(c.time) ?? 0).range(saved.line(n.line).from)]
        : [];
    });
    const read = { tick, saved, root: repo.root, notes: RangeSet.of<GutterMarker>(marks) };
    reads.delete(this.file);
    reads.set(this.file, read);
    if (reads.size > KEEP) reads.delete(reads.keys().next().value ?? "");
    return read;
  }

  /** The text changed: once typing pauses, put the notes where the lines are now. */
  changed() {
    if (!this.base) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      // Saved meanwhile: git has other lines to tell about.
      if (this.base && !this.base.saved.eq(this.saved())) void this.sync();
      else void this.align();
    }, 300);
  }

  /** The notes of the saved text, moved along with what was typed since. */
  private async align() {
    const { view, base } = this;
    if (!view || !base) return;
    const now = view.state.doc;
    let set = base.notes;
    if (!now.eq(base.saved)) {
      set = carryNotes(set, base.saved, now);
    }
    if (view.state.field(notes, false)) view.dispatch({ effects: setNotes.of(set) });
  }

  destroy() {
    clearTimeout(this.timer);
    this.card.stop();
    this.base = null;
    this.view = null;
  }
}
