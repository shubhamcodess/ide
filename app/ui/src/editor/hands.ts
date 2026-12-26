/**
 * What the hands do without looking: several cursors, a column, a selection
 * that grows, and whole lines moved, doubled, joined or dropped. Each is a
 * command with a key in both keymaps; the keys themselves are not known here.
 */
import {
  addCursorAbove,
  addCursorBelow,
  copyLineDown,
  copyLineUp,
  cursorMatchingBracket,
  deleteLine,
  moveLineDown,
  moveLineUp,
  redo,
  selectAll,
  toggleBlockComment,
  toggleLineComment,
  undo,
} from "@codemirror/commands";
import { bracketMatching } from "@codemirror/language";
import {
  type ChangeSpec,
  type EditorSelection as Chosen,
  EditorSelection,
  EditorState,
  type SelectionRange,
  type StateCommand,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  crosshairCursor,
  EditorView,
  type KeyBinding,
  rectangularSelection,
} from "@codemirror/view";
import { preset } from "../core/keymap";
import type { OutlineItem, Pos, Range } from "./doc";

export type Hand =
  | "nextOccurrence"
  | "dropOccurrence"
  | "allOccurrences"
  | "cursorAbove"
  | "cursorBelow"
  | "grow"
  | "shrink"
  | "duplicate"
  | "duplicateUp"
  | "deleteLine"
  | "lineUp"
  | "lineDown"
  | "statementUp"
  | "statementDown"
  | "undo"
  | "redo"
  | "selectAll"
  | "joinLines"
  | "comment"
  | "blockComment"
  | "toggleCase"
  | "matchingBracket"
  | "surround"
  | "template";

/** What the steps need from the file around them. */
export interface HandsOn {
  around(ranges: Range[]): Promise<Range[][]>;
  outline(): OutlineItem[];
}

const at = (state: EditorState, p: Pos) => {
  const line = state.doc.line(Math.min(p.line + 1, state.doc.lines));
  return line.from + Math.min(p.col, line.length);
};
const posOf = (state: EditorState, o: number): Pos => {
  const line = state.doc.lineAt(o);
  return { line: line.number - 1, col: o - line.from };
};

// --- several cursors ----------------------------------------------------------

/**
 * Alt-drag marks a column; Alt+Shift+click (IntelliJ) or Alt+click (VS Code)
 * puts one more cursor.
 */
export const severalCursors = [
  EditorState.allowMultipleSelections.of(true),
  EditorView.clickAddsSelectionRange.of(
    (e) => e.altKey && (e.shiftKey || preset() === "vscode") && !e.metaKey && !e.ctrlKey,
  ),
  rectangularSelection(),
  crosshairCursor(),
  bracketMatching(),
];

/** The last one taken is let go, and the one before is the main one again. */
export const dropOccurrence: StateCommand = ({ state, dispatch }) => {
  const { ranges, main } = state.selection;
  if (ranges.length < 2) return false;
  const left = ranges.filter((r) => r !== main);
  // The one just before it in the text, else the last (the search wrapped around).
  const before = left.findLastIndex((r) => r.from < main.from);
  dispatch(
    state.update({
      selection: EditorSelection.create(left, before < 0 ? left.length - 1 : before),
      scrollIntoView: true,
      userEvent: "select",
    }),
  );
  return true;
};

// --- a selection that grows -----------------------------------------------------

const setSteps = StateEffect.define<readonly Chosen[]>();
/** Selections it grew from; any other change of text or selection forgets them. */
export const grownFrom = StateField.define<readonly Chosen[]>({
  create: () => [],
  update(was, tr) {
    for (const e of tr.effects) if (e.is(setSteps)) return e.value;
    return was.length && (tr.docChanged || tr.selection) ? [] : was;
  },
});

const PAIRS: Record<string, string> = {
  '"': '"',
  "'": "'",
  "`": "`",
  "(": ")",
  "[": "]",
  "{": "}",
  "<": ">",
};

