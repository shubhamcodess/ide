/**
 * Code an agent suggests, shown grey ahead of the cursor until it is taken
 * (ADR-0111). Its own chunk: it comes with the first suggestion. Nothing is
 * asked while keys are going down, only after a pause or by a key.
 */
import { closeCompletion, completionStatus } from "@codemirror/autocomplete";
import { isolateHistory } from "@codemirror/commands";
import { type Extension, Prec, StateEffect, StateField, type Text } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  keymap,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { suggestPause, suggestSet } from "../core/agentPrefs";
import { NOBODY, writersFor } from "../core/commitAgent";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { setSuggested, withWork } from "./state";

/** Longer files are not sent on every pause. */
const MOST = 500_000;
/** After so many failures in a row nothing comes by itself, until it is asked for. */
const FAILS = 3;

export interface Said {
  text: string | null;
  /** So many characters behind the cursor are replaced. */
  behind?: number;
  item?: string | null;
  by?: string;
  model?: string | null;
  why?: "off" | "secret" | "nothing" | null;
  superseded?: boolean;
}
interface Ghost {
  pos: number;
  /** What is left of it. */
  text: string;
  said: Said;
  /** So much of it was taken already. */
  taken: number;
}
export type Step = "ask" | "all" | "word" | "line" | "next" | "previous";

/** The first word of what is left, with the space before it. */
export const wordOf = (t: string) =>
  /^\s*(?:[\p{L}\p{N}_$]+|[^\p{L}\p{N}_$\s]+)/u.exec(t)?.[0] ?? t;
/** The first line of what is left; a new line begins with its break. */
export const lineOf = (t: string) => /^\n*[^\n]*/.exec(t)?.[0] ?? t;
/** Only brackets and the like stand behind the cursor: there it may go on. */
export const mayGoOn = (behind: string) => /^[\s)\]};,'"`>]*$/.test(behind);

class Grey extends WidgetType {
  constructor(
    readonly text: string,
    readonly block: boolean,
  ) {
    super();
  }
  eq(o: Grey) {
    return o.text === this.text && o.block === this.block;
  }
  toDOM() {
    const el = document.createElement(this.block ? "div" : "span");
    el.className = "cm-ghost";
    el.setAttribute("aria-hidden", "true");
    el.textContent = this.text;
    return el;
  }
  get lineBreaks() {
    return 0;
  }
  ignoreEvent() {
    return false;
  }
}

const show = StateEffect.define<Ghost | null>();
const ghosts = StateField.define<Ghost | null>({
  create: () => null,
  update(was, tr) {
    for (const e of tr.effects) if (e.is(show)) return e.value;
    if (!was) return was;
    if (tr.docChanged) {
      // Typed just as it was suggested: it stays, shorter.
      let typed: string | null = null;
      let n = 0;
      tr.changes.iterChanges((from, to, _a, _b, ins: Text) => {
        n++;
        typed = from === was.pos && to === from ? ins.toString() : null;
      });
      const more = typed as string | null;
      if (n !== 1 || !more || !was.text.startsWith(more) || more === was.text) return null;
      return { ...was, pos: was.pos + more.length, text: was.text.slice(more.length) };
    }
    const at = tr.state.selection.main;
    return tr.selection && (!at.empty || at.head !== was.pos) ? null : was;
  },
  provide: (f) =>
    EditorView.decorations.compute([f], (state): DecorationSet => {
      const g = state.field(f);
      if (!g) return Decoration.none;
      const cut = g.text.indexOf("\n");
      const first = cut < 0 ? g.text : g.text.slice(0, cut);
      const rest = cut < 0 ? null : g.text.slice(cut + 1);
      const end = state.doc.lineAt(g.pos).to;
      const out = [];
      if (first)
        out.push(Decoration.widget({ widget: new Grey(first, false), side: 1 }).range(g.pos));
      if (rest !== null)
        out.push(
          Decoration.widget({ widget: new Grey(rest || " ", true), side: 2, block: true }).range(
            end,
          ),
        );
      return Decoration.set(out, true);
    }),
});

const look = EditorView.baseTheme({
  ".cm-ghost": { color: "var(--c-fg-3)", whiteSpace: "pre", fontStyle: "italic" },
  "div.cm-ghost": { padding: "0 2px 0 6px" },
});

