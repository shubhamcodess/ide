/**
 * A Markdown file as a page that is written on (ADR-0068). The document of the
 * editor stays the text of the file: what is seen here is only drawn over it,
 * so undo, find, save and Git know nothing of this, and what is not understood
 * shows as the text it is. A mark shows while the cursor is at it.
 */
import {
  type ChangeSpec,
  EditorSelection,
  EditorState,
  type Extension,
  Prec,
  type Range,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  type Command,
  Decoration,
  type DecorationSet,
  EditorView,
  keymap,
  runScopeHandlers,
  showTooltip,
  type Tooltip,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { type MenuEntry, openContextMenu } from "../core/menu";
import {
  clean,
  copyButton,
  drawNodes,
  el,
  noteTitle,
  picture,
  safeUrl,
  type Ways,
} from "../kit/doc/draw";
import {
  attr,
  type Block,
  blocksOf,
  cellsOf,
  defsOf,
  type Note,
  nodesOf,
  type Node as Piece,
  type Refs,
  textOf,
} from "../kit/doc/read";
import { iconElement } from "../kit/icons";

interface Page {
  text: string;
  blocks: Block[];
  defs: Refs;
  /** The block the person is at; -1 before a first click and without focus. */
  at: number;
  /** The person has clicked or typed here. */
  touched: boolean;
  focused: boolean;
  deco: DecorationSet;
  /** What the cursor steps over. */
  atoms: DecorationSet;
  /** Marks before the text of a line: from the line's start to where one writes. */
  leads: Map<number, number>;
}

const setFocus = StateEffect.define<boolean>();
const HIDE = Decoration.replace({});
const cls = (c: string) => Decoration.line({ class: c });
const styled = (c: string, deep: number) =>
  Decoration.line({ class: c, attributes: deep ? { style: `--deep: ${deep}` } : {} });

/** The last block that starts at or before a place. */
function blockAt(list: Block[], at: number): number {
  let lo = 0;
  let hi = list.length - 1;
  let found = -1;
  while (lo <= hi) {
    const m = (lo + hi) >> 1;
    if ((list[m]?.from ?? 0) <= at) {
      found = m;
      lo = m + 1;
    } else hi = m - 1;
  }
  return found;
}

// ------------------------------------------------------------ what is drawn

class Lead extends WidgetType {
  constructor(
    readonly text: string,
    readonly done: boolean | undefined,
    readonly fixed: boolean,
  ) {
    super();
  }
  eq(o: Lead) {
    return o.text === this.text && o.done === this.done;
  }
  toDOM(view: EditorView) {
    if (this.done === undefined) return el("span", "pg-mark", this.text);
    const box = el(
      "span",
      this.done ? "doc-box on" : "doc-box",
      this.done ? iconElement("check", 11) : "",
    );
    box.setAttribute("role", "checkbox");
    box.setAttribute("aria-checked", String(this.done));
    box.addEventListener("mousedown", (e) => {
      e.preventDefault();
      if (this.fixed) return;
      const line = view.state.doc.lineAt(view.posAtDOM(box));
      const at = /^[\s>]*(?:[-*+]|\d+[.)])\s+\[/.exec(line.text)?.[0].length;
      if (at)
        view.dispatch({
          changes: { from: line.from + at, to: line.from + at + 1, insert: this.done ? " " : "x" },
          userEvent: "input.task",
        });
    });
    return el("span", "pg-mark", box);
  }
}

/** Something small in place of a piece of a line. */
class Bit extends WidgetType {
  constructor(
    readonly key: string,
    readonly make: () => HTMLElement,
  ) {
    super();
  }
  eq(o: Bit) {
    return o.key === this.key;
  }
  toDOM() {
    return this.make();
  }
}

/** HTML in place of its lines; a double click shows them. */
class Html extends WidgetType {
  constructor(
    readonly text: string,
    readonly center: boolean,
    readonly ways: Ways,
  ) {
    super();
  }
  eq(o: Html) {
    return o.text === this.text && o.center === this.center;
  }
  toDOM(view: EditorView) {
    const box = clean(this.text, this.ways);
    box.classList.add("pg-block");
    if (this.center) box.classList.add("center");
    if (!box.textContent?.trim() && !box.querySelector("img, hr, .doc-pic"))
      box.className = "pg-none";
    box.addEventListener("dblclick", (e) => {
      e.preventDefault();
      view.dispatch({ selection: { anchor: view.posAtDOM(box) + 1 }, userEvent: "select.pointer" });
      view.focus();
    });
    return box;
  }
}

const inCell = (raw: string) => raw.trim().replace(/\\\|/g, "|");
const forCell = (text: string) =>
  text
    .replace(/\s*\n\s*/g, " ")
    .trim()
    .replace(/\\?\|/g, "\\|");

/** A table whose cells are written in; every change goes to the text at once. */
class Table extends WidgetType {
  readonly rows: { from: number; cells: { from: number; to: number; text: string }[] }[];
  constructor(
    readonly text: string,
    /** Its lines, from its own start; the first is the head. */
    lines: { from: number; to: number }[],
    readonly align: NonNullable<Block["align"]>,
    readonly deep: number,
    readonly refs: Refs,
    readonly ways: Ways,
    readonly fixed: boolean,
  ) {
    super();
    this.rows = lines.map((l) => ({ from: l.from, cells: cellsOf(text.slice(l.from, l.to)) }));
  }
  eq(o: Table) {
    return o.text === this.text && o.deep === this.deep;
  }
  get estimatedHeight() {
    return this.rows.length * 31;
  }
  raw(r: number, c: number) {
    return inCell(this.rows[r]?.cells[c]?.text ?? "");
  }
  private fill(cell: HTMLElement, text: string) {
    cell.dataset.text = text;
    cell.replaceChildren(drawNodes(text, nodesOf(text, this.refs), this.ways));
  }
  updateDOM(dom: HTMLElement) {
    const rows = [...dom.querySelectorAll("tr")];
    if (!TABLES.has(dom) || rows.length !== this.rows.length) return false;
    if (rows[0]?.children.length !== this.align.length) return false;
    rows.forEach((row, r) => {
      [...row.children].forEach((cell, c) => {
        if (!(cell instanceof HTMLElement)) return;
        cell.style.textAlign = this.align[c] ?? "";
        const text = this.raw(r, c);
        // The one being written in is ahead of the text by a space at most.
        if (document.activeElement === cell) cell.dataset.text = text;
        else if (cell.dataset.text !== text) this.fill(cell, text);
      });
    });
    dom.style.setProperty("--deep", String(this.deep));
    TABLES.set(dom, this);
    return true;
  }
  toDOM(view: EditorView) {
    const box = el("div", "doc-table pg-block");
    TABLES.set(box, this);
    box.style.setProperty("--deep", String(this.deep));
    const table = el("table");
    this.rows.forEach((_, r) => {
      const row = el("tr");
      this.align.forEach((a, c) => {
        const cell = el(r ? "td" : "th");
        cell.style.textAlign = a;
        this.fill(cell, this.raw(r, c));
        if (!this.fixed) this.write(view, box, cell, r, c);
        row.append(cell);
      });
      table.append(row);
    });
    box.append(table);
    return box;
  }
  private write(view: EditorView, box: HTMLElement, cell: HTMLElement, r: number, c: number) {
    const now = () => TABLES.get(box) ?? this;
    cell.setAttribute("contenteditable", "plaintext-only");
    if (cell.contentEditable !== "plaintext-only") cell.contentEditable = "true";
    cell.spellcheck = false;
    cell.addEventListener("focus", () => {
      const text = cell.dataset.text ?? "";
      if (cell.textContent !== text || cell.childElementCount) {
        cell.textContent = text;
        toEnd(cell);
      }
    });
    cell.addEventListener("blur", () => now().fill(cell, cell.dataset.text ?? ""));
    cell.addEventListener("input", () => setCell(view, box, r, c, cell.textContent ?? ""));
    cell.addEventListener("keydown", (e) => {
      const at = view.posAtDOM(box);
      const to = (row: number, col: number) => {
        e.preventDefault();
        e.stopPropagation();
        // A row more made the table anew.
        const now = box.isConnected ? box : tableAt(view, at);
        const next = now?.querySelectorAll("tr")[row]?.children[col];
        if (!(next instanceof HTMLElement)) return;
        next.focus();
        toEnd(next);
      };
      const cols = now().align.length;
      const rows = now().rows.length;
      if (e.isComposing) return;
      if (e.key === "Tab") {
        const n = r * cols + c + (e.shiftKey ? -1 : 1);
        if (n >= rows * cols) addRow(view, box, rows - 1);
        if (n >= 0) to(Math.floor(n / cols), n % cols);
      } else if (e.key === "Enter") {
        if (r === rows - 1) addRow(view, box, r);
        to(r + 1, c);
      } else if (e.key === "ArrowDown" && r < rows - 1) to(r + 1, c);
      else if (e.key === "ArrowUp" && r) to(r - 1, c);
      else if (e.key === "Escape") {
        e.preventDefault();
        cell.blur();
        view.focus();
      } else if ((e.metaKey || e.ctrlKey) && !e.altKey && /^[szy]$/i.test(e.key)) {
        // Save and undo are the file's.
        if (runScopeHandlers(view, e, "editor")) {
          e.preventDefault();
          if (e.key !== "s") cell.textContent = cell.dataset.text ?? "";
        }
      }
    });
    cell.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      e.stopPropagation();
      openContextMenu(e.clientX, e.clientY, tableMenu(view, box, r, c));
    });
  }
}
function toEnd(cell: HTMLElement) {
  const s = getSelection();
  s?.selectAllChildren(cell);
  s?.collapseToEnd();
}
const tableAt = (view: EditorView, at: number) =>
  [...view.contentDOM.querySelectorAll<HTMLElement>(".doc-table")].find(
    (b) => TABLES.has(b) && view.posAtDOM(b) === at,
  );
