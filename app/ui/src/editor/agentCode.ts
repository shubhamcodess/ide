/**
 * What agents did in this file, and talking to one beside the code (ADR-0095).
 * Lines an agent changed are tinted, with a bar over each block to keep it or
 * undo it. What the person types elsewhere is theirs: it goes into the text the
 * agent's changes are measured against, so it never counts as the agent's.
 */
import type { Chunk } from "@codemirror/merge";
import {
  ChangeSet,
  type Extension,
  type Range,
  RangeSet,
  StateEffect,
  StateField,
  Text,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  GutterMarker,
  gutterLineClass,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { createEffect, createRoot, createSignal, untrack } from "solid-js";
import { render } from "solid-js/web";
import { agentPrefs } from "../core/agentPrefs";
import {
  changesOf,
  folderHere,
  followed,
  inFile,
  keep,
  nameOf,
  openSession,
  readChanges,
  sessions,
  start,
  touching,
  undo,
  wantSteps,
  watching,
} from "../core/agents";
import { type At, lineOf, type Place, pathIn, type Session, titleOf } from "../core/agentText";
import { ws } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { AgentBar, AgentBox } from "./AgentBox";
import { kindOf, revertEdit } from "./changeMarks";
import { unix } from "./doc";
import { InlineBox } from "./inlineBox";
import { linesHere, quoted } from "./talkMarks";

type Merge = typeof import("@codemirror/merge");
const PAUSE = 150;
/** More blocks than this get one bar for the file. */
const MOST = 60;
const MAX_CHARS = 2_000_000;
const CONF = { scanLimit: 1000, timeout: 50 };

/** The cursor of an agent, and its name behind the line. */
class Name extends WidgetType {
  constructor(
    readonly chat: string,
    readonly name: string,
    readonly title: string,
    readonly does: string,
  ) {
    super();
  }
  override eq(o: Name) {
    return o.chat === this.chat && o.name === this.name && o.does === this.does;
  }
  toDOM() {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "cm-agent-name";
    b.textContent = this.does ? `${this.name} ${this.does}` : this.name;
    b.title = `Show the session: ${this.title}`;
    b.tabIndex = -1;
    b.onclick = () => openSession(this.chat);
    return b;
  }
  override ignoreEvent() {
    return true;
  }
}
class Caret extends WidgetType {
  override eq() {
    return true;
  }
  toDOM() {
    const c = document.createElement("span");
    c.className = "cm-agent-caret";
    c.setAttribute("aria-hidden", "true");
    return c;
  }
}
const CARET = new Caret();
const doing = (a: At) =>
  !a.live ? "" : a.tool === "read" ? "reads" : a.tool === "move" ? "moves it" : "edits";

/** One layer of marks: the agent's lines, or the boxes one talks in. */
type Layer = "lines" | "boxes" | "spots";
const setLayer = StateEffect.define<{ of: Layer; set: DecorationSet }>();
const layer = (of: Layer) =>
  StateField.define<DecorationSet>({
    create: () => Decoration.none,
    update(set, tr) {
      for (const e of tr.effects) if (e.is(setLayer) && e.value.of === of) return e.value.set;
      return tr.docChanged ? set.map(tr.changes) : set;
    },
    provide: (f) => EditorView.decorations.from(f),
  });
/** The numbers of an agent's lines have its colour. */
const setNumbers = StateEffect.define<RangeSet<GutterMarker>>();
const NUMBERS = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) if (e.is(setNumbers)) return e.value;
    return tr.docChanged ? set.map(tr.changes) : set;
  },
  provide: (f) => gutterLineClass.from(f),
});
const OF_AGENT = new (class extends GutterMarker {
  override elementClass = "cm-agent-num";
})();
const LINES = layer("lines");
const BOXES = layer("boxes");
const SPOTS = layer("spots");
const HERE = Decoration.line({ class: "cm-agent-at" });
const TINT = Decoration.line({ class: "cm-agent-line" });

/**
 * The same edit in the text before, for edits that lie wholly outside of the
 * agent's blocks; null when one touches a block.
 */
export function ownEdit(
  chunks: readonly Pick<Chunk, "fromA" | "toA" | "fromB" | "toB">[],
  base: Text,
  doc: Text,
  changes: ChangeSet,
): ChangeSet | null {
  const out: { from: number; to: number; insert: Text }[] = [];
  let ok = true;
  changes.iterChanges((from, to, _a, _b, insert) => {
    if (!ok) return;
    let shift = 0;
    for (const c of chunks) {
      if (c.toB <= from && !(c.fromB === c.toB && c.fromB === from)) shift = c.toB - c.toA;
      else if (c.fromB > to) break;
      else {
        ok = false;
        return;
      }
    }
    const [a, b] = [from - shift, to - shift];
    if (a < 0 || b > base.length || base.sliceString(a, b) !== doc.sliceString(from, to))
      ok = false;
    else out.push({ from: a, to: b, insert });
  });
  return ok ? ChangeSet.of(out, base.length) : null;
}

