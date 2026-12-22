/**
 * Sticky lines (IntelliJ's sticky lines, VS Code's sticky scroll): the
 * declarations that enclose the first visible line (class, nested class,
 * method) stay pinned at the top of the editor while scrolling, with their
 * line numbers; a click goes to the declaration. Built from the file's
 * outline (the same one the Structure view shows), so it needs no server.
 */
import { StateEffect, StateField } from "@codemirror/state";
import { EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { OutlineItem } from "./doc";

/** Hands the editor a fresh outline. */
export const setOutline = StateEffect.define<OutlineItem[]>();

/** The outline the editor holds now. */
export const outlineField = StateField.define<OutlineItem[]>({
  create: () => [],
  update: (v, tr) => {
    for (const e of tr.effects) if (e.is(setOutline)) return e.value;
    return v;
  },
});

/** Kinds that open a scope worth pinning (not fields, constants or packages). */
export const SCOPES =
  /^(class|interface|enum|record|annotation|method|constructor|function|module|namespace|struct|object|trait|impl|type|element)$/i;
const MAX_ROWS = 4;

/** Enclosing scopes of `line` (0-based) whose declaration line is above it, outermost first. */
export function enclosing(items: OutlineItem[], line: number): OutlineItem[] {
  for (const it of items) {
    const head = it.selection.start.line;
    if (head < line && line <= it.range.end.line && SCOPES.test(it.kind))
      return [it, ...enclosing(it.children ?? [], line)];
    if (it.range.start.line <= line && line <= it.range.end.line && it.children?.length) {
      const inner = enclosing(it.children, line);
      if (inner.length) return inner;
    }
  }
  return [];
}

/** Scopes containing `line` (0-based), its declaration line included, outermost first: the breadcrumbs. */
export function scopeChain(items: OutlineItem[], line: number): OutlineItem[] {
  for (const it of items) {
    if (it.range.start.line <= line && line <= it.range.end.line) {
      const inner = scopeChain(it.children ?? [], line);
      return SCOPES.test(it.kind) ? [it, ...inner] : inner;
    }
  }
  return [];
}

/** At most MAX_ROWS: the outermost scope and the innermost ones. */
function trim(chain: OutlineItem[]): OutlineItem[] {
  if (chain.length <= MAX_ROWS) return chain;
  return [chain[0] as OutlineItem, ...chain.slice(chain.length - (MAX_ROWS - 1))];
}

/** The rendered `.cm-line` of a line, if the editor has drawn it. */
function drawnLine(v: EditorView, n: number): HTMLElement | null {
  const line = v.state.doc.line(n);
  if (line.from < v.viewport.from || line.from > v.viewport.to) return null;
  try {
    const at = v.domAtPos(line.from).node;
    const el = (at instanceof HTMLElement ? at : at.parentElement)?.closest<HTMLElement>(
      ".cm-line",
    );
    return el && el.textContent === line.text ? el : null;
  } catch {
    return null;
  }
}

const plugin = ViewPlugin.fromClass(
  class {
    box: HTMLDivElement;
    shown = "";
    scrollLeft = 0;
    constructor(readonly view: EditorView) {
      this.box = document.createElement("div");
      this.box.className = "cm-sticky";
      this.box.setAttribute("aria-hidden", "true");
      view.dom.appendChild(this.box);
      this.onScroll = this.onScroll.bind(this);
      view.scrollDOM.addEventListener("scroll", this.onScroll, { passive: true });
      this.render();
    }
    onScroll() {
      const left = this.view.scrollDOM.scrollLeft;
      if (left !== this.scrollLeft && !this.view.lineWrapping) {
        this.scrollLeft = left;
        for (const el of this.box.querySelectorAll<HTMLElement>(".cm-sticky-code"))
          el.style.transform = `translateX(${-left}px)`;
      }
      this.render();
    }
    update(u: ViewUpdate) {
      if (
        u.docChanged ||
        u.geometryChanged ||
        u.startState.field(outlineField) !== u.state.field(outlineField)
      )
        this.render();
    }
    /** The first line under the pinned rows, given how many rows there are. */
    lineAt(rows: number): number {
      const v = this.view;
      const y = v.scrollDOM.scrollTop - v.documentPadding.top + rows * v.defaultLineHeight + 1;
      if (y <= 0) return 0;
      return v.state.doc.lineAt(v.lineBlockAtHeight(y).from).number - 1;
    }
    /** Layout is read and the rows written in CodeMirror's measure cycle. */
    render() {
      this.view.requestMeasure({
        key: this,
        read: (v) => {
          const outline = v.state.field(outlineField);
          // The chain depends on how many rows cover the text; settle it in a few steps.
          let chain: OutlineItem[] = [];
          for (let i = 0; i < 3; i++) {
            const next = trim(enclosing(outline, this.lineAt(chain.length)));
            if (next.length === chain.length && next.every((x, j) => x === chain[j])) break;
            chain = next;
          }
          // Numbers line up with the line-number column; the fold column follows.
          const all = v.dom.querySelector<HTMLElement>(".cm-gutters")?.offsetWidth ?? 0;
          const nums = v.dom.querySelector<HTMLElement>(".cm-lineNumbers")?.offsetWidth ?? all;
          return { chain, all, nums };
        },
        write: (m, v) => this.draw(v, m.chain, m.all, m.nums),
      });
    }
    draw(v: EditorView, chain: OutlineItem[], all: number, nums: number) {
      const lines = chain
        .map((c) => c.selection.start.line + 1)
        .filter((n) => n <= v.state.doc.lines);
      // With wrapping on, a pinned line is one row cut off with "…" where the code
      // wraps (as IntelliJ and VS Code); otherwise it follows sideways scrolling.
      const wrapped = v.lineWrapping;
      this.box.classList.toggle("wrapped", wrapped);
      // Redraw when the scopes, the gutter, wrapping or a pinned line's text changes.
      const key = `${lines.map((n) => `${n}:${v.state.doc.line(n).text}`).join("\n")}|${all}|${nums}|${wrapped}`;
      if (key === this.shown) return;
      this.shown = key;
      this.box.textContent = "";
      this.box.classList.toggle("on", chain.length > 0);
      // The editor's floating tools dock into the first pinned row while there is one.
      const host = v.dom.closest<HTMLElement>(".editor");
      host?.classList.toggle("has-sticky", chain.length > 0);
      host?.style.setProperty("--sticky-row-h", `${v.defaultLineHeight}px`);
      for (const it of chain) {
        const n = it.selection.start.line + 1;
        if (n > v.state.doc.lines) continue;
        const row = document.createElement("div");
        row.className = "cm-sticky-row";
        const num = document.createElement("span");
        num.className = "cm-sticky-num";
        num.style.width = `${nums}px`;
        num.style.marginRight = `${Math.max(0, all - nums)}px`;
        num.textContent = String(n);
        const clip = document.createElement("span");
        clip.className = "cm-sticky-clip";
        const code = document.createElement("span");
        code.className = "cm-sticky-code";
        // The editor's own coloured rendering of the line when it is drawn, else plain text.
        const drawn = drawnLine(v, n);
        if (drawn) code.append(...[...drawn.childNodes].map((c) => c.cloneNode(true)));
        else code.textContent = v.state.doc.line(n).text;
        if (!wrapped) code.style.transform = `translateX(${-this.scrollLeft}px)`;
        clip.appendChild(code);
        row.append(num, clip);
        row.addEventListener("mousedown", (e) => {
          e.preventDefault();
          const line = v.state.doc.line(n);
          const col = Math.min(it.selection.start.col, line.length);
          v.dispatch({
            selection: { anchor: line.from + col },
            effects: EditorView.scrollIntoView(line.from, { y: "start", yMargin: 4 }),
          });
          v.focus();
        });
        this.box.appendChild(row);
      }
    }
    destroy() {
      this.view.dom.closest<HTMLElement>(".editor")?.classList.remove("has-sticky");
      this.view.scrollDOM.removeEventListener("scroll", this.onScroll);
      this.box.remove();
    }
  },
);

/** The outline field (always present) and, when on, the pinned overlay. */
export const outlineState = outlineField;
export const stickyLines = plugin;