export class Suggestions {
  readonly extension: Extension;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** The question that is waited for, and what was typed since. */
  private open: { at: number; typed: string } | null = null;
  /** Shown at this place, to step through. */
  private seen: Said[] = [];
  private fails = 0;
  /** The last piece is being taken: it is counted then, once. */
  private last = false;
  /** Whether it comes by itself in this file, for the settings it was asked with. */
  private itself: { set: unknown; is: Promise<boolean> } | null = null;

  constructor(
    private readonly view: EditorView,
    private readonly file: { root: string; path: string },
  ) {
    this.extension = [
      ghosts,
      look,
      EditorView.updateListener.of((u) => this.saw(u)),
      EditorView.domEventHandlers({
        focus: () => this.tell(),
        blur: () => setSuggested(false),
      }),
      Prec.highest(
        keymap.of([
          {
            key: "Escape",
            run: () => {
              if (!this.shown() || completionStatus(this.view.state)) return false;
              this.clear();
              return true;
            },
          },
        ]),
      ),
    ];
  }

  private shown = () => this.view.state.field(ghosts, false) ?? null;
  /** The keys of a suggestion mean it only while it is there; a list comes first. */
  private tell() {
    setSuggested(!!this.shown() && completionStatus(this.view.state) !== "active");
  }
  private clear() {
    if (this.shown()) this.view.dispatch({ effects: show.of(null) });
  }

  private saw(u: ViewUpdate) {
    const was = u.startState.field(ghosts, false);
    const now = u.state.field(ghosts, false);
    if (was && !now && !this.last) this.done(was);
    if (was || now) this.tell();
    if (!u.docChanged) {
      if (u.selectionSet) this.drop();
      return;
    }
    if (this.open) {
      const o = this.open;
      let n = 0;
      let more: string | null = null;
      u.changes.iterChanges((from, to, _a, _b, ins) => {
        n++;
        more = from === to && from === o.at + o.typed.length ? ins.toString() : null;
      });
      if (n === 1 && more !== null) o.typed += more;
      else this.drop();
    }
    if (now) return;
    clearTimeout(this.timer);
    if (!u.transactions.some((t) => t.isUserEvent("input") && !t.isUserEvent("input.paste")))
      return;
    if (this.fails >= FAILS || suggestSet().when === "key") return;
    this.timer = setTimeout(() => void this.pause(), suggestPause());
  }

  /** The keys rest: asked only where that is wished and something can follow. */
  private async pause() {
    if (!this.fits() || this.shown()) return;
    const at = this.view.state.selection.main.head;
    const line = this.view.state.doc.lineAt(at);
    if (!mayGoOn(line.text.slice(at - line.from))) return;
    const set = suggestSet();
    if (this.itself?.set !== set)
      this.itself = {
        set,
        is: this.who()
          .then((agent) =>
            agent
              ? call<{ here: { itself: boolean } | null }>("ai.suggest.state", {
                  path: this.file.path,
                  agent,
                })
              : { here: null },
          )
          .then(
            (s) => !!s.here?.itself,
            () => false,
          ),
      };
    if (!(await this.itself.is)) return;
    // The keys went on meanwhile: the next pause asks.
    if (this.view.state.selection.main.head === at) await this.ask(false);
  }

  /** The account that suggests here; nobody where agents are not used. */
  private async who(): Promise<string | undefined> {
    const set = suggestSet().agent;
    return set === NOBODY ? undefined : (await writersFor(this.file.root, set))[0]?.id;
  }

  private fits() {
    const s = this.view.state;
    return (
      !s.readOnly &&
      s.selection.ranges.length === 1 &&
      s.selection.main.empty &&
      s.doc.length <= MOST &&
      this.view.hasFocus
    );
  }

  /** Nobody waits for the answer any more. */
  private drop() {
    clearTimeout(this.timer);
    if (!this.open) return;
    this.open = null;
    void call("ai.suggest.stop", {}).catch(() => undefined);
  }

