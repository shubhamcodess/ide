/**
 * Problems on their line (docs/ui.md §2: no squiggles): a pale wash of the
 * problem's colour over the exact range, the line's number in the
 * same colour (the gutter stays free for breakpoints), a tick in the overview at
 * the right edge, and the message at the end of the cursor's line. The syntax check and the language server each own
 * a set; both move with edits and only the one that changed is replaced.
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
  lineNumberMarkers,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import type { Issue, Pos } from "./doc";

export type Origin = "syntax" | "server" | "build";
const ORIGINS: Origin[] = ["syntax", "server", "build"];
export type Severity = NonNullable<Issue["severity"]>;
export interface ShownIssue {
  message: string;
  severity: Severity;
  source: string;
}
/** `current`: checked as it is now; `stale`: being checked again; `unchecked`: no server has looked. */
export type Freshness = "current" | "stale" | "unchecked";

interface Sets {
  syntax: DecorationSet;
  server: DecorationSet;
  build: DecorationSet;
  fresh: Freshness;
}

const setIssues = StateEffect.define<{ origin: Origin; marks: DecorationSet }>();
const setFresh = StateEffect.define<Freshness>();

const RANK: Record<Severity, number> = { error: 3, warning: 2, unresolved: 1, info: 0 };

const field = StateField.define<Sets>({
  create: () => ({
    syntax: Decoration.none,
    server: Decoration.none,
    build: Decoration.none,
    fresh: "unchecked",
  }),
  update(sets, tr) {
    let next = sets;
    if (tr.docChanged) {
      next = {
        syntax: sets.syntax.map(tr.changes),
        server: sets.server.map(tr.changes),
        // A build speaks of the text it saw: gone with the first edit.
        build: Decoration.none,
        fresh: sets.fresh === "current" ? "stale" : sets.fresh,
      };
    }
    for (const e of tr.effects) {
      if (e.is(setIssues)) next = { ...next, [e.value.origin]: e.value.marks };
      if (e.is(setFresh)) next = { ...next, fresh: e.value };
    }
    return next;
  },
  provide: (f) => [
    EditorView.decorations.from(f, (s) => s.syntax),
    EditorView.decorations.from(f, (s) => s.server),
    EditorView.decorations.from(f, (s) => s.build),
    EditorView.editorAttributes.from(f, (s) => ({ "data-issues": s.fresh })),
  ],
});

function offset(state: EditorState, p: Pos): number {
  const line = state.doc.line(Math.min(p.line + 1, state.doc.lines));
  return line.from + Math.min(p.col, line.length);
}

function marksOf(state: EditorState, issues: Issue[]): DecorationSet {
  const out: Range<Decoration>[] = [];
  for (const i of issues) {
    let from = offset(state, i.range.start);
    let to = offset(state, i.range.end);
    const line = state.doc.lineAt(from);
    // An empty range (something missing) marks the character before or after it.
    if (to <= from) {
      to = Math.min(from + 1, line.to);
      if (to === from) from = Math.max(line.from, from - 1);
    }
    if (to <= from) continue;
    const severity = i.severity ?? "error";
    const issue: ShownIssue = { message: i.message, severity, source: i.source ?? "syntax" };
    const tiny = to - from < 3 ? " tiny" : "";
    out.push(Decoration.mark({ class: `cm-issue ${severity}${tiny}`, issue }).range(from, to));
  }
  return Decoration.set(out, true);
}

/** Replaces one origin's problems; nothing is drawn again when there were and are none. */
export function showIssues(view: EditorView, origin: Origin, issues: Issue[]) {
  if (!issues.length && view.state.field(field)[origin].size === 0) return;
  view.dispatch({ effects: setIssues.of({ origin, marks: marksOf(view.state, issues) }) });
}

export function setFreshness(view: EditorView, fresh: Freshness) {
  if (view.state.field(field).fresh !== fresh) view.dispatch({ effects: setFresh.of(fresh) });
}

/** Every problem where it is now (marks move with edits). */
export function currentIssues(state: EditorState): Issue[] {
  const out: Issue[] = [];
  const pos = (o: number): Pos => {
    const line = state.doc.lineAt(o);
    return { line: line.number - 1, col: o - line.from };
  };
  const sets = state.field(field);
  for (const set of ORIGINS.map((o) => sets[o])) {
    set.between(0, state.doc.length, (from, to, d) => {
      out.push({ ...(d.spec.issue as ShownIssue), range: { start: pos(from), end: pos(to) } });
    });
  }
  return out;
}

/** The problems at a position, worst first, with their range. */
export function issuesAt(state: EditorState, at: number) {
  const here: (ShownIssue & { from: number; to: number })[] = [];
  const sets = state.field(field);
  for (const set of ORIGINS.map((o) => sets[o])) {
    set.between(at, at, (from, to, d) => {
      const i = d.spec.issue as ShownIssue;
      // One mistake often comes from both checks in the same words.
      if (!here.some((h) => h.message === i.message)) here.push({ ...i, from, to });
    });
  }
  return here.sort((a, b) => RANK[b.severity] - RANK[a.severity]);
}

/** Colours a line's number; the number itself stays. */
class NumberTone extends GutterMarker {
  override elementClass: string;
  constructor(severity: Severity) {
    super();
    this.elementClass = `cm-issue-line ${severity}`;
  }
}
const TONES: Record<Severity, NumberTone> = {
  error: new NumberTone("error"),
  warning: new NumberTone("warning"),
  unresolved: new NumberTone("unresolved"),
  info: new NumberTone("info"),
};

