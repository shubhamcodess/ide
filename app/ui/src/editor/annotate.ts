/**
 * Annotate (U4): who last changed each line and when, beside the line numbers.
 * Asked for per file and remembered while the app runs; costs nothing until
 * then. A click shows the commit in the log.
 */
import {
  type ChangeDesc,
  ChangeSet,
  Compartment,
  type Extension,
  MapMode,
  type Range,
  RangeSet,
  StateEffect,
  StateField,
  type Text,
} from "@codemirror/state";
import { type EditorView, GutterMarker, gutter } from "@codemirror/view";
import { createSignal } from "solid-js";
import { ago } from "../core/estate";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { openLog } from "./branches";
import { headOf } from "./compare";

interface Blame {
  lines: { line: number; sha: string }[];
  commits: Record<string, { author: string; time: number; summary: string }>;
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
  constructor(
    readonly sha: string,
    readonly first: boolean,
    readonly who: string,
    readonly when: string,
    readonly title: string,
  ) {
    super();
  }
  override eq(o: Who) {
    return o.sha === this.sha && o.first === this.first;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = "cm-who";
    el.title = this.title;
    if (this.first) {
      const who = document.createElement("span");
      who.className = "cm-who-name";
      who.textContent = this.who;
      el.append(who, this.when);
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

export class Annotations {
  private readonly slot = new Compartment();
  readonly extension: Extension = this.slot.of([]);
  private view: EditorView | null = null;
  private asked = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** What git said, on the text it read. */
  private base: { saved: Text; notes: RangeSet<GutterMarker> } | null = null;

  constructor(
    private readonly file: string,
    /** The text on disk, which is what git reads. */
    private readonly saved: () => Text,
  ) {}

  attach(view: EditorView) {
    this.view = view;
  }

  /** Shows, refreshes or removes the notes, as the person asked for this file. */
  async sync() {
    const mine = ++this.asked;
    const view = this.view;
    if (!view) return;
    if (!isAnnotated(this.file)) {
      this.base = null;
      if (view.state.field(notes, false)) view.dispatch({ effects: this.slot.reconfigure([]) });
      return;
    }
    try {
      const { repo } = await headOf(this.file);
      if (!repo) throw new Error("This file is not in a Git repository.");
      const saved = this.saved();
      const b = await call<Blame>("git.blame", { ...repo }, 60_000);
      if (mine !== this.asked || view !== this.view) return;
      const marks = notesOf(b.lines)
        .filter((n) => n.line <= saved.lines)
        .map((n) => {
          const c = b.commits[n.sha];
          return new Who(
            n.sha,
            n.first,
            c?.author ?? "",
            ago(c?.time),
            `${c?.summary ?? ""}\n${c?.author ?? ""}, ${new Date((c?.time ?? 0) * 1000).toLocaleString()}`,
          ).range(saved.line(n.line).from);
        });
      this.base = { saved, notes: RangeSet.of(marks) };
      if (!view.state.field(notes, false))
        view.dispatch({
          effects: this.slot.reconfigure([
            notes,
            gutter({
              class: "cm-who-gutter",
              markers: (v) => v.state.field(notes),
              domEventHandlers: {
                mousedown: (v, line) => {
                  v.state.field(notes).between(line.from, line.from, (_f, _t, m) => {
                    if (m instanceof Who) openLog(repo.root, m.sha);
                    return false;
                  });
                  return true;
                },
              },
            }),
          ]),
        });
      await this.align();
    } catch (e) {
      if (mine !== this.asked) return;
      toggleAnnotate(this.file);
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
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
      const { Chunk } = await import("@codemirror/merge");
      if (view !== this.view || base !== this.base) return;
      if (view.state.doc !== now) return this.changed();
      const old = base.saved;
      const edits = Chunk.build(old, now, { scanLimit: 1000, timeout: 50 }).map((k) => ({
        from: Math.min(k.fromA, old.length),
        to: Math.min(k.toA, old.length),
        insert: now.slice(Math.min(k.fromB, now.length), Math.min(k.toB, now.length)),
      }));
      set = moveNotes(set, ChangeSet.of(edits, old.length), now);
    }
    if (view.state.field(notes, false)) view.dispatch({ effects: setNotes.of(set) });
  }

  destroy() {
    clearTimeout(this.timer);
    this.base = null;
    this.view = null;
  }
}