/** The table each box shows now. */
const TABLES = new WeakMap<HTMLElement, Table>();

function setCell(view: EditorView, box: HTMLElement, r: number, c: number, text: string) {
  const t = TABLES.get(box);
  const row = t?.rows[r];
  if (!t || !row) return;
  const at = view.posAtDOM(box) + row.from;
  const cell = row.cells[c];
  const said = forCell(text);
  if (cell) {
    const a = /^\s*/.exec(cell.text)?.[0].length ?? 0;
    const inner = cell.text.trim();
    const from = at + cell.from + (inner ? a : Math.min(1, a));
    view.dispatch({
      changes: { from, to: from + inner.length, insert: said },
      userEvent: "input.type",
    });
    return;
  }
  // A short row gets the cells it lacks.
  const line = view.state.doc.lineAt(at);
  const lacking = "|".padStart(0) + " |".repeat(Math.max(0, c - row.cells.length));
  view.dispatch({
    changes: {
      from: line.to,
      insert: `${/\|\s*$/.test(line.text) ? "" : " |"}${lacking} ${said} |`,
    },
    userEvent: "input.type",
  });
}

/** The table written anew from its cells: rows and columns come and go. */
function rewrite(
  view: EditorView,
  box: HTMLElement,
  change: (rows: string[][], align: string[]) => void,
) {
  const t = TABLES.get(box);
  if (!t) return;
  const from = view.posAtDOM(box);
  const lead = /^[\s>]*/.exec(t.text)?.[0] ?? "";
  const rows = t.rows.map((_, r) => t.align.map((_, c) => forCell(t.raw(r, c))));
  const align: string[] = [...t.align];
  change(rows, align);
  const line = (cells: string[]) => `${lead}| ${cells.join(" | ")} |`;
  const rule = align.map((a) =>
    a === "center" ? ":---:" : a === "right" ? "---:" : a === "left" ? ":---" : "---",
  );
  view.dispatch({
    changes: {
      from,
      to: from + t.text.length,
      insert:
        rows.length && align.length
          ? [line(rows[0] ?? []), line(rule), ...rows.slice(1).map(line)].join("\n")
          : "",
    },
    userEvent: "input.table",
  });
}
const addRow = (view: EditorView, box: HTMLElement, after: number) => {
  const t = TABLES.get(box);
  const line = t?.rows[after];
  if (!t || !line) return;
  const base = view.posAtDOM(box);
  // Behind the rule when it is the head.
  let to = view.state.doc.lineAt(base + line.from);
  if (!after) to = view.state.doc.line(to.number + 1);
  const lead = /^[\s>]*/.exec(t.text)?.[0] ?? "";
  view.dispatch({
    changes: { from: to.to, insert: `\n${lead}|${"  |".repeat(t.align.length)}` },
    userEvent: "input.table",
  });
};
function tableMenu(view: EditorView, box: HTMLElement, r: number, c: number): MenuEntry[] {
  const t = TABLES.get(box);
  const edit = (f: (rows: string[][], align: string[]) => void) => () => rewrite(view, box, f);
  const column = (at: number) =>
    edit((rows, align) => {
      for (const row of rows) row.splice(at, 0, "");
      align.splice(at, 0, "");
    });
  const side = (label: string, to: string) => ({
    label,
    run: edit((_, align) => {
      align[c] = to;
    }),
  });
  return [
    { label: "Row above", disabled: !r, run: () => addRow(view, box, r - 1) },
    { label: "Row below", run: () => addRow(view, box, r) },
    { label: "Column before", run: column(c) },
    { label: "Column after", run: column(c + 1) },
    "-",
    side("Align left", "left"),
    side("Align centre", "center"),
    side("Align right", "right"),
    "-",
    { label: "Delete row", disabled: !r, run: edit((rows) => rows.splice(r, 1)) },
    {
      label: "Delete column",
      disabled: (t?.align.length ?? 0) < 2,
      run: edit((rows, align) => {
        for (const row of rows) row.splice(c, 1);
        align.splice(c, 1);
      }),
    },
    { label: "Delete table", danger: true, run: edit((rows) => rows.splice(0)) },
  ];
}