/** The worst problem starting on each line. */
function worst(state: EditorState): Map<number, Severity> {
  const by = new Map<number, Severity>();
  const sets = state.field(field);
  for (const set of ORIGINS.map((o) => sets[o])) {
    set.between(0, state.doc.length, (from, _to, d) => {
      const { severity } = d.spec.issue as ShownIssue;
      if (severity === "info") return;
      const line = state.doc.lineAt(from).from;
      const had = by.get(line);
      if (!had || RANK[severity] > RANK[had]) by.set(line, severity);
    });
  }
  return by;
}

/** Line number colours: rebuilt when problems change, moved along by edits. */
const numbers = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    if (tr.effects.some((e) => e.is(setIssues))) {
      const marks = [...worst(tr.state)].map(([from, s]) => TONES[s].range(from));
      return RangeSet.of(marks, true);
    }
    return tr.docChanged ? set.map(tr.changes) : set;
  },
});

/** Longer messages are cut; the hover card has the whole text. */
const NOTE_MAX = 100;

class Note extends WidgetType {
  constructor(
    readonly text: string,
    readonly severity: Severity,
  ) {
    super();
  }
  override eq(o: Note) {
    return o.text === this.text && o.severity === this.severity;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = `cm-issue-note ${this.severity}`;
    el.setAttribute("aria-hidden", "true");
    el.textContent = this.text;
    return el;
  }
  override ignoreEvent() {
    return false;
  }
}

/** The worst problem of the cursor's line, as a note after its text. */
function noteAt(state: EditorState): DecorationSet {
  const sets = state.field(field);
  // Only once the check is done: nothing to draw or lay out while typing.
  if (sets.fresh !== "current") return Decoration.none;
  const line = state.doc.lineAt(state.selection.main.head);
  let best: ShownIssue | null = null;
  for (const set of [sets.server, sets.syntax, sets.build]) {
    set.between(line.from, line.to, (from, _to, d) => {
      const i = d.spec.issue as ShownIssue;
      if (from < line.from || i.severity === "info") return;
      if (!best || RANK[i.severity] > RANK[best.severity]) best = i;
    });
  }
  const found = best as ShownIssue | null;
  if (!found) return Decoration.none;
  const text = found.message.split("\n")[0] ?? "";
  const widget = new Note(
    text.length > NOTE_MAX ? `${text.slice(0, NOTE_MAX)}…` : text,
    found.severity,
  );
  return Decoration.set(Decoration.widget({ widget, side: 1 }).range(line.to));
}

const note = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    if (tr.docChanged || tr.selection || tr.effects.some((e) => e.is(setIssues) || e.is(setFresh)))
      return noteAt(tr.state);
    return deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** The first problem starting on a line, for a click on its number. */
export function issueOnLine(state: EditorState, from: number, to: number): number | null {
  let at: number | null = null;
  const sets = state.field(field);
  for (const set of ORIGINS.map((o) => sets[o])) {
    set.between(from, to, (f) => {
      if (f >= from && (at === null || f < at)) at = f;
    });
  }
  return at;
}

/** Ticks at the right edge for the whole file; a click goes to the problem. */
const overview = ViewPlugin.fromClass(
  class {
    dom = document.createElement("div");
    constructor(readonly view: EditorView) {
      this.dom.className = "cm-issue-overview";
      this.dom.setAttribute("aria-hidden", "true");
      this.dom.addEventListener("mousedown", (e) => {
        const at = Number((e.target as HTMLElement).dataset.at ?? Number.NaN);
        if (!Number.isFinite(at)) return;
        e.preventDefault();
        view.dispatch({
          selection: { anchor: Math.min(at, view.state.doc.length) },
          effects: EditorView.scrollIntoView(Math.min(at, view.state.doc.length), { y: "center" }),
        });
        view.focus();
      });
      view.dom.appendChild(this.dom);
      this.draw();
    }
    update(u: ViewUpdate) {
      if (u.geometryChanged || u.transactions.some((t) => t.effects.some((e) => e.is(setIssues))))
        this.draw();
    }
    draw() {
      this.view.requestMeasure({
        key: this,
        read: (v) => {
          const total = Math.max(v.contentHeight, v.scrollDOM.clientHeight);
          const height = v.scrollDOM.clientHeight;
          // One tick per 3 px row, so a file full of problems stays cheap.
          const rows = new Map<number, { at: number; severity: Severity }>();
          for (const [at, severity] of worst(v.state)) {
            const y = Math.round((v.lineBlockAt(at).top / total) * height);
            const row = y - (y % 3);
            const had = rows.get(row);
            if (!had || RANK[severity] > RANK[had.severity]) rows.set(row, { at, severity });
          }
          return rows;
        },
        write: (rows) => {
          this.dom.replaceChildren(
            ...[...rows].map(([y, t]) => {
              const el = document.createElement("span");
              el.className = `cm-issue-tick ${t.severity}`;
              el.style.top = `${y}px`;
              el.dataset.at = String(t.at);
              return el;
            }),
          );
        },
      });
    }
    destroy() {
      this.dom.remove();
    }
  },
);

export const issueMarks: Extension = [
  field,
  numbers,
  lineNumberMarkers.from(numbers),
  note,
  overview,
];
