/**
 * How often classes, methods and fields are used (IntelliJ's code vision): in
 * the authors' row above a declaration, else at the end of its line. Only
 * declarations in view are asked about, after the server has checked the text;
 * a click lists the usages. Known counts stay until new ones are there, so
 * nothing blinks.
 */
import {
  type EditorState,
  type Extension,
  Facet,
  type Range,
  StateEffect,
  StateField,
  type Text,
} from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";
import { call } from "../core/rpc";
import type { OutlineItem } from "./doc";
import { columnOf } from "./inherit";
import type { LspFile } from "./lsp";
import { findUsages } from "./navigate";
import { usageCounts } from "./state";
import { outlineField, setOutline } from "./sticky";

const TYPES = /^(class|interface|enum|record|annotation|object)$/;
const CALLED = /^(method|constructor|function)$/;
const VALUES = /^(field|property|constant|enum_member)$/;

export interface Declaration {
  /** Its names from the outside in, with a number for overloads. */
  key: string;
  item: OutlineItem;
}

/** Everything of a file that can be used, by a key that survives edits around it. */
export function declarations(items: OutlineItem[]): Declaration[] {
  const out: Declaration[] = [];
  const visit = (list: OutlineItem[], path: string) => {
    const seen = new Map<string, number>();
    for (const item of list) {
      const n = seen.get(item.name) ?? 0;
      seen.set(item.name, n + 1);
      const key = `${path}/${item.name}#${n}`;
      const kind = item.kind.toLowerCase();
      if (!item.generated && (TYPES.test(kind) || CALLED.test(kind) || VALUES.test(kind)))
        out.push({ key, item });
      if (item.children) visit(item.children, key);
    }
  };
  visit(items, "");
  return out;
}

/**
 * The words for a count. Nobody calling something with an annotation (a test,
 * an endpoint, an override) says little, as a framework or a parent does it;
 * then nothing is said.
 */
export function usageText(n: number | undefined, annotated: boolean): string {
  if (n === undefined || (n === 0 && annotated)) return "";
  return n === 0 ? "no usages" : n === 1 ? "1 usage" : `${n} usages`;
}

const setCounts = StateEffect.define<Map<string, number>>();
export const countsField = StateField.define<Map<string, number>>({
  create: () => new Map(),
  update(counts, tr) {
    for (const e of tr.effects) if (e.is(setCounts)) return e.value;
    return counts;
  },
});
export const countsTouched = (tr: { effects: readonly StateEffect<unknown>[] }) =>
  tr.effects.some((e) => e.is(setCounts));

/** Lists the usages of a declaration; missing where there is no language server. */
const openUses = Facet.define<(view: EditorView, key: string, at: DOMRect) => void>();
/** Whether the authors' rows are there to hold the counts of types and methods. */
export const inRows = Facet.define<boolean, boolean>({ combine: (v) => v.some(Boolean) });

const isAnnotated = (doc: Text, it: OutlineItem) => {
  const { start } = it.range;
  const to = it.selection.start;
  if (to.line >= doc.lines) return false;
  const from = doc.line(start.line + 1).from + start.col;
  return /@\w/.test(doc.sliceString(from, doc.line(to.line + 1).from + to.col));
};

/** What is said about one declaration now. */
export function usesOf(state: EditorState, d: Declaration): string {
  const counts = state.field(countsField, false);
  if (!counts?.size || !state.facet(openUses).length) return "";
  const main = d.item.name === "main" && d.item.kind.toLowerCase() === "method";
  return usageText(counts.get(d.key), main || isAnnotated(state.doc, d.item));
}

/** The words, ready to click. */
export function usesElement(view: EditorView, key: string, text: string, tag: "button" | "span") {
  const el: HTMLElement = document.createElement(tag);
  if (el instanceof HTMLButtonElement) {
    el.type = "button";
    el.tabIndex = -1;
  }
  el.title = "In this repository. Click to list them, those of other repositories too.";
  el.addEventListener("mousedown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    view.state.facet(openUses)[0]?.(view, key, el.getBoundingClientRect());
  });
  // Drawn by the style sheet at a line's end, so it is never part of the text there.
  if (tag === "span") el.dataset.text = text;
  else el.textContent = text;
  return el;
}

class AtEnd extends WidgetType {
  constructor(
    readonly key: string,
    readonly text: string,
  ) {
    super();
  }
  override eq(o: AtEnd) {
    return o.key === this.key && o.text === this.text;
  }
  override toDOM(view: EditorView) {
    const el = usesElement(view, this.key, this.text, "span");
    el.className = "cm-uses";
    return el;
  }
  override ignoreEvent() {
    return true;
  }
}