// ------------------------------------------------------- blocks of the page

const LANGS: Record<string, string> = {
  js: "JavaScript",
  javascript: "JavaScript",
  ts: "TypeScript",
  sh: "Shell",
  bash: "Shell",
  shell: "Shell",
  zsh: "Shell",
  yml: "YAML",
  yaml: "YAML",
  json: "JSON",
  xml: "XML",
  html: "HTML",
  css: "CSS",
  sql: "SQL",
  kt: "Kotlin",
};
const langName = (l: string) => LANGS[l.toLowerCase()] ?? l.replace(/^./, (c) => c.toUpperCase());
const HARD = /(?: {2,}|\\|<br\s*\/?>\s*)$/i;

function draw(state: EditorState, page: Omit<Page, "deco" | "atoms" | "leads">, ways: Ways) {
  const { doc } = state;
  const { text } = page;
  const out: Range<Decoration>[] = [];
  const atoms: Range<Decoration>[] = [];
  const leads = new Map<number, number>();
  const fixed = state.readOnly;
  const replace = (from: number, to: number, d: Decoration = HIDE) => {
    if (from >= to) return;
    out.push(d.range(from, to));
    atoms.push(d.range(from, to));
  };
  const head = page.at >= 0 ? doc.lineAt(state.selection.main.head).from : -1;
  let line = 1;
  let last: Block | undefined;
  /** Empty lines between two blocks, up to a place. */
  const between = (to: number) => {
    let first = true;
    for (; line <= doc.lines; line++) {
      const l = doc.line(line);
      if (l.from >= to) break;
      const mark = /^[\s>]*/.exec(l.text)?.[0].length ?? 0;
      const quoted = l.text.includes(">") && last?.quote;
      const c = l.from === head ? "pg-line" : first ? "pg-gap" : "pg-gap more";
      out.push(cls(quoted ? `${c} pg-quote ${last?.note ?? ""}` : c).range(l.from));
      if (quoted) {
        replace(l.from, l.from + mark);
        leads.set(l.from, l.from + mark);
      }
      first = false;
    }
  };

  page.blocks.forEach((b, i) => {
    between(b.from);
    last = b;
    const on = i === page.at;
    const end = doc.lineAt(b.to);
    line = end.number + 1;
    const quoted = (n: number) => n > 0 && n <= doc.lines && /^\s*>/.test(doc.line(n).text);
    const edge = b.quote
      ? `${quoted(doc.lineAt(b.from).number - 1) ? "" : " begin"}${quoted(line) ? "" : " end"}`
      : "";
    const base = `${b.quote ? `pg-quote ${b.note ?? ""}${edge}` : ""}${b.center ? " center" : ""}`;
    /** Hides what stands before the text of a line. */
    const lead = (from: number, to: number, d?: Decoration) => {
      replace(from, to, d);
      if (to > from) leads.set(from, to);
    };
    /** Lines of flowing text are one. */
    const flow = (c: string, deep: number, start?: Decoration) => {
      b.lines.forEach((l, n) => {
        const from = doc.lineAt(l.from).from;
        const before = b.lines[n - 1];
        if (
          before &&
          !HARD.test(doc.sliceString(Math.max(before.from, before.to - 12), before.to))
        ) {
          const space = /\s$/.test(doc.sliceString(before.to - 1, before.to)) ? "" : " ";
          replace(before.to, l.from, space ? JOIN : HIDE);
          return;
        }
        out.push(styled(`${c} ${base}`, deep).range(from));
        lead(from, l.from, n ? undefined : start);
      });
    };
    switch (b.kind) {
      case "front": {
        for (let n = doc.lineAt(b.from).number; n <= end.number; n++)
          out.push(
            cls(`pg-front${n === 1 ? " first" : ""}${n === end.number ? " last" : ""}`).range(
              doc.line(n).from,
            ),
          );
        break;
      }
      case "head": {
        flow(`pg-h pg-h${b.level}`, b.depth);
        for (const m of b.marks ?? [])
          if (m.from >= (b.lines.at(-1)?.to ?? 0)) replace(m.from, m.to);
        break;
      }
      case "para": {
        if (b.title && b.note) {
          const l = doc.lineAt(b.from);
          const n: Note = b.note;
          out.push(cls(`${base} title`).range(l.from));
          if (on) lead(l.from, b.title.from);
          else
            replace(
              l.from,
              l.to,
              Decoration.replace({ widget: new Bit(`note ${n}`, () => noteTitle(n)) }),
            );
        } else flow("pg-p", b.depth);
        break;
      }
      case "item": {
        const mark = b.mark?.ordered
          ? (b.mark.text ?? "")
          : (["•", "◦", "▪"][(b.depth - 1) % 3] ?? "•");
        flow(
          `pg-item${b.task?.done ? " done" : ""}`,
          b.depth,
          Decoration.replace({ widget: new Lead(mark, b.task?.done, fixed) }),
        );
        break;
      }
      case "rule":
        out.push(cls(base).range(b.from));
        if (!on) replace(b.from, b.to, RULE);
        break;
      case "code": {
        const first = doc.lineAt(b.from).number;
        for (let n = first; n <= end.number; n++) {
          const l = doc.line(n);
          const at = b.lines.find((x) => x.to === l.to && x.from >= l.from);
          const c = `pg-code ${base}${n === first ? " first" : ""}${n === end.number ? ` last${b.marks?.[1] && !on ? " shut" : ""}` : ""}`;
          out.push(styled(c, b.depth).range(l.from));
          if (at) lead(l.from, at.from);
        }
        const [open, shut] = b.marks ?? [];
        if (open && !on) {
          const code = textOf(text, b).text;
          const lang = b.lang ?? "";
          const a = doc.lineAt(open.from);
          replace(
            a.from,
            a.to,
            Decoration.replace({
              widget: new Bit(`${lang}\n${code}`, () =>
                el(
                  "span",
                  "pg-code-head",
                  el("span", "", lang ? langName(lang) : ""),
                  copyButton(() => code),
                ),
              ),
            }),
          );
          if (shut) replace(shut.from, shut.to);
        }
        break;
      }
      case "table":
      case "html": {
        const { from, to } = { from: doc.lineAt(b.from).from, to: end.to };
        const h = state.selection.main.head;
        if (on && h > from && (h < to || b.kind === "html")) {
          for (let n = doc.lineAt(from).number; n <= end.number; n++)
            out.push(cls("pg-source").range(doc.line(n).from));
          break;
        }
        const own = text.slice(from, to);
        out.push(
          Decoration.replace({
            block: true,
            widget:
              b.kind === "html"
                ? new Html(own, !!b.center, ways)
                : new Table(
                    own,
                    b.lines.map((l) => ({ from: l.from - from, to: l.to - from })),
                    b.align ?? [],
                    b.depth,
                    page.defs,
                    ways,
                    fixed,
                  ),
          }).range(from, to),
        );
        break;
      }
      case "def":
        out.push(cls("pg-def").range(b.from));
        break;
    }
  });
  between(doc.length + 1);
  return { deco: Decoration.set(out, true), atoms: Decoration.set(atoms, true), leads };
}
const JOIN = Decoration.replace({ widget: new Bit(" ", () => el("span", "", " ")) });
const RULE = Decoration.replace({ widget: new Bit("rule", () => el("span", "pg-rule")) });