  private async ask(invoked: boolean, not: string[] = []) {
    const { state } = this.view;
    const at = state.selection.main.head;
    const line = state.doc.lineAt(at);
    const mine = { at, typed: "" };
    this.open = mine;
    const ask = (agent: string) => call<Said>("ai.suggest", { agent, ...question }, 130_000);
    const question = {
      root: this.file.root,
      path: this.file.path,
      text: state.doc.toString(),
      line: line.number - 1,
      character: at - line.from,
      invoked,
      not,
      tab_size: state.tabSize,
      insert_spaces: !/^\t/m.test(state.doc.sliceString(0, 20_000)),
    };
    const work = this.who().then((id): Said | Promise<Said> =>
      this.open !== mine
        ? { text: null, superseded: true }
        : id
          ? ask(id)
          : { text: null, why: "off" },
    );
    let said: Said | null;
    try {
      said = await (invoked ? withWork("Thinking of code…", work) : work);
    } catch (e) {
      if (this.open !== mine) return;
      this.open = null;
      this.fails++;
      if (invoked) notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
      return;
    }
    if (this.open !== mine) return;
    if (!said) return this.drop();
    this.open = null;
    this.fails = 0;
    if (said.superseded) return;
    if (!said.text) {
      if (invoked) notify({ kind: "info", text: NOTHING[said.why ?? "nothing"] });
      return;
    }
    if (!this.fits() || !said.text.startsWith(mine.typed) || said.text === mine.typed) return;
    if (this.view.state.selection.main.head !== at + mine.typed.length) return;
    this.seen = not.length ? [...this.seen, said] : [said];
    this.put(said, mine.typed.length);
  }

  private put(said: Said, from = 0) {
    const text = (said.text ?? "").slice(from);
    const pos = this.view.state.selection.main.head;
    this.view.dispatch({
      effects: [
        show.of({ pos, text, said, taken: 0 }),
        EditorView.announce.of(`Suggested: ${text}`),
      ],
    });
  }

  /** The daemon counts it, and Copilot hears how much of it was wanted. */
  private done(g: Ghost) {
    if (!g.taken) return;
    const { said } = g;
    const text = said.text ?? "";
    void call("ai.suggest.taken", {
      agent: said.by,
      model: said.model ?? undefined,
      path: this.file.path,
      lines: text.slice(0, g.taken).split("\n").length,
      item: said.item ?? undefined,
      length: g.taken < text.length ? g.taken : undefined,
    }).catch(() => undefined);
  }

  private take(piece: string) {
    const g = this.shown();
    if (!g) return;
    const all = piece === g.text;
    const pos = g.pos + piece.length;
    const line = this.view.state.doc.lineAt(g.pos).to;
    const left = { ...g, pos, text: g.text.slice(piece.length), taken: g.taken + piece.length };
    this.last = all;
    this.view.dispatch({
      changes: {
        from: g.pos,
        to: all ? Math.min(line, g.pos + (g.said.behind ?? 0)) : g.pos,
        insert: piece,
      },
      selection: { anchor: pos },
      effects: show.of(all ? null : left),
      annotations: isolateHistory.of("full"),
      userEvent: "input.complete",
      scrollIntoView: true,
    });
    this.last = false;
    if (all) this.done(left);
  }

  run(step: Step) {
    const g = this.shown();
    if (step === "ask" && !g) {
      closeCompletion(this.view);
      if (this.view.state.doc.length > MOST)
        return void notify({ kind: "info", text: "This file is too large for suggestions." });
      if (!this.fits())
        return void notify({ kind: "info", text: "Put one cursor in code you can change." });
      this.drop();
      this.fails = 0;
      return void this.ask(true);
    }
    if (!g) return;
    if (step === "all") return this.take(g.text);
    if (step === "word") return this.take(wordOf(g.text));
    if (step === "line") return this.take(lineOf(g.text));
    // Another one, only for the whole of it.
    if (g.text !== g.said.text) return;
    const i = this.seen.indexOf(g.said) + (step === "previous" ? -1 : 1);
    const other = this.seen[i];
    if (other) return this.put(other);
    if (i >= 0)
      void this.ask(
        true,
        this.seen.flatMap((s) => s.text ?? []),
      );
  }

  destroy() {
    this.drop();
    setSuggested(false);
  }
}

const NOTHING = {
  off: "No agent suggests code. Choose one in Settings, Agents.",
  secret: "This kind of file holds secrets; it is not sent to an agent.",
  nothing: "Nothing to suggest here.",
};
