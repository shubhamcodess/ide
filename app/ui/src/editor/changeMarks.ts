/**
 * What changed since the last commit, beside the line numbers (IntelliJ, VS
 * Code): a slim bar on added and changed lines, a notch where lines are gone,
 * in the tones of every difference (docs/ui.md §9b). A click shows the old
 * text and can put it back. The comparison runs after typing stops; until then
 * the marks move with the edits, so a keystroke pays nothing for it.
 */
import type { Chunk } from "@codemirror/merge";
import {
  type EditorState,
  type Extension,
  Prec,
  RangeSet,
  StateEffect,
  StateField,
  Text,
} from "@codemirror/state";
import {
  type EditorView,
  GutterMarker,
  gutter,
  keymap,
  showTooltip,
  type Tooltip,
} from "@codemirror/view";
import { render } from "solid-js/web";
import { reviewFor } from "../core/review";
import { call } from "../core/rpc";
import { ChangeCard } from "./ChangeCard";
import { compareWithHead, type HeadFile, headOf } from "./compare";
import { unix } from "./doc";

export type ChangeKind = "add" | "mod" | "del";
type Span = Pick<Chunk, "fromA" | "toA" | "endA" | "fromB" | "toB" | "endB">;

export const kindOf = (c: Span): ChangeKind =>
  c.fromA >= c.toA ? "add" : c.fromB >= c.toB ? "del" : "mod";

/** The lines a change covers, 1-based; a deletion is the line that now follows it (or the last). */
export function linesOf(doc: Text, c: Span): { from: number; to: number } {
  const from = doc.lineAt(Math.min(c.fromB, doc.length)).number;
  return { from, to: c.toB > c.fromB ? doc.lineAt(Math.min(c.endB, doc.length)).number : from };
}

/** The edit that puts one change back to how `old` has it, whole lines at a time. */
export function revertEdit(old: Text, doc: Text, c: Span) {
  const before = old.sliceString(c.fromA, c.endA);
  const kind = kindOf(c);
  if (kind === "mod") return { from: c.fromB, to: Math.min(c.endB, doc.length), insert: before };
  if (kind === "del")
    return c.fromB <= doc.length
      ? { from: c.fromB, to: c.fromB, insert: `${before}\n` }
      : { from: doc.length, to: doc.length, insert: `\n${before}` };
  // Added lines go with their line break: the one after, or at the end the one before.
  return c.toB <= doc.length
    ? { from: c.fromB, to: c.toB, insert: "" }
    : { from: Math.max(0, c.fromB - 1), to: doc.length, insert: "" };
}

class Mark extends GutterMarker {
  constructor(readonly kind: ChangeKind | "end") {
    super();
  }
  override eq(o: Mark) {
    return o.kind === this.kind;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = `cm-change ${this.kind}`;
    return el;
  }
}
const MARK = {
  add: new Mark("add"),
  mod: new Mark("mod"),
  del: new Mark("del"),
  end: new Mark("end"),
};

const setMarks = StateEffect.define<RangeSet<GutterMarker>>();
const marks = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) if (e.is(setMarks)) return e.value;
    return tr.docChanged ? set.map(tr.changes) : set;
  },
});

const setCard = StateEffect.define<Tooltip | null>();
const card = StateField.define<Tooltip | null>({
  create: () => null,
  update(tip, tr) {
    for (const e of tr.effects) if (e.is(setCard)) return e.value;
    return tr.docChanged || tr.selection ? null : tip;
  },
  provide: (f) => showTooltip.from(f),
});

/** Typing pauses this long before the text is compared again. */
const PAUSE_MS = 300;
/** Beyond this a comparison is not worth its time. */
const MAX_CHARS = 2_000_000;

export class ChangeMarks {
  readonly extension: Extension;
  private view: EditorView | null = null;
  /** The text at the last commit; null when git does not know the file. */
  private head: Text | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private asked = 0;

  constructor(
    private readonly root: string,
    private readonly path: string,
  ) {
    this.extension = [
      marks,
      card,
      gutter({
        class: "cm-change-gutter",
        markers: (v) => v.state.field(marks),
        domEventHandlers: {
          mousedown: (view, line) => {
            const at = view.state.doc.lineAt(line.from).number;
            const open = view.state.field(card);
            void this.show(view, at, open?.pos ?? -1);
            return true;
          },
        },
      }),
      Prec.highest(
        keymap.of([
          {
            key: "Escape",
            run: (v) => {
              if (!v.state.field(card)) return false;
              v.dispatch({ effects: setCard.of(null) });
              return true;
            },
          },
        ]),
      ),
    ];
  }