// ---------------------------------------------------------- inside a line

const MARK: Partial<Record<Piece["kind"], string>> = {
  strong: "pg-b",
  em: "pg-i",
  strike: "pg-s",
  code: "pg-c",
};
const TAGS: Record<string, string> = {
  b: "pg-b",
  strong: "pg-b",
  i: "pg-i",
  em: "pg-i",
  code: "pg-c",
  kbd: "pg-k",
  mark: "pg-m",
  del: "pg-s",
  s: "pg-s",
  sub: "pg-sub",
  sup: "pg-sup",
  u: "pg-u",
  ins: "pg-u",
};

const inside = (page: StateField<Page>, ways: Ways) =>
  ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      seen = new WeakMap<Block, { nodes: Piece[]; at: (i: number) => number }>();
      constructor(view: EditorView) {
        this.decorations = this.build(view);
      }
      update(u: ViewUpdate) {
        if (
          u.docChanged ||
          u.viewportChanged ||
          u.selectionSet ||
          u.startState.field(page) !== u.state.field(page)
        )
          this.decorations = this.build(u.view);
      }
      build(view: EditorView): DecorationSet {
        const { state } = view;
        const p = state.field(page);
        const sel = state.selection.main;
        const out: Range<Decoration>[] = [];
        const whole = { slice: (a: number, b: number) => state.sliceDoc(a, b) } as string;
        const add = (from: number, to: number, d: Decoration) => {
          if (from < to) out.push(d.range(from, to));
        };
        // Only the field may draw over the end of a line.
        const hide = (from: number, to: number, d = HIDE) => {
          if (from < to && state.doc.lineAt(from).to >= to) out.push(d.range(from, to));
        };
        const done = new Set<Block>();
        for (const { from, to } of view.visibleRanges)
          for (let i = Math.max(0, blockAt(p.blocks, from)); i < p.blocks.length; i++) {
            const b = p.blocks[i];
            if (!b || b.from > to) break;
            if (done.has(b) || !/^(?:para|item|head)$/.test(b.kind)) continue;
            done.add(b);
            let r = this.seen.get(b);
            if (!r) {
              const t = textOf(whole, b);
              r = { nodes: nodesOf(t.text, p.defs), at: t.at };
              this.seen.set(b, r);
            }
            const { at } = r;
            const walk = (list: Piece[]) => {
              for (const n of list) {
                const a = at(n.from);
                const z = at(n.to);
                const near = p.at === i && sel.head >= a && sel.head <= z;
                const [o, c] = [n.open, n.close];
                const marks = (d: Decoration | null) => {
                  if (!o || !c) return;
                  if (d) add(at(o.to), at(c.from), d);
                  for (const m of [o, c])
                    if (near) add(at(m.from), at(m.to), FAINT);
                    else hide(at(m.from), at(m.to));
                };
                if (n.kind === "link") {
                  const d = Decoration.mark({
                    class: "doc-a",
                    attributes: { "data-url": n.url ?? "", title: `${n.url} (⌥click to write)` },
                  });
                  if (o && c) marks(d);
                  else add(a, z, d);
                } else if (n.kind === "image" || (n.kind === "tag" && n.tag === "img")) {
                  if (near) add(a, z, FAINT);
                  else {
                    const src = n.kind === "image" ? (n.url ?? "") : (attr(n.attrs, "src") ?? "");
                    const alt = n.kind === "image" ? n.text : (attr(n.attrs, "alt") ?? "");
                    const width = attr(n.attrs, "width");
                    const w = new Bit(`img ${src} ${alt} ${width}`, () =>
                      picture(src, alt, ways, width),
                    );
                    hide(a, z, Decoration.replace({ widget: w }));
                  }
                } else if (MARK[n.kind]) marks(Decoration.mark({ class: MARK[n.kind] }));
                else if (n.kind === "tag") {
                  const tag = n.tag ?? "";
                  if (tag === "a")
                    marks(
                      Decoration.mark({
                        class: "doc-a",
                        attributes: { "data-url": attr(n.attrs, "href") ?? "" },
                      }),
                    );
                  else if (n.kids) marks(TAGS[tag] ? Decoration.mark({ class: TAGS[tag] }) : null);
                  else if (near) add(a, z, FAINT);
                  else if (tag === "br") {
                    // At the end of a line the line ends anyway.
                    const ends = state.doc.lineAt(a).to <= z + 1;
                    hide(a, z, ends ? HIDE : BREAK);
                  } else if (!tag || tag.startsWith("/") || tag === "a") hide(a, z);
                } else if (n.kind === "entity" && !near)
                  hide(
                    a,
                    z,
                    Decoration.replace({
                      widget: new Bit(`& ${n.text}`, () => el("span", "", n.text)),
                    }),
                  );
                else if (n.kind === "escape" && !near) hide(a, a + 1);
                else if (n.kind === "break" && !near && state.sliceDoc(a, a + 1) === "\\")
                  hide(a, a + 1);
                if (n.kids) walk(n.kids);
              }
            };
            walk(r.nodes);
          }
        return Decoration.set(out, true);
      }
    },
    { decorations: (v) => v.decorations },
  );
