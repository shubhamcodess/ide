/**
 * Arrows beside the line numbers (IntelliJ): down from what is implemented,
 * extended or overridden, up from what overrides or implements. A click goes
 * there when there is one place, else lists them by class. The Java server
 * says which lines have one (`lsp.inheritance`), after it has checked the text.
 */
import {
  type EditorState,
  type Extension,
  RangeSet,
  StateEffect,
  StateField,
} from "@codemirror/state";
import { type EditorView, GutterMarker, gutter } from "@codemirror/view";
import { call } from "../core/rpc";
import { iconElement } from "../kit/icons";
import type { OutlineItem } from "./doc";
import type { LspFile } from "./lsp";
import { type Direction, openRelatives } from "./navigate";
import { outlineField } from "./sticky";

export interface Mark {
  name: string;
  kind: string;
  /** 0-based, UTF-16. */
  line: number;
  character: number;
  /** How many places are below. */
  down: number;
  /** What is above, by full name. */
  up: (string | null)[];
}

const setMarks = StateEffect.define<Mark[]>();

/** What the arrow says when the pointer rests on it. */
export function arrowTitle(m: Mark): string {
  const type = m.kind !== "method";
  const out: string[] = [];
  if (m.up.length) {
    const names = m.up.map((n) =>
      n
        ? n
            .split(".")
            .slice(type ? -1 : -2)
            .join(".")
        : "a parent",
    );
    out.push(`${type ? "Extends or implements" : "Overrides"} ${names.join(", ")}`);
  }
  if (m.down) {
    const by =
      m.kind === "interface" ? "Implemented" : type ? "Extended" : "Implemented or overridden";
    out.push(`${by} in ${m.down} ${m.down === 1 ? "place" : "places"}`);
  }
  return out.join("\n");
}

class Arrow extends GutterMarker {
  constructor(readonly mark: Mark) {
    super();
  }
  private get title() {
    return arrowTitle(this.mark);
  }
  override eq(o: Arrow) {
    return o.title === this.title && o.mark.name === this.mark.name;
  }
  override toDOM() {
    const { up, down } = this.mark;
    const el = document.createElement("span");
    el.className = `cm-inherit ${down ? "down" : "up"}`;
    el.title = this.title;
    el.setAttribute("aria-label", this.title);
    el.append(
      iconElement(up.length && down ? "inheritBoth" : down ? "inheritDown" : "inheritUp", 14),
    );
    return el;
  }
}

const field = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) {
      if (!e.is(setMarks)) continue;
      const { doc } = tr.state;
      const lines = new Set<number>();
      return RangeSet.of(
        e.value
          .filter((m) => m.line < doc.lines && !lines.has(m.line) && lines.add(m.line))
          .map((m) => new Arrow(m).range(doc.line(m.line + 1).from)),
        true,
      );
    }
    return tr.docChanged ? set.map(tr.changes) : set;
  },
});

/** Where the name is on its line now; it may have moved since the server looked. */
export function columnOf(text: string, m: Pick<Mark, "name" | "character">): number {
  const is = (at: number) =>
    text.startsWith(m.name, at) &&
    !/[\w$]/.test(text[at - 1] ?? "") &&
    !/[\w$]/.test(text[at + m.name.length] ?? "");
  if (is(m.character)) return m.character;
  for (let at = text.indexOf(m.name); at >= 0; at = text.indexOf(m.name, at + 1))
    if (is(at)) return at;
  return m.character;
}

export function inheritGutter(lsp: LspFile, activate: () => void): Extension {
  return [
    field,
    gutter({
      class: "cm-inherit-gutter",
      markers: (v) => v.state.field(field),
      domEventHandlers: {
        mousedown(view, line, event) {
          let hit: Mark | null = null;
          view.state.field(field).between(line.from, line.from, (_f, _t, m) => {
            if (m instanceof Arrow) hit = m.mark;
          });
          const m = hit as Mark | null;
          if (!m || (event as MouseEvent).button !== 0) return false;
          activate();
          const at = view.state.doc.lineAt(line.from);
          const from = event.target instanceof Element ? event.target.closest(".cm-inherit") : null;
          const box = from?.getBoundingClientRect();
          const mouse = event as MouseEvent;
          const ways: Direction[] = [];
          if (m.up.length) ways.push("up");
          if (m.down) ways.push("down");
          void openRelatives(
            lsp,
            {
              line: at.number - 1,
              col: columnOf(at.text, m),
              name: m.name,
              type: m.kind !== "method",
            },
            ways,
            { x: box?.left ?? mouse.clientX, y: (box?.bottom ?? mouse.clientY) + 4 },
          );
          return true;
        },
      },
    }),
  ];
}

/** Every declaration as written: only a change to one of them can change the arrows. */
function declarations(state: EditorState): string {
  const { doc } = state;
  const out: string[] = [];
  const visit = (items: OutlineItem[]) => {
    for (const i of items) {
      const line = i.range.start.line + 1;
      if (line <= doc.lines) {
        const from = doc.line(line).from;
        out.push(/^[^{;]*/.exec(doc.sliceString(from, from + 600))?.[0] ?? "");
      }
      if (i.children) visit(i.children);
    }
  };
  visit(state.field(outlineField));
  return out.join("\n");
}

/** Keeps the arrows of one editor up to date, asking only when they can have changed. */
export class Inheritance {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private seen: string | null = null;
  private asked = 0;
  constructor(
    private readonly view: EditorView,
    private readonly lsp: LspFile,
  ) {}

  /** The server has checked the text, or (`again`) other files may have changed. */
  refresh(again = false) {
    if (again) this.seen = null;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.read(), 300);
  }

  private async read() {
    if (!this.lsp.ready) return;
    const { state } = this.view;
    const now = declarations(state);
    if (now === this.seen) return;
    const mine = ++this.asked;
    try {
      const r = await call<{ marks: Mark[] }>("lsp.inheritance", { path: this.lsp.path }, 60_000);
      // Typed on meanwhile: the next check asks again.
      if (mine !== this.asked || !this.view.state.doc.eq(state.doc)) return;
      this.seen = now;
      this.view.dispatch({ effects: setMarks.of(r.marks) });
    } catch {
      // The arrows are a convenience; the next check asks again.
    }
  }

  destroy() {
    this.asked++;
    clearTimeout(this.timer);
  }
}