/** Where lines that were asked about are now: the same words, nearest to where they were. */
export function findQuote(doc: string, at: Pick<Place, "from" | "to" | "quote">): number {
  const lines = doc.split("\n");
  const want = at.quote.split("\n");
  const same = (i: number) => want.every((w, k) => (lines[i + k] ?? "").trim() === w.trim());
  let best = -1;
  if (at.quote.trim())
    for (let i = 0; i + want.length <= lines.length; i++)
      if (same(i) && (best < 0 || Math.abs(i - at.from + 1) < Math.abs(best - at.from + 1)))
        best = i;
  if (best >= 0) return best + want.length;
  // Changed since: the first of them that is still there, else the old place.
  const first = want.find((w) => w.trim().length > 6)?.trim();
  const i = first ? lines.findIndex((l) => l.trim() === first) : -1;
  return Math.min(lines.length, Math.max(1, i >= 0 ? i + want.length : at.to));
}

const raw = (x: Side) => {
  const t = x.base.toString();
  return x.crlf ? t.replace(/\n/g, "\r\n") : t;
};
/** Whether two sets of changed lines touch in the text as it is now. */
const meets = (a: Chunk, b: Chunk) => a.fromB === b.fromB || (a.fromB < b.toB && b.fromB < a.toB);

const SHUT = "agents.shut";
const shutOnes = (): string[] => {
  try {
    return JSON.parse(localStorage.getItem(SHUT) ?? "[]") as string[];
  } catch {
    return [];
  }
};
const [shut, setShut] = createSignal(shutOnes());
/** The box goes; the session stays in the list. */
export const shutBox = (id: string) => {
  const next = [...shut(), id].slice(-200);
  setShut(next);
  localStorage.setItem(SHUT, JSON.stringify(next));
};
const DAY = 86_400_000;

/** The text one session's changes are measured against. */
interface Side {
  by: Session;
  base: Text;
  chunks: readonly Chunk[];
  /** As the daemon has it. */
  told: string;
  /** The file did not exist before. */
  isNew: boolean;
  crlf: boolean;
  /** The person typed lines of their own since. */
  own: boolean;
}

/** A box in which nothing was sent yet. */
interface Fresh {
  key: string;
  at: Place;
  root: string;
}