const FAINT = Decoration.mark({ class: "pg-faint" });
const BREAK = Decoration.replace({ widget: new Bit("br", () => el("span", "", el("br"))) });

// ---------------------------------------------------------------- writing

const markFor = (b: Block): string => {
  const m = b.mark?.text ?? "-";
  const n = Number.parseInt(m, 10);
  return `${Number.isNaN(n) ? m : `${n + 1}${m.at(-1)}`} ${b.task ? "[ ] " : ""}`;
};

/** Enter: a new paragraph, item or line of code, as in any place one writes. */
const enter =
  (page: StateField<Page>): Command =>
  (view) => {
    const { state } = view;
    const p = state.field(page);
    const { from, to, head } = state.selection.main;
    const b = p.blocks[blockAt(p.blocks, head)];
    const line = state.doc.lineAt(from);
    const put = (insert: string, at = from) =>
      view.dispatch({
        changes: { from: at, to, insert },
        selection: { anchor: at + insert.length },
        userEvent: "input.type",
        scrollIntoView: true,
      });
    const quote = /^(?:\s*>)+ ?/.exec(line.text)?.[0] ?? "";
    if (!b || b.to < from || line.from > b.to) {
      // Beside no text: leaves the quote, or one more line.
      if (quote && line.text.trim() === quote.trim()) {
        put("\n", line.from);
        return true;
      }
      return false;
    }
    if (b.kind === "item") {
      const start = b.lines[0]?.from ?? from;
      if (!state.sliceDoc(start, b.to).trim()) {
        // An empty item ends the list, or goes up one.
        const indent = state.sliceDoc(line.from, b.mark?.from ?? line.from);
        if (indent.length < 2 || indent.trim())
          // An empty line first, or the next words would still be the item's.
          put(`${indent.trimEnd()}\n${indent}`, line.from);
        else
          view.dispatch({
            changes: {
              from: line.from,
              to: line.from + Math.min(indent.length, 2 + (indent.length % 2)),
            },
            userEvent: "input.type",
          });
        return true;
      }
      if (from < start) return false;
      const own = state.doc.lineAt(b.from);
      const indent = state.sliceDoc(own.from, b.mark?.from ?? own.from);
      put(`\n${indent}${markFor(b)}`);
      return true;
    }
    if (b.kind === "para" || b.kind === "head") {
      if (b.title) put(`\n${quote}`);
      else {
        const pad = b.depth
          ? " ".repeat((b.lines[0]?.from ?? 0) - state.doc.lineAt(b.from).from)
          : "";
        const next = quote || pad;
        // Between two blocks there is already an empty line.
        put(`\n${quote.trimEnd()}\n${next}`);
      }
      return true;
    }
    if (b.kind === "code" && b.marks) {
      const pad = /^\s*/.exec(line.text)?.[0] ?? "";
      put(`\n${quote || pad.slice(0, from - line.from)}`);
      return true;
    }
    return false;
  };