function atEnds(state: EditorState): DecorationSet {
  const { doc } = state;
  const rows = state.facet(inRows);
  const lines = new Map<number, Declaration | null>();
  for (const d of declarations(state.field(outlineField, false) ?? [])) {
    const line = d.item.selection.start.line + 1;
    if (line > doc.lines) continue;
    // Two on one line: a count could not say which it means.
    lines.set(line, lines.has(line) ? null : d);
  }
  const out: Range<Decoration>[] = [];
  for (const [line, d] of lines) {
    if (!d || (rows && !VALUES.test(d.item.kind.toLowerCase()))) continue;
    const text = usesOf(state, d);
    if (text)
      out.push(
        Decoration.widget({ widget: new AtEnd(d.key, text), side: 1 }).range(doc.line(line).to),
      );
  }
  return Decoration.set(out, true);
}

const endsField = StateField.define<DecorationSet>({
  create: atEnds,
  update(set, tr) {
    if (
      countsTouched(tr) ||
      tr.effects.some((e) => e.is(setOutline)) ||
      tr.startState.facet(inRows) !== tr.state.facet(inRows)
    )
      return atEnds(tr.state);
    return tr.docChanged ? set.map(tr.changes) : set;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** The count at the end of a line, for what comes after it. */
export function endText(state: EditorState, lineEnd: number): string {
  let text = "";
  state.field(endsField, false)?.between(lineEnd, lineEnd, (_f, _t, d) => {
    text = (d.spec.widget as AtEnd).text;
  });
  return text;
}

/** Counts of the last files, so going back to a tab shows them at once. */
const kept = new Map<string, Map<string, number>>();
const KEEP = 30;
/** Asked for in one call; between calls a newer question takes over. */
const CHUNK = 6;

export function usagesExtension(lsp: LspFile, activate: () => void): Extension {
  return [
    countsField.init(() => kept.get(lsp.path) ?? new Map()),
    endsField,
    openUses.of((view, key, at) => {
      const { doc } = view.state;
      const d = declarations(view.state.field(outlineField)).find((x) => x.key === key);
      if (!d) return;
      const { line, col } = d.item.selection.start;
      if (line >= doc.lines) return;
      const l = doc.line(line + 1);
      const here = columnOf(l.text, { name: d.item.name, character: col });
      view.dispatch({ selection: { anchor: Math.min(l.from + here, l.to) } });
      view.focus();
      activate();
      void findUsages({ x: at.left, y: at.bottom + 4 });
    }),
    EditorView.updateListener.of((u) => {
      if (u.viewportChanged) counters.get(u.view)?.scrolled();
    }),
  ];
}

const counters = new WeakMap<EditorView, UsageCounts>();

/** Keeps the counts of one editor up to date. */
export class UsageCounts {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private asked = 0;
  /** The text the server has checked, and what was counted on it. */
  private checked: Text | null = null;
  private done = new Set<string>();
  constructor(
    private readonly view: EditorView,
    private readonly lsp: LspFile,
  ) {
    counters.set(view, this);
  }

  /** The server has checked the text, or other files may have changed. */
  refresh() {
    this.checked = this.view.state.doc;
    this.done = new Set();
    this.soon(900);
  }

  scrolled() {
    if (this.checked) this.soon(250);
  }

  private soon(ms: number) {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.read(), ms);
  }

  private async read() {
    const mine = ++this.asked;
    const { view, lsp, checked, done } = this;
    if (!lsp.ready || !usageCounts() || !checked?.eq(view.state.doc)) return;
    const { doc } = view.state;
    const all = declarations(view.state.field(outlineField));
    const first = doc.lineAt(view.viewport.from).number - 1;
    const last = doc.lineAt(view.viewport.to).number - 1;
    const todo = all.filter(({ key, item }) => {
      const { line, col } = item.selection.start;
      if (done.has(key) || line < first || line > last) return false;
      // The structure may be a moment older than the text.
      const from = doc.line(line + 1).from + col;
      return doc.sliceString(from, from + item.name.length) === item.name;
    });
    for (let i = 0; i < todo.length; i += CHUNK) {
      const part = todo.slice(i, i + CHUNK);
      let counts: (number | null)[];
      try {
        const at = part.map(({ item }) => ({
          line: item.selection.start.line,
          character: item.selection.start.col,
        }));
        counts = (
          await call<{ counts: (number | null)[] }>("lsp.usages", { path: lsp.path, at }, 60_000)
        ).counts;
      } catch {
        // A convenience; the next check asks again.
        return;
      }
      // Typed on meanwhile, or checked anew: the next check asks again.
      if (done !== this.done || !checked.eq(this.view.state.doc)) return;
      const next = new Map(view.state.field(countsField));
      let changed = false;
      part.forEach(({ key }, k) => {
        const n = counts[k];
        if (n == null) return;
        done.add(key);
        changed ||= next.get(key) !== n;
        next.set(key, n);
      });
      if (changed) {
        kept.delete(lsp.path);
        kept.set(lsp.path, next);
        if (kept.size > KEEP) kept.delete(kept.keys().next().value ?? "");
        view.dispatch({ effects: setCounts.of(next) });
      }
      if (mine !== this.asked) return;
    }
  }

  destroy() {
    this.asked++;
    this.checked = null;
    this.done = new Set();
    clearTimeout(this.timer);
  }
}
