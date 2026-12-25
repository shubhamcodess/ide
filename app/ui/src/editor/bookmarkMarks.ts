/** Bookmarks of a file beside its lines: they stay with their line while one types. */
import { type Extension, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type EditorView, GutterMarker } from "@codemirror/view";
import {
  type Bookmark,
  bookmarks,
  dropBookmark,
  marksOf,
  moved,
  refind,
  said,
  setNote,
} from "../core/bookmarks";
import { openContextMenu } from "../core/menu";
import { openPicker } from "../core/palette";
import { iconElement } from "../kit/icons";
import { gutterIcons } from "./iconGutter";

class Mark extends GutterMarker {
  constructor(readonly b: Bookmark) {
    super();
  }
  override eq(o: Mark) {
    return o.b.key === this.b.key && o.b.note === this.b.note;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = "cm-bookmark";
    el.title = this.b.note ? `Bookmark: ${this.b.note}` : "Bookmark";
    if (this.b.key) el.textContent = this.b.key;
    else el.append(iconElement("bookmark", 13));
    return el;
  }
}

const set = StateEffect.define<RangeSet<Mark>>();
const field = StateField.define<RangeSet<Mark>>({
  create: () => RangeSet.empty,
  update(marks, tr) {
    for (const e of tr.effects) if (e.is(set)) return e.value;
    return tr.docChanged ? marks.map(tr.changes) : marks;
  },
});

/** Asks for a few words about a bookmark. */
export function askNote(b: Bookmark) {
  openPicker({
    title: b.note ? "Change the words of the bookmark" : "Describe the bookmark",
    placeholder: "A few words",
    initial: b.note,
    asTyped: true,
    items: (q) => [{ id: "note", label: q.trim() || "No words", run: () => setNote(b, q) }],
  });
}

const at = (v: EditorView, from: number): Bookmark | null => {
  let hit: Bookmark | null = null;
  v.state.field(field).between(from, from, (_f, _t, m) => {
    hit = { ...m.b, line: v.state.doc.lineAt(from).number };
  });
  return hit;
};
const menu = (v: EditorView, from: number, e: MouseEvent) => {
  const b = at(v, from);
  if (!b) return false;
  e.preventDefault();
  openContextMenu(e.clientX, e.clientY, [
    { label: b.note ? "Change the words…" : "Describe…", run: () => askNote(b) },
    { label: "Remove the bookmark", run: () => dropBookmark(b) },
    "-",
    { label: "All bookmarks", command: "ui.open.bookmarks" },
  ]);
  return true;
};

export const bookmarkMarks: Extension = [
  field,
  gutterIcons.of({
    icon: ".cm-bookmark",
    markers: (v) => v.state.field(field),
    mousedown: (v, l, e) => menu(v, l.from, e as MouseEvent),
    contextmenu: (v, l, e) => menu(v, l.from, e as MouseEvent),
  }),
];

const now = (v: EditorView, f: { root: string; path: string }): Bookmark[] => {
  const out: Bookmark[] = [];
  const { doc } = v.state;
  const it = v.state.field(field).iter();
  for (; it.value; it.next()) {
    const line = doc.lineAt(it.from);
    out.push({ ...it.value.b, ...f, line: line.number, text: said(line.text) });
  }
  return out;
};
const alike = (a: Bookmark[], b: Bookmark[]) =>
  a.length === b.length &&
  a.every((x, i) => x.line === b[i]?.line && x.key === b[i]?.key && x.note === b[i]?.note);

/** Editors that show theirs already; before that what they show says nothing. */
const ready = new WeakSet<EditorView>();

/** Shows the bookmarks as the list has them; called when it changed. */
export function syncBookmarks(v: EditorView, f: { root: string; path: string }, first = false) {
  if (first) ready.add(v);
  else if (!ready.has(v)) return;
  const { doc } = v.state;
  let list = marksOf(f).sort((a, b) => a.line - b.line);
  if (!first && alike(now(v, f), list)) return;
  if (first && list.length) {
    const lines = doc.toString().split("\n");
    list = list.map((b) => ({ ...b, line: refind(lines, b) })).sort((a, b) => a.line - b.line);
  }
  v.dispatch({
    effects: set.of(
      RangeSet.of(
        list.map((b) => new Mark(b).range(doc.line(Math.min(b.line, doc.lines)).from)),
        true,
      ),
    ),
  });
}
/** After typing: tells the list where they are now. */
export function followBookmarks(v: EditorView, f: { root: string; path: string }) {
  if (!ready.has(v)) return;
  if (!v.state.field(field).size && !bookmarks().length) return;
  const mine = now(v, f);
  const kept = marksOf(f).sort((a, b) => a.line - b.line);
  if (!alike(mine, kept) || mine.some((b, i) => b.text !== kept[i]?.text)) moved(f, mine);
}

/** A digit or letter for the bookmark on this line. */
export function askKey(run: (key: string) => void) {
  const taken = new Map(bookmarks().flatMap((b) => (b.key ? [[b.key, b] as const] : [])));
  openPicker({
    title: "Bookmark with a key",
    placeholder: "Type a digit or a letter",
    asTyped: true,
    items: (q) => {
      const typed = q.trim().toUpperCase();
      const all = [..."1234567890ABCDEFGHIJKLMNOPQRSTUVWXYZ"];
      return all
        .filter((k) => !typed || k === typed.at(-1))
        .map((k) => {
          const b = taken.get(k);
          return {
            id: k,
            label: k,
            description: b ? `${b.path.split("/").pop()}:${b.line}` : undefined,
            run: () => run(k),
          };
        });
    },
  });
}