/** Shift+Enter: a new line in the same paragraph. */
const breakLine =
  (page: StateField<Page>): Command =>
  (view) => {
    const { state } = view;
    const p = state.field(page);
    const { from, to } = state.selection.main;
    const b = p.blocks[blockAt(p.blocks, from)];
    if (!b || (b.kind !== "para" && b.kind !== "item") || from > b.to) return false;
    const line = state.doc.lineAt(from);
    const quote = /^(?:\s*>)+ ?/.exec(line.text)?.[0] ?? "";
    const pad =
      quote || " ".repeat(Math.max(0, (b.lines[0]?.from ?? 0) - state.doc.lineAt(b.from).from));
    const insert = `\\\n${b.kind === "item" || quote ? pad : ""}`;
    view.dispatch({
      changes: { from, to, insert },
      selection: { anchor: from + insert.length },
      userEvent: "input.type",
    });
    return true;
  };

/** Backspace before the first letter takes what the line is: item, heading, quote. */
const back =
  (page: StateField<Page>): Command =>
  (view) => {
    const { state } = view;
    const { empty, head } = state.selection.main;
    if (!empty) return false;
    const line = state.doc.lineAt(head);
    const p = state.field(page);
    if (p.leads.get(line.from) !== head) return false;
    const b = p.blocks[blockAt(p.blocks, head)];
    const from =
      b && b.to >= head
        ? b.kind === "item" && b.lines[0]?.from === head
          ? (b.mark?.from ?? line.from)
          : b.kind === "head"
            ? (b.marks?.[0]?.from ?? line.from)
            : line.from
        : line.from;
    view.dispatch({ changes: { from, to: head }, userEvent: "delete.backward" });
    return true;
  };