/** The next step in a text without a grammar: the word, what a pair on the line holds, the line, the paragraph, all. */
export function plainStep(state: EditorState, r: { from: number; to: number }) {
  const bigger = (from: number, to: number) =>
    from <= r.from && to >= r.to && (from < r.from || to > r.to) ? { from, to } : null;
  const word =
    r.from === r.to || state.sliceDoc(r.from, r.to).match(/^\w+$/) ? state.wordAt(r.from) : null;
  const byWord = word && bigger(word.from, word.to);
  if (byWord) return byWord;
  const line = state.doc.lineAt(r.from);
  const last = state.doc.lineAt(r.to);
  if (line.number === last.number) {
    let best: { from: number; to: number } | null = null;
    for (let i = r.from - 1; i >= line.from && !best; i--) {
      const close = PAIRS[state.sliceDoc(i, i + 1)];
      if (!close) continue;
      const end = line.text.indexOf(close, r.to - line.from);
      if (end >= 0)
        best = bigger(i + 1, line.from + end) ?? bigger(i, line.from + end + close.length);
    }
    if (best) return best;
    const lead = /^\s*/.exec(line.text)?.[0].length ?? 0;
    const bare = bigger(line.from + lead, line.from + line.text.trimEnd().length);
    if (bare) return bare;
  }
  const whole = bigger(line.from, last.to);
  if (whole) return whole;
  let a = line;
  let b = last;
  while (a.number > 1 && state.doc.line(a.number - 1).text.trim()) a = state.doc.line(a.number - 1);
  while (b.number < state.doc.lines && state.doc.line(b.number + 1).text.trim())
    b = state.doc.line(b.number + 1);
  return bigger(a.from, b.to) ?? { from: 0, to: state.doc.length };
}

export async function grow(view: EditorView, on: HandsOn) {
  const state = view.state;
  const { ranges, mainIndex } = state.selection;
  const steps = await on
    .around(ranges.map((r) => ({ start: posOf(state, r.from), end: posOf(state, r.to) })))
    .catch(() => []);
  // Typed on or chosen anew meanwhile.
  if (view.state.doc !== state.doc || !view.state.selection.eq(state.selection)) return;
  const next = ranges.map((r, i) => {
    const s = steps[i]?.[0];
    const to = s ? { from: at(state, s.start), to: at(state, s.end) } : plainStep(state, r);
    return EditorSelection.range(to.from, to.to);
  });
  const selection = EditorSelection.create(next, mainIndex);
  if (selection.eq(state.selection)) return;
  view.dispatch({
    selection,
    effects: setSteps.of([...state.field(grownFrom), state.selection].slice(-100)),
    userEvent: "select",
  });
}

export const shrink: StateCommand = ({ state, dispatch }) => {
  const steps = state.field(grownFrom);
  const back = steps.at(-1);
  if (!back) return false;
  dispatch(
    state.update({
      selection: back,
      effects: setSteps.of(steps.slice(0, -1)),
      scrollIntoView: true,
      userEvent: "select",
    }),
  );
  return true;
};

// --- lines ------------------------------------------------------------------------

/** Without a selection the line is doubled; with one, only what is selected, right behind it. */
export const duplicate: StateCommand = (target) => {
  const { state, dispatch } = target;
  if (state.selection.ranges.every((r) => r.empty)) return copyLineDown(target);
  dispatch(
    state.update(
      state.changeByRange((r) => {
        const text = state.sliceDoc(r.from, r.to);
        if (!text) return { range: r };
        return {
          changes: { from: r.to, insert: text },
          range: EditorSelection.range(r.to, r.to + text.length),
        };
      }),
      { scrollIntoView: true, userEvent: "input.copyline" },
    ),
  );
  return true;
};