  attach(view: EditorView) {
    this.view = view;
    void this.reload();
  }

  /** Reads the last commit's text again (a commit, a checkout, coming back to the window). */
  async reload() {
    const mine = ++this.asked;
    // Not in a repository, or git is not there: no marks.
    const review = await reviewFor(this.root);
    const touched = review?.files.find((f) => f.path === this.path);
    // In a review, what the pull request changed, from where it left its base.
    const file = await (touched
      ? call<HeadFile>("git.file", {
          root: this.root,
          path: touched.old_path ?? this.path,
          rev: review?.from,
        }).then((f) => ({ ...f, text: f.text == null ? null : unix(f.text) }))
      : headOf(`${this.root.replace(/[\\/]+$/, "")}/${this.path}`)
    ).catch(() => null);
    if (mine !== this.asked || !this.view) return;
    this.head =
      file?.exists && file.text !== null
        ? Text.of(file.text.split(/\r?\n/))
        : // A file the pull request adds: every line of it is new.
          touched?.status === "added"
          ? Text.empty
          : null;
    await this.compare();
  }

  /** The text changed: compare once typing pauses. */
  changed() {
    if (!this.head) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.compare(), PAUSE_MS);
  }

  destroy() {
    clearTimeout(this.timer);
    this.view = null;
  }

  private async chunks(state: EditorState): Promise<readonly Chunk[]> {
    const old = this.head;
    if (!old || old.eq(state.doc) || old.length + state.doc.length > MAX_CHARS) return [];
    const { Chunk } = await import("@codemirror/merge");
    return Chunk.build(old, state.doc, { scanLimit: 1000, timeout: 50 });
  }

  private async compare() {
    const view = this.view;
    if (!view) return;
    const doc = view.state.doc;
    const found = await this.chunks(view.state);
    // Edited meanwhile: the pause after that edit compares again.
    if (view !== this.view || view.state.doc !== doc) return;
    if (!found.length && view.state.field(marks).size === 0) return;
    const by = new Map<number, Mark>();
    for (const c of found) {
      const kind = kindOf(c);
      const { from, to } = linesOf(doc, c);
      if (kind === "del") {
        const mark = c.fromB > doc.length ? MARK.end : MARK.del;
        if (!by.has(from)) by.set(from, mark);
      } else for (let n = from; n <= to; n++) by.set(n, MARK[kind]);
    }
    const set = [...by].sort(([a], [b]) => a - b).map(([n, m]) => m.range(doc.line(n).from));
    view.dispatch({ effects: setMarks.of(RangeSet.of(set)) });
  }

  /** The card for the change on a line; a second click on the same change closes it. */
  private async show(view: EditorView, line: number, openAt: number) {
    const doc = view.state.doc;
    const old = this.head;
    const found = await this.chunks(view.state);
    if (!old || view.state.doc !== doc) return;
    const c = found.find((x) => {
      const { from, to } = linesOf(doc, x);
      return from <= line && line <= to;
    });
    const pos = c ? doc.line(linesOf(doc, c).from).from : -1;
    if (!c || pos === openAt) {
      view.dispatch({ effects: setCard.of(null) });
      return;
    }
    const close = () => view.dispatch({ effects: setCard.of(null) });
    const { from, to } = linesOf(doc, c);
    const tip: Tooltip = {
      pos,
      above: true,
      create: () => {
        const dom = document.createElement("div");
        dom.className = "hover-card change-card";
        const dispose = render(
          () =>
            ChangeCard({
              kind: kindOf(c),
              lines: to - from + 1,
              before: old.sliceString(c.fromA, c.endA),
              path: this.path,
              onRevert: () => {
                view.dispatch({
                  changes: revertEdit(old, doc, c),
                  effects: setCard.of(null),
                  userEvent: "input.revert",
                });
                view.focus();
              },
              onCompare: () => {
                close();
                compareWithHead(this.root, this.path);
              },
            }),
          dom,
        );
        return { dom, destroy: dispose };
      },
    };
    view.dispatch({ effects: setCard.of(tip) });
    view.focus();
  }
}