const shift =
  (page: StateField<Page>, deeper: boolean): Command =>
  (view) => {
    const { state } = view;
    const p = state.field(page);
    const { from, to } = state.selection.main;
    const changes: ChangeSpec[] = [];
    for (let i = Math.max(0, blockAt(p.blocks, from)); i < p.blocks.length; i++) {
      const b = p.blocks[i];
      if (!b || b.from > to) break;
      if (b.kind !== "item" || b.to < from) continue;
      const above = [...p.blocks.slice(0, i)]
        .reverse()
        .find((x) => x.kind === "item" && x.depth === b.depth);
      const step = above?.mark && deeper ? above.mark.text.length + 1 : 2;
      if (deeper && !above) continue;
      for (const l of b.lines) {
        const at = state.doc.lineAt(l.from);
        const lead = /^(?:\s*>)* ?/.exec(at.text)?.[0] ?? "";
        const start = at.from + (lead.includes(">") ? lead.length : 0);
        if (deeper) changes.push({ from: start, insert: " ".repeat(step) });
        else {
          const have = /^ */.exec(state.sliceDoc(start, at.to))?.[0].length ?? 0;
          if (have) changes.push({ from: start, to: start + Math.min(have, have % 2 ? 3 : 2) });
        }
      }
    }
    if (!changes.length) return false;
    view.dispatch({ changes, userEvent: "input.indent" });
    return true;
  };

/** Puts marks around what is selected, or takes them away. */
export const around =
  (mark: string): Command =>
  (view) => {
    const { state } = view;
    let { from, to } = state.selection.main;
    if (from === to) {
      const w = state.wordAt(from);
      if (w) ({ from, to } = w);
    }
    // Spaces at the ends would leave the marks as text.
    while (from < to && /\s/.test(state.sliceDoc(from, from + 1))) from++;
    while (to > from && /\s/.test(state.sliceDoc(to - 1, to))) to--;
    const n = mark.length;
    const has = (a: number, b: number) =>
      state.sliceDoc(a, a + n) === mark &&
      state.sliceDoc(b - n, b) === mark &&
      // `*` inside `**` is not its own.
      (n > 1 ||
        state.sliceDoc(a, a + 2) !== mark + mark ||
        state.sliceDoc(a, a + 3) === mark.repeat(3));
    const out = has(from - n, to + n)
      ? [from - n, to + n]
      : to - from > 2 * n && has(from, to)
        ? [from, to]
        : null;
    view.dispatch(
      out
        ? {
            changes: [
              { from: out[0] ?? 0, to: (out[0] ?? 0) + n },
              { from: (out[1] ?? 0) - n, to: out[1] },
            ],
            userEvent: "input.format",
          }
        : {
            changes: [
              { from, insert: mark },
              { from: to, insert: mark },
            ],
            selection: { anchor: from + n, head: to + n },
            userEvent: "input.format",
          },
    );
    return true;
  };

const linkIt: Command = (view) => {
  const { state } = view;
  const { from, to } = state.selection.main;
  const text = state.sliceDoc(from, to);
  if (text.includes("\n\n")) return false;
  const web = /^https?:\/\/\S+$/.test(text);
  view.dispatch({
    changes: { from, to, insert: web ? `[](${text})` : `[${text}]()` },
    selection: { anchor: web || !text ? from + 1 : to + 3 },
    userEvent: "input.format",
  });
  return true;
};