export class AgentCode {
  readonly extension: Extension;
  private readonly file: string;
  private merge: Merge | null = null;
  /** Who changed the file, the one that began first at the front: its marks have all of it. */
  private sides: Side[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;
  private tellTimer: ReturnType<typeof setTimeout> | undefined;
  /** Who is at work in this file, and where each was scrolled to last. */
  private here: Session[] = [];
  private spotTimer: ReturnType<typeof setTimeout> | undefined;
  private went = "";
  private stop = () => {};
  private readonly fresh = createSignal<Fresh[]>([]);

  constructor(
    private readonly view: EditorView,
    private readonly at: { root: string; path: string },
    /** Saves, when the text was `was` and had been saved so. */
    private readonly save: (was: string) => Promise<void>,
  ) {
    this.file = `${at.root.replace(/[\\/]+$/, "")}/${at.path}`;
    this.extension = [
      LINES,
      NUMBERS,
      BOXES,
      SPOTS,
      EditorView.updateListener.of((u) => this.changed(u)),
    ];
  }

  start() {
    this.stop = createRoot((dispose) => {
      createEffect(() => {
        const who = agentPrefs().marks
          ? touching(this.file).sort((a, b) => a.created - b.created)
          : [];
        const all = who.flatMap((by) => {
          const f = changesOf(by.chat).find((c) => c.file === this.file);
          return !f || f.unreadable || f.after === null
            ? []
            : [{ by, before: f.before, after: f.after }];
        });
        void this.measure(all);
      });
      createEffect(() => {
        const all = agentPrefs().cursor || followed() ? inFile(this.file) : [];
        const shown = agentPrefs().cursor;
        const along = followed();
        // Read here, so that each step of theirs comes through.
        const here = all.map((s) => ({ ...s, spot: s.spot ? { ...s.spot } : null }));
        queueMicrotask(() => this.showSpots(here, shown, along));
      });
      createEffect(() => {
        const [fresh] = this.fresh;
        const mine = agentPrefs().talk ? this.asked() : [];
        const all = fresh();
        queueMicrotask(() => this.drawBoxes(mine, all));
      });
      return dispose;
    });
  }
  destroy() {
    clearTimeout(this.timer);
    clearTimeout(this.spotTimer);
    if (this.tellTimer) {
      clearTimeout(this.tellTimer);
      this.tell();
    }
    this.stop();
  }

  // --- where an agent is ----------------------------------------------------------

  private showSpots(here: Session[], shown: boolean, along: string) {
    clearTimeout(this.spotTimer);
    const { view } = this;
    if (!view.dom.isConnected) return;
    const before = view.state.field(SPOTS, false)?.size ?? 0;
    this.here = here;
    this.shown = shown;
    this.along = along;
    if (!here.length && !before) return;
    const { doc } = view.state;
    const out: Range<Decoration>[] = [];
    const effects: StateEffect<unknown>[] = [];
    let lines: string[] | undefined;
    for (const s of here) {
      const a = s.spot;
      if (!a) continue;
      if (a.text && !lines) {
        if (doc.length > MAX_CHARS) continue;
        lines = doc.toString().split("\n");
      }
      const n = a.text ? lineOf(lines ?? [], a) : Math.max(1, Math.min(a.line ?? 1, doc.lines));
      // Not written yet: it is looked for again when the text changes.
      if (!n) continue;
      const line = doc.line(n);
      if (shown) {
        const start = line.from + (/^\s*/.exec(line.text)?.[0].length ?? 0);
        const name = new Name(s.chat, nameOf(s.agent), titleOf(s), doing(a));
        if (a.text || a.line) out.push(HERE.range(line.from));
        out.push(
          Decoration.widget({ widget: CARET, side: -1 }).range(start),
          Decoration.widget({ widget: name, side: 2 }).range(line.to),
        );
      }
      const went = `${s.chat} ${a.at} ${n}`;
      if (along === s.chat && went !== this.went) {
        this.went = went;
        effects.push(EditorView.scrollIntoView(line.from, { y: "center" }));
      }
    }
    if (!out.length && !before && !effects.length) return;
    view.dispatch({
      effects: [setLayer.of({ of: "spots", set: Decoration.set(out, true) }), ...effects],
    });
  }
  private shown = false;
  private along = "";

  // --- the agent's lines ----------------------------------------------------------

  private async measure(all: { by: Session; before: string | null; after: string }[]) {
    if (all.length) this.merge ??= await import("@codemirror/merge");
    this.sides = all.map(({ by, before, after }) => {
      const text = unix(before ?? "");
      const was = this.sides.find((x) => x.by.chat === by.chat);
      // As this editor said it itself: what was typed since is in it already.
      if (was && was.told === text) return Object.assign(was, { by });
      return {
        by,
        base: Text.of(text.split("\n")),
        chunks: [],
        told: text,
        isNew: before === null,
        crlf: /\r\n/.test(before ?? after),
        own: false,
      };
    });
    this.compare();
  }
  private compare() {
    const doc = this.view.state.doc;
    for (const x of this.sides)
      x.chunks =
        !this.merge || x.base.length + doc.length > MAX_CHARS
          ? []
          : this.merge.Chunk.build(x.base, doc, CONF);
    this.draw();
  }
  private soon() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.draw(), PAUSE);
  }

  private changed(u: ViewUpdate) {
    if (u.docChanged && this.here.length) {
      clearTimeout(this.spotTimer);
      this.spotTimer = setTimeout(() => this.showSpots(this.here, this.shown, this.along), PAUSE);
    }
    if (!u.docChanged || !this.sides.length || !this.merge) return;
    const { Chunk } = this.merge;
    const { doc } = u.state;
    // Read from disk again: the agent wrote. Back by a button: what it did, less one block.
    if (u.transactions.some((t) => t.isUserEvent("reload"))) {
      clearTimeout(this.timer);
      this.timer = setTimeout(() => this.compare(), 0);
      return;
    }
    const back = u.transactions.some((t) => t.isUserEvent("input.revert.agent"));
    for (const x of this.sides) {
      const own = x.isNew || back ? null : ownEdit(x.chunks, x.base, u.startState.doc, u.changes);
      x.chunks = Chunk.updateB(x.chunks, x.base, doc, u.changes, CONF);
      if (!own) continue;
      x.base = own.apply(x.base);
      x.chunks = Chunk.updateA(x.chunks, x.base, doc, own, CONF);
      x.own = true;
      clearTimeout(this.tellTimer);
      this.tellTimer = setTimeout(() => this.tell(), 1500);
    }
    this.soon();
  }
  /** Tells the daemon what is the person's own, so it is not undone with the rest. */
  private tell() {
    this.tellTimer = undefined;
    for (const x of this.sides) {
      if (!x.own) continue;
      x.own = false;
      x.told = x.base.toString();
      if (x.chunks.length)
        void call("ai.chat.keep", {
          chat: x.by.chat,
          path: this.below(x.by),
          text: raw(x),
          own: true,
        }).catch(() => undefined);
    }
  }
  private below = (s: Session) => this.file.slice(s.root.length + 1);

  private draw() {
    clearTimeout(this.timer);
    const { view } = this;
    const doc = view.state.doc;
    const out: Range<Decoration>[] = [];
    const numbers: Range<GutterMarker>[] = [];
    const all = this.blocks();
    if (all.length) {
      const isNew = !!this.sides[0]?.isNew;
      const one = isNew || all.length > MOST;
      if (one)
        out.push(
          this.bar(0, "file", this.whose(), {
            says: isNew ? "New file" : `${all.length} changes`,
            old: "",
            keep: () => void this.keepAll(),
            undo: () => void this.undoAll(),
          }),
        );
      for (const [x, c] of all) {
        const kind = kindOf(c);
        const first = doc.lineAt(Math.min(c.fromB, doc.length)).number;
        const last = kind === "del" ? first - 1 : doc.lineAt(Math.min(c.endB, doc.length)).number;
        if (!one) {
          const old = x.base.sliceString(c.fromA, c.endA);
          const end = kind === "del" && c.fromB > doc.length;
          out.push(
            this.bar(
              end ? doc.length : doc.line(first).from,
              `${kind} ${first} ${old}`,
              this.whose(c),
              {
                says: "",
                old: kind === "add" ? "" : old,
                gone: kind === "del",
                keep: () => this.keepOne(x, c),
                undo: () => this.undoOne(x, c),
              },
              end ? 1 : -1,
            ),
          );
        }
        if (!isNew)
          for (let n = first; n <= last; n++) {
            out.push(TINT.range(doc.line(n).from));
            numbers.push(OF_AGENT.range(doc.line(n).from));
          }
      }
    }
    if (!out.length && !view.state.field(LINES, false)?.size) return;
    view.dispatch({
      effects: [
        setLayer.of({ of: "lines", set: Decoration.set(out, true) }),
        setNumbers.of(RangeSet.of(numbers, true)),
      ],
    });
  }
  /** Every block to look at once, from the session that began first and what only later ones did. */
  private blocks(): [Side, Chunk][] {
    const out: [Side, Chunk][] = [];
    for (const x of this.sides)
      for (const c of x.chunks) if (!out.some(([, o]) => meets(o, c))) out.push([x, c]);
    return out.sort(([, a], [, b]) => a.fromB - b.fromB);
  }
  /** The last session that changed these lines, or the file. */
  private whose(c?: Chunk): Session | undefined {
    return this.sides.findLast((x) => x.chunks.some((o) => !c || meets(o, c)))?.by;
  }
  private bar(
    pos: number,
    key: string,
    by: Session | undefined,
    what: { says: string; old: string; gone?: boolean; keep: () => void; undo: () => void },
    side = -1,
  ): Range<Decoration> {
    const name = by ? nameOf(by.agent) : "";
    const chat = by?.chat ?? "";
    return Decoration.widget({
      widget: new InlineBox(
        `${chat} ${name} ${key}`,
        this,
        (dom) => {
          dom.classList.add("agent-bar-box");
          return render(() => AgentBar({ name, chat, ...what }), dom);
        },
        26,
      ),
      block: true,
      side,
    }).range(pos);
  }
  /** The chunk as it is now: the text may have moved since the bar was drawn. */
  private now(x: Side, c: Chunk): Chunk | undefined {
    return x.chunks.includes(c)
      ? c
      : x.chunks.find((o) => o.fromA === c.fromA && o.endA === c.endA);
  }
  /** What is there now is the text before, in every session that changed these lines. */
  private keepOne(side: Side, was: Chunk) {
    const c = this.now(side, was);
    if (!c || !this.sides.includes(side)) return;
    const doc = this.view.state.doc;
    const done: Side[] = [];
    for (const x of this.sides) {
      const mine = x.chunks.filter((o) => meets(o, c));
      if (!mine.length) continue;
      // From the end, so the places before stay right.
      for (const o of mine.reverse()) {
        const edit = revertEdit(doc, x.base, {
          fromA: o.fromB,
          toA: o.toB,
          endA: o.endB,
          fromB: o.fromA,
          toB: o.toA,
          endB: o.endA,
        });
        x.base = ChangeSet.of(edit, x.base.length).apply(x.base);
      }
      x.told = x.base.toString();
      x.own = false;
      done.push(x);
    }
    this.compare();
    for (const x of done)
      void keep(x.by.chat, this.below(x.by), x.chunks.length ? raw(x) : undefined);
  }
  private undoOne(x: Side, was: Chunk) {
    const c = this.now(x, was);
    if (!c || !this.sides.includes(x)) return;
    const { view } = this;
    const text = view.state.doc.toString();
    view.dispatch({
      changes: revertEdit(x.base, view.state.doc, c),
      userEvent: "input.revert.agent",
    });
    this.compare();
    view.focus();
    const who = this.sides.map((o) => o.by.chat);
    void this.save(text).then(() => {
      for (const id of who) void readChanges(id);
    });
  }
  private async keepAll() {
    for (const x of [...this.sides]) await keep(x.by.chat, this.below(x.by));
  }
  /** The last one first: each finds what it left. */
  private async undoAll() {
    for (const x of [...this.sides].reverse()) await undo(x.by.chat, this.below(x.by));
  }
  next(): boolean {
    const { view } = this;
    const chunks = this.blocks().map(([, c]) => c);
    if (!chunks.length) return false;
    const head = view.state.selection.main.head;
    const c = chunks.find((x) => x.fromB > head) ?? chunks[0];
    const pos = Math.min(c?.fromB ?? 0, view.state.doc.length);
    view.dispatch({
      selection: { anchor: pos },
      effects: EditorView.scrollIntoView(pos, { y: "center" }),
    });
    view.focus();
    return true;
  }

  // --- talking beside the code ------------------------------------------------------

  /** Sessions about lines of this file that are not put away. */
  private asked(): Session[] {
    const now = Date.now();
    return sessions().filter(
      (s) =>
        s.at &&
        pathIn(s, s.at.path) === this.file &&
        !shut().includes(s.chat) &&
        (s.running || now - s.used < DAY),
    );
  }
  ask(): boolean {
    if (!agentPrefs().talk) return false;
    const { view } = this;
    const lines = linesHere(view, view.state.selection.main.head);
    const inside = folderHere();
    const root = this.file.startsWith(`${inside}/`) ? inside : (ws()?.root ?? this.at.root);
    if (!this.file.startsWith(`${root}/`)) return false;
    const [fresh, setFresh] = this.fresh;
    const key = `new ${lines.from} ${lines.to}`;
    if (!fresh().some((f) => f.key === key))
      setFresh([
        ...fresh(),
        {
          key,
          root,
          at: { path: this.file.slice(root.length + 1), ...lines, quote: quoted(view, lines) },
        },
      ]);
    return true;
  }
  private drop(key: string) {
    const [fresh, setFresh] = this.fresh;
    setFresh(fresh().filter((f) => f.key !== key));
    this.view.focus();
  }

  private drawBoxes(asked: Session[], fresh: Fresh[]) {
    const { view } = this;
    const text = view.state.doc.toString();
    const box = (line: number, key: string, props: () => Parameters<typeof AgentBox>[0]) =>
      Decoration.widget({
        widget: new InlineBox(key, this, (dom) => {
          const look = watching();
          const stop = render(() => AgentBox(props()), dom);
          return () => {
            stop();
            look();
          };
        }),
        block: true,
        side: 2,
      }).range(view.state.doc.line(Math.min(line, view.state.doc.lines)).to);
    const set = [
      ...asked.map((s) => {
        wantSteps(s.chat);
        const at = untrack(() => s.at) as Place;
        return box(findQuote(text, at), s.chat, () => ({
          chat: s.chat,
          shut: () => {
            shutBox(s.chat);
            view.focus();
          },
        }));
      }),
      ...fresh.map((f) =>
        box(f.at.to, f.key, () => ({
          root: f.root,
          lines: f.at,
          shut: () => this.drop(f.key),
          begin: async (words: string, agent?: string) => {
            const made = await start({ text: words, root: f.root, at: f.at, agent });
            if (made) this.drop(f.key);
            else notify({ kind: "info", text: "Nothing was sent." });
            return !!made;
          },
        })),
      ),
    ];
    if (!set.length && !view.state.field(BOXES, false)?.size) return;
    view.dispatch({ effects: setLayer.of({ of: "boxes", set: Decoration.set(set, true) }) });
  }
}