/** The next line comes to the end of this one, with one blank between where the code wants one. */
export const joinLines: StateCommand = ({ state, dispatch }) => {
  if (state.readOnly) return false;
  const changes: ChangeSpec[] = [];
  const done = new Set<number>();
  let caret = -1;
  for (const r of state.selection.ranges) {
    const first = state.doc.lineAt(r.from).number;
    let last = state.doc.lineAt(r.to).number;
    if (last === first) last++;
    for (let n = first; n < Math.min(last, state.doc.lines); n++) {
      if (done.has(n)) continue;
      done.add(n);
      const a = state.doc.line(n);
      const b = state.doc.line(n + 1);
      const end = a.text.trimEnd();
      // The marks of a comment that goes on, and the seam of a text in two pieces, go away.
      const comment = /^\s*(\/\/|\*(?!\/)|#)/.exec(end)?.[1];
      let next = b.text.trimStart();
      if (comment && next.startsWith(comment)) next = next.slice(comment.length).trimStart();
      let cut = end.length;
      let glue = !end.trim() || !next || /[([.]$/.test(end) || /^[)\].,;]/.test(next) ? "" : " ";
      const seam = /"\s*\+$/.exec(end);
      if (seam && next.startsWith('"') && !next.startsWith('"""')) {
        cut = seam.index;
        next = next.slice(1);
        glue = "";
      }
      const from = a.from + cut;
      if (caret < 0) caret = from + glue.length;
      changes.push({ from, to: b.to - next.length, insert: glue });
    }
  }
  if (!changes.length) return false;
  const one = state.selection.ranges.length === 1 && state.selection.main.empty;
  dispatch(
    state.update({
      changes,
      selection: one ? { anchor: caret } : undefined,
      scrollIntoView: true,
      userEvent: "input.join",
    }),
  );
  return true;
};

/** Upper case, or lower when it is upper already; without a selection, the word. */
export const toggleCase: StateCommand = ({ state, dispatch }) => {
  const ranges = state.selection.ranges.map((r) => (r.empty ? (state.wordAt(r.from) ?? r) : r));
  const text = ranges.map((r) => state.sliceDoc(r.from, r.to));
  const up = text.join("") !== text.join("").toUpperCase();
  const changes = ranges.flatMap((r, i) => {
    const now = up ? text[i]?.toUpperCase() : text[i]?.toLowerCase();
    // Some letters are longer in the other case; those stay.
    return r.empty || now === text[i] || now?.length !== r.to - r.from
      ? []
      : [{ from: r.from, to: r.to, insert: now }];
  });
  if (!changes.length) return false;
  dispatch(state.update({ changes, userEvent: "input" }));
  return true;
};

export interface Lines {
  first: number;
  last: number;
}
/** Comments and annotations right above belong to what they stand over. */
function withLead(state: EditorState, l: Lines): Lines {
  let first = l.first;
  while (first > 1 && /^\s*(\/\/|\/?\*|@\w)/.test(state.doc.line(first - 1).text)) first--;
  return { first, last: l.last };
}
/** The member whose first line, comment or annotation the cursor is on, and its neighbours. */
export function memberAt(state: EditorState, list: OutlineItem[], line: number) {
  const linesOf = (o: OutlineItem) =>
    withLead(state, { first: o.range.start.line + 1, last: o.range.end.line + 1 });
  // What a body declares, such as a method of an unnamed class, stands beside its method in the list.
  const real = (l: OutlineItem[]) => {
    let end = -1;
    return l.filter((o) => {
      if (o.generated || o.range.end.line <= end) return false;
      end = o.range.end.line;
      return true;
    });
  };
  const find = (items: OutlineItem[]): { own: Lines; above?: Lines; below?: Lines } | null => {
    const all = real(items).map(linesOf);
    for (const [i, l] of all.entries()) {
      if (line < l.first || line > l.last) continue;
      const head = real(items)[i]?.selection.start.line ?? 0;
      if (line <= head + 1) return { own: l, above: all[i - 1], below: all[i + 1] };
      return find(real(items)[i]?.children ?? []);
    }
    return null;
  };
  return find(list);
}

/** Two runs of whole lines change places; what lies between stays. */
function swap(view: EditorView, own: Lines, other: Lines) {
  const { state } = view;
  const { doc } = state;
  if (state.readOnly) return true;
  const [a, b] = own.first < other.first ? [own, other] : [other, own];
  // Two on one line, or one inside the other: no lines to exchange.
  if (b.first <= a.last) return false;
  const span = (l: Lines) => ({ from: doc.line(l.first).from, to: doc.line(l.last).to });
  const [x, y] = [span(a), span(b)];
  const gap = doc.sliceString(x.to, y.from);
  const down = own === a;
  const by = (down ? 1 : -1) * ((down ? y.to - y.from : x.to - x.from) + gap.length);
  const { anchor, head } = state.selection.main;
  // The neighbour is what goes to the other side, so that marks stay with their lines.
  view.dispatch({
    changes: down
      ? [
          { from: x.from, insert: doc.sliceString(y.from, y.to) + gap },
          { from: x.to, to: y.to },
        ]
      : [
          { from: x.from, to: y.from },
          { from: y.to, insert: gap + doc.sliceString(x.from, x.to) },
        ],
    selection: { anchor: anchor + by, head: head + by },
    scrollIntoView: true,
    userEvent: "move.line",
  });
  return true;
}

/** A method, field or class past its neighbour; a statement of several lines past the next line. */
export async function moveStatement(view: EditorView, on: HandsOn, down: boolean) {
  const { state } = view;
  const move = down ? moveLineDown : moveLineUp;
  const { main } = state.selection;
  const line = state.doc.lineAt(main.head);
  if (state.selection.ranges.length > 1 || !main.empty || !line.text.trim()) return move(view);
  const member = memberAt(state, on.outline(), line.number);
  if (member) {
    const other = down ? member.below : member.above;
    // The first and the last one stay in their class.
    return other ? swap(view, member.own, other) : true;
  }
  const own = await statementLines(state, on);
  if (view.state !== state) return true;
  if (own.first === own.last) return move(view);
  view.dispatch({ selection: { anchor: line.from, head: state.doc.line(own.last).to } });
  move(view);
  const now = view.state.selection.main;
  view.dispatch({
    selection: { anchor: now.from + (main.head - line.from) },
    scrollIntoView: true,
  });
  return true;
}
/** The lines of the statement that begins on the line of the cursor. */
export async function statementLines(state: EditorState, on: HandsOn): Promise<Lines> {
  const line = state.doc.lineAt(state.selection.main.head);
  const one = { first: line.number, last: line.number };
  if (!line.text.trim()) return one;
  const from = line.from + (/^\s*/.exec(line.text)?.[0].length ?? 0);
  const to = line.from + line.text.trimEnd().length;
  const [steps] = await on
    .around([{ start: posOf(state, from), end: posOf(state, to) }])
    .catch(() => []);
  const own = [
    { from, to },
    ...(steps ?? []).map((s) => ({ from: at(state, s.start), to: at(state, s.end) })),
  ].find((r) => {
    const last = state.doc.lineAt(r.to);
    // From the first word of this line to the end of a line, with nothing left open.
    return r.from === from && !last.text.slice(r.to - last.from).trim() && balanced(state, r);
  });
  return own ? { first: line.number, last: state.doc.lineAt(own.to).number } : one;
}
function balanced(state: EditorState, r: { from: number; to: number }) {
  let open = 0;
  for (const c of state.sliceDoc(r.from, r.to)) {
    if ("([{".includes(c)) open++;
    else if (")]}".includes(c)) open--;
  }
  return open === 0;
}

// --- pasting ------------------------------------------------------------------------

const CODE =
  /\.(java|kts?|groovy|gradle|scala|js|jsx|ts|tsx|css|scss|json|proto|sql|c|h|cpp|cs|go|rs|swift|dart|php)$/i;
/** Whether brackets decide how far a line stands in, in such a file. */
export const isBraced = (path: string) => CODE.test(path);

/** Lines as they stand at `want` columns, the first one behind what is there already. */
export function fitPaste(text: string, there: string, want: string): string {
  const lines = text.split("\n");
  if (lines.length < 2) return text;
  const lead = (l: string) => /^[\t ]*/.exec(l)?.[0] ?? "";
  const rest = lines.slice(1).filter((l) => l.trim());
  const first = lines[0] ?? "";
  // Copied from the middle of a line, its own indent is not known: that of the last line stands for it.
  const own = lead(first) || (rest.length ? lead(rest.at(-1) ?? "") : "");
  const least = [own, ...rest.map(lead)].reduce((a, b) => (b.length < a.length ? b : a));
  const base = first.trim() ? own : least;
  if (rest.some((l) => !lead(l).startsWith(base) && lead(l).length >= base.length)) return text;
  return lines
    .map((l, i) => {
      if (!l.trim()) return i === lines.length - 1 && l ? want : "";
      const more = lead(l).startsWith(base) ? lead(l).slice(base.length) : "";
      const at = i ? want + more : want.startsWith(there) ? want.slice(there.length) : "";
      return at + l.trimStart();
    })
    .join("\n");
}

const PLAIN: Partial<Record<Hand, StateCommand>> = {
  dropOccurrence,
  shrink,
  duplicate,
  duplicateUp: copyLineUp,
  deleteLine: deleteLine as StateCommand,
  lineUp: moveLineUp,
  lineDown: moveLineDown,
  undo,
  redo,
  selectAll,
  joinLines,
  comment: toggleLineComment,
  blockComment: toggleBlockComment,
  toggleCase,
  matchingBracket: cursorMatchingBracket,
};

/** The editor's own keys that are commands of the app now, or would take one of its keys. */
const OURS = new Set<unknown>([
  addCursorAbove,
  addCursorBelow,
  copyLineDown,
  copyLineUp,
  deleteLine,
  moveLineDown,
  moveLineUp,
  toggleBlockComment,
  toggleLineComment,
]);
export const notOurs = (k: KeyBinding) => !OURS.has(k.run);

/** Does it; the parts that are rarely wanted load with their first use. */
export async function handle(view: EditorView, hand: Hand, on: HandsOn): Promise<void> {
  if (hand === "grow") await grow(view, on);
  else if (hand === "cursorAbove") addCursorAbove(view);
  else if (hand === "cursorBelow") addCursorBelow(view);
  else if (hand === "statementUp" || hand === "statementDown")
    await moveStatement(view, on, hand === "statementDown");
  else if (hand === "nextOccurrence" || hand === "allOccurrences") {
    const m = await import("@codemirror/search");
    if (hand === "nextOccurrence") {
      const was = view.state.selection.ranges;
      m.selectNextOccurrence(view);
      const now = view.state.selection.ranges;
      // The new one is the main one: the next search and letting go start there.
      const fresh = now.findIndex((r) => !was.some((o) => o.from === r.from));
      if (now.length > was.length && fresh >= 0)
        view.dispatch({ selection: EditorSelection.create(now, fresh) });
    }
    if (hand === "allOccurrences") {
      const { state } = view;
      const { main } = state.selection;
      const word = main.empty ? state.wordAt(main.head) : null;
      if (word) view.dispatch({ selection: word as SelectionRange });
      m.selectSelectionMatches(view);
    }
  } else PLAIN[hand]?.(view);
  view.focus();
}