/** Makes the line a heading of a level; the same level again makes it text. */
const headIt =
  (level: number): Command =>
  (view) => {
    const line = view.state.doc.lineAt(view.state.selection.main.head);
    const m = /^((?:\s*>)*\s*)(#{1,6}\s+|[-*+]\s+)?/.exec(line.text);
    const at = line.from + (m?.[1]?.length ?? 0);
    const now = m?.[2]?.startsWith("#") ? m[2].trim().length : 0;
    view.dispatch({
      changes: {
        from: at,
        to: at + (m?.[2]?.length ?? 0),
        insert: now === level ? "" : `${"#".repeat(level)} `,
      },
      userEvent: "input.format",
    });
    return true;
  };

/** The small bar over what is selected. */
function bar(page: StateField<Page>): Extension {
  const of = (state: EditorState): Tooltip | null => {
    const p = state.field(page);
    const { from, to, empty } = state.selection.main;
    const b = p.blocks[blockAt(p.blocks, from)];
    if (
      empty ||
      p.at < 0 ||
      state.readOnly ||
      !b ||
      b.to < to ||
      !/^(?:para|item|head)$/.test(b.kind)
    )
      return null;
    return {
      pos: from,
      above: true,
      create(view) {
        const dom = el("div", "pg-bar");
        const add = (title: string, face: Node | string, c: string, run: Command) => {
          const x = el("button", `etool ${c}`, face);
          x.type = "button";
          x.title = title;
          x.setAttribute("aria-label", title);
          x.addEventListener("mousedown", (e) => {
            e.preventDefault();
            run(view);
          });
          dom.append(x);
        };
        const key = navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl+";
        add(`Bold (${key}B)`, "B", "pg-b", around("**"));
        add(`Italic (${key}I)`, "I", "pg-i", around("*"));
        add("Struck out", "S", "pg-s", around("~~"));
        add(`Code (${key}E)`, iconElement("markup", 14), "", around("`"));
        add(`Link (${key}⇧K)`, iconElement("link", 14), "", linkIt);
        dom.append(el("span", "etool-sep"));
        add("Heading", "H1", "", headIt(1));
        add("Heading, second level", "H2", "", headIt(2));
        add("Heading, third level", "H3", "", headIt(3));
        return { dom };
      },
    };
  };
  return StateField.define<Tooltip | null>({
    create: () => null,
    update(old, tr) {
      if (!tr.docChanged && !tr.selection && !tr.effects.length) return old;
      const next = of(tr.state);
      return old && next && old.pos === next.pos ? old : next;
    },
    provide: (f) => showTooltip.from(f),
  });
}

// ------------------------------------------------------------------ whole

export function pageView(ways: Ways): Extension {
  const read = (state: EditorState) => {
    const text = state.doc.toString();
    const blocks = blocksOf(text);
    return { text, blocks, defs: defsOf(text, blocks) };
  };
  const at = (state: EditorState, p: { blocks: Block[]; touched: boolean; focused: boolean }) => {
    if (!p.touched || !p.focused) return -1;
    const { head } = state.selection.main;
    const i = blockAt(p.blocks, head);
    return (p.blocks[i]?.to ?? -1) >= head ? i : p.blocks.length;
  };
  const make = (state: EditorState, base: Omit<Page, "deco" | "atoms" | "leads" | "at">): Page => {
    const p = { ...base, at: at(state, base) };
    return { ...p, ...draw(state, p, ways) };
  };
  const page = StateField.define<Page>({
    create: (s) => make(s, { ...read(s), touched: false, focused: false }),
    update(old, tr) {
      let { touched, focused } = old;
      for (const e of tr.effects) if (e.is(setFocus)) focused = e.value;
      if (tr.isUserEvent("select") || tr.isUserEvent("input") || tr.isUserEvent("delete"))
        touched = true;
      if (tr.docChanged) return make(tr.state, { ...read(tr.state), touched, focused });
      if (!tr.selection && touched === old.touched && focused === old.focused) return old;
      const next = { text: old.text, blocks: old.blocks, defs: old.defs, touched, focused };
      const now = at(tr.state, next);
      const line = (s: EditorState) => s.doc.lineAt(s.selection.main.head).from;
      if (now === old.at && (now < 0 || line(tr.state) === line(tr.startState)))
        return { ...old, touched, focused };
      return make(tr.state, next);
    },
    provide: (f) => [
      EditorView.decorations.from(f, (p) => p.deco),
      EditorView.atomicRanges.of((v) => v.state.field(f).atoms),
    ],
  });

  /** The place before a hidden mark is none to write at. */
  const steps = EditorState.transactionFilter.of((tr) => {
    if (!tr.selection || !tr.isUserEvent("select") || tr.docChanged) return tr;
    const p = tr.startState.field(page);
    const { anchor, head } = tr.selection.main;
    const line = tr.startState.doc.lineAt(head);
    const to = p.leads.get(line.from);
    if (to === undefined || head >= to) return tr;
    const was = tr.startState.selection.main.head;
    const next = was === to && line.from > 0 ? line.from - 1 : to;
    const same = anchor === head;
    return [
      tr,
      { selection: EditorSelection.single(same ? next : anchor, next), sequential: true },
    ];
  });

  const urlAt = (e: Event) =>
    e.target instanceof Element ? e.target.closest<HTMLElement>(".cm-line .doc-a[data-url]") : null;
  return [
    page,
    inside(page, ways),
    steps,
    bar(page),
    EditorView.editorAttributes.of({ class: "cm-page" }),
    EditorView.lineWrapping,
    EditorView.focusChangeEffect.of((_, on) => setFocus.of(on)),
    EditorView.domEventHandlers({
      mousedown(e) {
        if (e.button || e.altKey || !urlAt(e)) return false;
        e.preventDefault();
        return true;
      },
      click(e) {
        const url = urlAt(e)?.dataset.url;
        if (e.button || e.altKey || !url) return false;
        if (safeUrl(url)) ways.open(url, e);
        return true;
      },
      paste(e, view) {
        // An address over words makes them a link.
        const url = e.clipboardData?.getData("text/plain").trim() ?? "";
        const { from, to, empty } = view.state.selection.main;
        const text = view.state.sliceDoc(from, to);
        if (empty || !/^https?:\/\/\S+$/.test(url) || /\n|^https?:/.test(text)) return false;
        view.dispatch({
          changes: { from, to, insert: `[${text}](${url})` },
          selection: { anchor: from + text.length + url.length + 4 },
          userEvent: "input.paste",
        });
        return true;
      },
    }),
    Prec.highest(
      keymap.of([
        { key: "Enter", run: enter(page) },
        { key: "Shift-Enter", run: breakLine(page) },
        { key: "Backspace", run: back(page) },
        { key: "Tab", run: shift(page, true) },
        { key: "Shift-Tab", run: shift(page, false) },
        { key: "Mod-b", run: around("**"), stopPropagation: true },
        { key: "Mod-i", run: around("*"), stopPropagation: true },
        { key: "Mod-e", run: around("`"), stopPropagation: true },
        { key: "Mod-Shift-k", run: linkIt, stopPropagation: true },
      ]),
    ),
  ];
}
