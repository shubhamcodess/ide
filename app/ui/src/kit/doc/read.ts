/**
 * Markdown read into plain data that knows where everything stands in the
 * text (ADR-0068). The same reading draws a page, a comment in the code and
 * the text of a pull request, so the source is never lost: what is not
 * understood stays as the text it is, and nothing here can fail on it.
 */

export interface Span {
  from: number;
  to: number;
}
export type BlockKind =
  "head" | "para" | "item" | "code" | "table" | "rule" | "html" | "front" | "def";
export interface Block extends Span {
  kind: BlockKind;
  /** How many `>` it stands behind; the note it belongs to, on all its blocks. */
  quote: number;
  note?: Note;
  /** The `[!NOTE]` that opens a note stands here. */
  title?: Span;
  /** How deep in lists: 0 outside, 1 for an item at the top. */
  depth: number;
  /** Its lines without what stands before them (`>`, list marks, indent). */
  lines: Span[];
  level?: number;
  /** `- `, `1. `: from the mark to the text. */
  mark?: Span & { ordered: boolean; text: string };
  /** `[ ]` */
  task?: Span & { done: boolean };
  /** What makes it a heading or a code block: `## `, `===`, the fences. */
  marks?: Span[];
  lang?: string;
  /** Alignment of the columns of a table. */
  align?: ("left" | "center" | "right" | "")[];
  /** Inside `<div align="center">`. */
  center?: boolean;
}
export type Note = "note" | "tip" | "important" | "warning" | "caution";

const FENCE = /^(`{3,}|~{3,})\s*([^`]*)$/;
const HEAD = /^(#{1,6})(?:[ \t]+|$)/;
const RULE = /^(?:(?:-[ \t]*){3,}|(?:\*[ \t]*){3,}|(?:_[ \t]*){3,})$/;
const ITEM = /^([-*+]|\d{1,9}[.)])([ \t]+|$)/;
const DELIM = /^\|?[ \t]*:?-+:?[ \t]*(\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/;
const DEF = /^\[([^\]]+)\]:[ \t]*(\S+)/;
const TAGS =
  /^<(?:!--|\/?(?:address|article|aside|blockquote|body|caption|center|col|colgroup|dd|details|div|dl|dt|figcaption|figure|footer|form|h[1-6]|head|header|hr|html|iframe|img|li|link|main|meta|nav|ol|p|picture|pre|script|section|style|summary|table|tbody|td|tfoot|th|thead|title|tr|ul|video)(?=[\s/>]|$)|\/?[a-zA-Z][\w-]*(?:\s[^<>]*)?\/?>[ \t]*$)/i;

/** The blocks of a text, in order. */
export function blocksOf(text: string): Block[] {
  const out: Block[] = [];
  // The lists the line is in: where an item's text starts.
  let lists: number[] = [];
  let open: Block | null = null;
  let quote = 0;
  let note: Note | undefined;
  let center = false;
  let blank = true;
  let at = 0;

  const line = (from: number) => {
    const n = text.indexOf("\n", from);
    return n < 0 ? text.length : n;
  };
  const add = (b: Omit<Block, "quote" | "depth"> & { depth?: number }): Block => {
    const made: Block = { quote, depth: lists.length, ...b };
    if (note) made.note = note;
    if (center) made.center = true;
    out.push(made);
    return made;
  };

  if (/^---[ \t]*\n/.test(text)) {
    const close = /\n(?:---|\.\.\.)[ \t]*(?=\n|$)/.exec(text.slice(3));
    // Settings of the page have a name at the start; a rule does not.
    if (close && /^\n(?:#.*\n)*[\w.-]+:/.test(text.slice(3))) {
      const to = 3 + close.index + close[0].length;
      const first = text.indexOf("\n");
      add({
        kind: "front",
        from: 0,
        to,
        lines: [{ from: first + 1, to: 3 + close.index }],
        marks: [
          { from: 0, to: first },
          { from: 3 + close.index + 1, to },
        ],
      });
      at = to + 1;
    }
  }

  while (at <= text.length) {
    const start = at;
    const end = line(start);
    at = end + 1;
    let p = start;
    // `>` marks.
    let q = 0;
    for (;;) {
      const m = /^ {0,3}>[ \t]?/.exec(text.slice(p, Math.min(end, p + 6)));
      if (!m) break;
      p += m[0].length;
      q++;
    }
    const lazy = open?.kind === "para" || open?.kind === "item";
    let body = text.slice(p, end);
    const begins = () => {
      const t = body.trimStart();
      return FENCE.test(t) || HEAD.test(t) || RULE.test(t) || ITEM.test(t) || TAGS.test(t);
    };
    if (q !== quote && !(q < quote && lazy && body.trim() && !begins())) {
      quote = q;
      open = null;
      lists = [];
      if (!q) note = undefined;
      blank = true;
    }
    if (!body.trim()) {
      if (open?.kind !== "code" || !open.marks) open = null;
      blank = true;
      if (start >= text.length) break;
      continue;
    }
    let indent = 0;
    let k = 0;
    for (; body[k] === " " || body[k] === "\t"; k++) indent += body[k] === "\t" ? 4 : 1;
    if (!(lazy && !blank && !begins()))
      while (lists.length && indent < (lists.at(-1) ?? 0)) lists.pop();
    const rel = indent - (lists.at(-1) ?? 0);
    p += k;
    body = body.slice(k);

    // Code by indent, after an empty line.
    if (rel >= 4 && !lazy) {
      const from = Math.max(start, p - (rel - 4));
      const last = out.at(-1);
      if (last?.kind === "code" && !last.marks && last.quote === quote) {
        // Empty lines between are part of it.
        const n = last.lines.at(-1);
        for (let i = (n?.to ?? 0) + 1; i < start; i = line(i) + 1)
          last.lines.push({ from: i, to: i });
        last.lines.push({ from, to: end });
        last.to = end;
      } else add({ kind: "code", from: start, to: end, lines: [{ from, to: end }] });
      blank = false;
      continue;
    }

    const fence = FENCE.exec(body);
    if (fence) {
      const mark = fence[1] ?? "```";
      const b = add({
        kind: "code",
        from: start,
        to: end,
        lines: [],
        marks: [{ from: start, to: end }],
        lang: (fence[2] ?? "").trim().split(/[\s,{:]/)[0] ?? "",
      });
      const closing = new RegExp(`^[\\s>]*${mark[0] === "~" ? "~" : "`"}{${mark.length},}\\s*$`);
      while (at <= text.length) {
        const s = at;
        const e = line(s);
        const l = text.slice(s, e);
        if (quote && !/^\s*>/.test(l)) break;
        at = e + 1;
        b.to = e;
        if (closing.test(l)) {
          b.marks?.push({ from: s, to: e });
          break;
        }
        let i = s;
        for (let n = quote; n > 0; n--)
          i += /^ {0,3}>[ \t]?/.exec(text.slice(i, e))?.[0].length ?? 0;
        for (let n = indent; n > 0 && text[i] === " "; n--) i++;
        if (s < text.length || s === e) b.lines.push({ from: Math.min(i, e), to: e });
        if (e >= text.length) break;
      }
      open = null;
      blank = false;
      continue;
    }

    const under = /^(=+|-+)[ \t]*$/.exec(body);
    if (under && open?.kind === "para" && !blank) {
      open.kind = "head";
      open.level = under[1]?.[0] === "=" ? 1 : 2;
      open.marks = [{ from: open.to, to: end }];
      open.to = end;
      open = null;
      continue;
    }

    const head = HEAD.exec(body);
    if (head) {
      const tail = /[ \t]+#+[ \t]*$/.exec(body);
      const from = p + head[0].length;
      const to = tail && p + tail.index >= from ? p + tail.index : end;
      add({
        kind: "head",
        level: head[1]?.length ?? 1,
        from: start,
        to: end,
        lines: [{ from, to }],
        marks: [{ from: p, to: from }, ...(to < end ? [{ from: to, to: end }] : [])],
      });
      open = null;
      blank = false;
      continue;
    }
    if (RULE.test(body)) {
      add({ kind: "rule", from: start, to: end, lines: [{ from: p, to: end }] });
      open = null;
      blank = false;
      continue;
    }

    const item = ITEM.exec(body);
    // A number in the middle of a paragraph starts no list, unless it is 1.
    if (
      item &&
      (!lazy || open?.kind === "item" || lists.length || !/^\d/.test(body) || /^1[.)]/.test(body))
    ) {
      const mark = item[1] ?? "-";
      const wide = (item[2] ?? "").length > 4 ? 1 : (item[2] ?? "").length || 1;
      let from = Math.min(p + mark.length + wide, end);
      const markTo = from;
      lists.push(indent + mark.length + wide);
      const b: Block = add({ kind: "item", from: start, to: end, lines: [] });
      b.mark = { from: p, to: markTo, ordered: /\d/.test(mark), text: mark };
      const task = /^\[([ xX])\][ \t]+/.exec(text.slice(from, end));
      if (task) {
        b.task = { from, to: from + 3, done: task[1] !== " " };
        from += task[0].length;
      }
      // Code, a heading or a list right behind the mark is rare and stays text.
      b.lines.push({ from, to: end });
      open = b;
      blank = false;
      continue;
    }

    if (lazy && open && !blank) {
      open.lines.push({ from: p, to: end });
      open.to = end;
      continue;
    }

    const alert = quote > 0 && /^\[!(note|tip|important|warning|caution)\][ \t]*$/i.exec(body);
    if (alert) {
      note = alert[1]?.toLowerCase() as Note;
      add({ kind: "para", from: start, to: end, lines: [], title: { from: p, to: end } });
      open = null;
      blank = true;
      continue;
    }

    // The line that a table is told by stands under its first.
    const next = text.slice(at, line(at)).replace(/^[\s>]*/, "");
    if (body.includes("|") && at <= text.length && next.includes("-") && DELIM.test(next)) {
      const align = cellsOf(next).map((c) => {
        const t = c.text.trim();
        const l = t.startsWith(":");
        const r = t.endsWith(":");
        return l && r ? "center" : r ? "right" : l ? "left" : "";
      });
      if (cellsOf(body).length === align.length) {
        const b = add({
          kind: "table",
          from: start,
          to: end,
          lines: [{ from: p, to: end }],
          align,
        });
        at = line(at) + 1;
        b.to = at - 1;
        while (at < text.length) {
          const e = line(at);
          const l = text.slice(at, e);
          const lead = /^[\s>]*/.exec(l)?.[0].length ?? 0;
          if (!l.slice(lead).trim() || !l.includes("|")) break;
          b.lines.push({ from: at + lead, to: e });
          b.to = e;
          at = e + 1;
        }
        open = null;
        blank = false;
        continue;
      }
    }

    if (TAGS.test(body)) {
      const b = add({ kind: "html", from: start, to: end, lines: [{ from: p, to: end }] });
      // A comment goes to its end, a tag to the next empty line.
      const stop = body.startsWith("<!--") ? /-->/ : null;
      let done = stop ? stop.test(body) : false;
      while (!done && at < text.length) {
        const e = line(at);
        const l = text.slice(at, e);
        if (!stop && !l.trim()) break;
        b.lines.push({ from: at, to: e });
        b.to = e;
        done = !!stop?.test(l);
        at = e + 1;
      }
      const whole = text.slice(b.from, b.to);
      const opens = /<(?:div|p)\b[^>]*align\s*=\s*["']?center|<center\b/i.test(whole);
      if (/<\/(?:div|p|center)>/i.test(whole)) center = false;
      else if (opens) center = true;
      open = null;
      blank = false;
      continue;
    }

    if (DEF.test(body)) {
      add({ kind: "def", from: start, to: end, lines: [{ from: p, to: end }] });
      open = null;
      blank = false;
      continue;
    }

    open = add({ kind: "para", from: start, to: end, lines: [{ from: p, to: end }] });
    blank = false;
  }
  return out;
}

/** The cells of a row, with where they stand in it; `\|` and code hold theirs. */
export function cellsOf(row: string): (Span & { text: string })[] {
  const out: (Span & { text: string })[] = [];
  let from = /^\s*\|/.exec(row)?.[0].length ?? 0;
  const end = row.replace(/\s+$/, "").length;
  let ticks = 0;
  for (let i = from; i <= end; i++) {
    const c = row[i];
    if (i === end || (c === "|" && !ticks)) {
      if (i < end || i > from) out.push({ from, to: i, text: row.slice(from, i) });
      from = i + 1;
    } else if (c === "\\") i++;
    else if (c === "`") {
      const n = /^`+/.exec(row.slice(i))?.[0].length ?? 1;
      if (ticks === n) ticks = 0;
      else if (!ticks && row.indexOf("`".repeat(n), i + n) >= 0) ticks = n;
      i += n - 1;
    }
  }
  return out;
}

/** What `[a]: https://…` lines say, by the name in small letters. */
export function defsOf(text: string, list: Block[]): Map<string, string> {
  const out = new Map<string, string>();
  for (const b of list) {
    if (b.kind !== "def") continue;
    const m = DEF.exec(text.slice(b.lines[0]?.from ?? b.from, b.to));
    const name = m?.[1]?.toLowerCase();
    if (name && m?.[2] && !out.has(name)) out.set(name, m[2].replace(/^<|>$/g, ""));
  }
  return out;
}

// ------------------------------------------------------------ inside a block

export type NodeKind =
  | "text"
  | "code"
  | "strong"
  | "em"
  | "strike"
  | "link"
  | "image"
  | "tag"
  | "break"
  | "soft"
  | "escape"
  | "entity";
export interface Node extends Span {
  kind: NodeKind;
  /** What is shown for text, code, an entity; the words of an image. */
  text: string;
  /** The marks around it; between them stand its `kids`. */
  open?: Span;
  close?: Span;
  kids?: Node[];
  url?: string;
  /** `kbd`, `sub`, …: a pair of tags, or one alone. */
  tag?: string;
  attrs?: string;
}

const ENTITIES: Record<string, string> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: "\u00a0",
  copy: "©",
  reg: "®",
  trade: "™",
  hellip: "…",
  mdash: "—",
  ndash: "–",
  lsquo: "‘",
  rsquo: "’",
  ldquo: "“",
  rdquo: "”",
  laquo: "«",
  raquo: "»",
  times: "×",
  rarr: "→",
  larr: "←",
  bull: "•",
  middot: "·",
  deg: "°",
  euro: "€",
};
export function entity(word: string): string | null {
  const n = /^#(?:x([\da-f]{1,6})|(\d{1,7}))$/i.exec(word);
  if (!n) return Object.hasOwn(ENTITIES, word) ? (ENTITIES[word] ?? null) : null;
  const code = n[1] ? Number.parseInt(n[1], 16) : Number(n[2]);
  return code > 0 && code < 0x110000 && (code < 0xd800 || code > 0xdfff)
    ? String.fromCodePoint(code)
    : null;
}
export const decoded = (s: string) => s.replace(/&(#?\w+);/g, (all, w) => entity(w) ?? all);

const HREF =
  /^\(\s*(?:<([^<>\n]*)>|((?:[^\s()\\]|\\.|\([^\s()]*\))*))(?:\s+(?:"[^"]*"|'[^']*'|\([^)]*\)))?\s*\)/;
const TAG =
  /^<(?:!--[\s\S]*?-->|\/?([a-zA-Z][\w-]*)((?:\s+[\w:@.-]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`]+))?)*)\s*\/?>)/;
const AUTO = /^<((?:https?|mailto|ftp):[^\s<>]+|[\w.+-]+@[\w-]+(?:\.[\w-]+)+)>/;
const BARE = /^(?:https?:\/\/|www\.)[^\s<>]+/;
const PUNCT = /[!-/:-@[-`{-~]/;
/** Brackets and marks beyond this are text: broken input must not cost time. */
const MOST = 4000;

interface Mark extends Node {
  char: string;
  count: number;
  opens: boolean;
  closes: boolean;
}
const isMark = (n: Node): n is Mark => "char" in n;

export interface Refs {
  /** What `[name]` alone leads to. */
  get(name: string): string | undefined;
}

/** What stands in a text without line structure. */
export function nodesOf(text: string, refs?: Refs): Node[] {
  const out: Node[] = [];
  const brackets: { at: number; index: number; image: boolean }[] = [];
  let plain = 0;
  let i = 0;
  let marks = 0;
  const flush = (to: number) => {
    if (to > plain) out.push({ kind: "text", from: plain, to, text: text.slice(plain, to) });
  };
  const push = (n: Node) => {
    flush(n.from);
    out.push(n);
    i = plain = n.to;
  };
  while (i < text.length) {
    const c = text[i] ?? "";
    const next = text[i + 1] ?? "";
    if (c === "\\") {
      if (next === "\n") push({ kind: "break", from: i, to: i + 2, text: "" });
      else if (PUNCT.test(next)) push({ kind: "escape", from: i, to: i + 2, text: next });
      else i++;
    } else if (c === "\n") {
      const lead = /[ ]*$/.exec(text.slice(plain, i))?.[0].length ?? 0;
      push({ kind: lead > 1 ? "break" : "soft", from: i - lead, to: i + 1, text: "\n" });
    } else if (c === "`") {
      const ticks = /^`+/.exec(text.slice(i))?.[0] ?? "`";
      let close = i + ticks.length;
      for (;;) {
        close = text.indexOf(ticks, close);
        if (close < 0) break;
        const run = /^`+/.exec(text.slice(close))?.[0].length ?? 1;
        if (run === ticks.length) break;
        close += run;
      }
      if (close < 0) i += ticks.length;
      else {
        let from = i + ticks.length;
        let to = close;
        // A space inside each end only keeps the ticks apart.
        if (to - from > 2 && text[from] === " " && text[to - 1] === " ") {
          from++;
          to--;
        }
        push({
          kind: "code",
          from: i,
          to: close + ticks.length,
          text: text.slice(from, to).replace(/\n/g, " "),
          open: { from: i, to: from },
          close: { from: to, to: close + ticks.length },
        });
      }
    } else if (c === "<") {
      const rest = text.slice(i, i + 4000);
      const auto = AUTO.exec(rest);
      const tag = auto ? null : TAG.exec(rest);
      if (auto?.[1]) {
        const url = auto[1].includes(":") ? auto[1] : `mailto:${auto[1]}`;
        const to = i + auto[0].length;
        push({
          kind: "link",
          from: i,
          to,
          text: "",
          url,
          open: { from: i, to: i + 1 },
          close: { from: to - 1, to },
          kids: [{ kind: "text", from: i + 1, to: to - 1, text: auto[1] }],
        });
      } else if (tag)
        push({
          kind: "tag",
          from: i,
          to: i + tag[0].length,
          text: "",
          tag: `${tag[0].startsWith("</") ? "/" : ""}${(tag[1] ?? "").toLowerCase()}`,
          attrs: tag[2] ?? "",
        });
      else i++;
    } else if (c === "&") {
      const m = /^&(#?\w{1,10});/.exec(text.slice(i, i + 14));
      const said = m?.[1] ? entity(m[1]) : null;
      if (m && said) push({ kind: "entity", from: i, to: i + m[0].length, text: said });
      else i++;
    } else if (c === "[" || (c === "!" && next === "[")) {
      const to = i + (c === "!" ? 2 : 1);
      if (brackets.length < MOST) {
        flush(i);
        brackets.push({ at: i, index: out.length, image: c === "!" });
        out.push({ kind: "text", from: i, to, text: text.slice(i, to) });
        plain = to;
      }
      i = to;
    } else if (c === "]" && brackets.length) {
      const b = brackets.pop();
      if (!b) continue;
      const inner = text.slice(b.at + (b.image ? 2 : 1), i);
      const after = text.slice(i + 1, i + 3000);
      let url: string | undefined;
      let to = i + 1;
      const href = after.startsWith("(") ? HREF.exec(after) : null;
      if (href) {
        url = decoded(href[1] ?? href[2] ?? "").replace(/\\([!-/:-@[-`{-~])/g, "$1");
        to += href[0].length;
      } else {
        const full = /^\[([^\]\n]*)\]/.exec(after);
        url = refs?.get((full?.[1] || inner).toLowerCase());
        if (url !== undefined && full) to += full[0].length;
      }
      if (url === undefined) {
        i++;
        continue;
      }
      flush(i);
      const kids = pairs(out.splice(b.index).slice(1));
      plain = to;
      i = to;
      const node: Node = {
        kind: b.image ? "image" : "link",
        from: b.at,
        to,
        text: b.image ? wordsOf(kids) : "",
        url,
        open: { from: b.at, to: b.at + (b.image ? 2 : 1) },
        close: { from: b.at + (b.image ? 2 : 1) + inner.length, to },
      };
      if (!b.image) node.kids = kids;
      out.push(node);
      // No link inside a link.
      if (!b.image) for (const o of brackets) if (!o.image) o.at = -1;
      while (brackets.length && brackets.at(-1)?.at === -1) brackets.pop();
      for (let n = brackets.length - 1; n >= 0; n--)
        if (brackets[n]?.at === -1) brackets.splice(n, 1);
    } else if (c === "*" || c === "_" || (c === "~" && next === "~")) {
      const run = (c === "*" ? /^\*+/ : c === "_" ? /^_+/ : /^~+/).exec(text.slice(i))?.[0] ?? c;
      const before = text[i - 1] ?? " ";
      const after = text[i + run.length] ?? " ";
      const left =
        !/\s/.test(after) && (!PUNCT.test(after) || /\s/.test(before) || PUNCT.test(before));
      const right =
        !/\s/.test(before) && (!PUNCT.test(before) || /\s/.test(after) || PUNCT.test(after));
      if (++marks > MOST || !(left || right)) {
        i += run.length;
        continue;
      }
      const m: Mark = {
        kind: "text",
        from: i,
        to: i + run.length,
        text: run,
        char: c,
        count: run.length,
        opens: c === "_" ? left && (!right || PUNCT.test(before)) : left,
        closes: c === "_" ? right && (!left || PUNCT.test(after)) : right,
      };
      push(m);
    } else if ((c === "h" || c === "w") && !/[\w/.@-]/.test(text[i - 1] ?? " ")) {
      const m = BARE.exec(text.slice(i, i + 2000));
      if (!m) {
        i++;
        continue;
      }
      let url = m[0].replace(/[?!.,:;*_~'"]+$/, "");
      // A bracket is the sentence's unless it was opened in the address.
      while (url.endsWith(")") && url.split(")").length > url.split("(").length)
        url = url.slice(0, -1);
      url = url.replace(/[\]}|`]+.*$/, "");
      if (url.length < 9) {
        i++;
        continue;
      }
      push({
        kind: "link",
        from: i,
        to: i + url.length,
        text: "",
        url: url.startsWith("www.") ? `https://${url}` : url,
        kids: [{ kind: "text", from: i, to: i + url.length, text: url }],
      });
    } else i++;
  }
  flush(text.length);
  return pairs(out);
}

/** Pairs `*`, `_`, `~~` and tags. */
function pairs(list: Node[]): Node[] {
  let nodes = list;
  for (let c = 0; c < nodes.length; c++) {
    const close = nodes[c];
    if (!close || !isMark(close) || !close.closes || !close.count) continue;
    let o = c - 1;
    for (; o >= 0; o--) {
      const open = nodes[o];
      if (!open || !isMark(open) || open.char !== close.char || !open.opens || !open.count)
        continue;
      if (open.char === "~" && (open.count < 2 || close.count < 2)) continue;
      // `**a*b**`: such runs only fit when they do not add up to three.
      if ((open.closes || close.opens) && (open.count + close.count) % 3 === 0 && close.count % 3)
        continue;
      break;
    }
    const open = nodes[o];
    if (!open || !isMark(open)) continue;
    const n = open.count > 1 && close.count > 1 ? 2 : 1;
    const made: Node = {
      kind: open.char === "~" ? "strike" : n === 2 ? "strong" : "em",
      from: open.to - n,
      to: close.from + n,
      text: "",
      open: { from: open.to - n, to: open.to },
      close: { from: close.from, to: close.from + n },
      kids: nodes.slice(o + 1, c),
    };
    const less = (m: Mark, from: number, to: number): Mark[] =>
      m.count > n ? [{ ...m, from, to, count: m.count - n, text: m.char.repeat(m.count - n) }] : [];
    const before = less(open, open.from, open.to - n);
    const after = less(close, close.from + n, close.to);
    nodes = [...nodes.slice(0, o), ...before, made, ...after, ...nodes.slice(c + 1)];
    // What is left of the closing run may close another.
    c = o + before.length;
  }
  return tags(nodes);
}

const PAIRED =
  /^(a|abbr|b|code|del|em|i|ins|kbd|mark|q|s|samp|small|span|strong|sub|sup|tt|u|var|font|center|p|div)$/;
/** An opening and a closing tag around others. */
function tags(nodes: Node[]): Node[] {
  if (!nodes.some((n) => n.kind === "tag" && n.tag?.startsWith("/"))) return nodes;
  const out: Node[] = [];
  for (const n of nodes) {
    const name = n.kind === "tag" && n.tag?.startsWith("/") ? n.tag.slice(1) : "";
    let o = -1;
    if (PAIRED.test(name))
      for (let k = out.length - 1; k >= 0; k--)
        if (out[k]?.kind === "tag" && out[k]?.tag === name && !out[k]?.kids) {
          o = k;
          break;
        }
    const open = out[o];
    if (!open) {
      out.push(n);
      continue;
    }
    const kids = out.splice(o).slice(1);
    out.push({
      ...open,
      to: n.to,
      open: { from: open.from, to: open.to },
      close: { from: n.from, to: n.to },
      kids,
    });
  }
  return out;
}

/** The words of some nodes, without their marks. */
export const wordsOf = (nodes: Node[]): string =>
  nodes.map((n) => (n.kids ? wordsOf(n.kids) : n.kind === "break" ? " " : n.text)).join("");

/** One attribute of a tag. */
export const attr = (attrs: string | undefined, name: string): string | undefined => {
  const m = new RegExp(`(?:^|\\s)${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s"'>]+))`, "i").exec(
    attrs ?? "",
  );
  return m ? decoded(m[1] ?? m[2] ?? m[3] ?? "") : undefined;
};

/** The text of a block, and where each of its places stands in the whole. */
export function textOf(
  whole: string,
  b: { lines: Span[] },
): { text: string; at(i: number): number } {
  const starts: number[] = [];
  let text = "";
  for (const l of b.lines) {
    if (starts.length) text += "\n";
    starts.push(text.length);
    text += whole.slice(l.from, l.to);
  }
  return {
    text,
    at(i) {
      let lo = 0;
      let hi = starts.length - 1;
      while (lo < hi) {
        const m = (lo + hi + 1) >> 1;
        if ((starts[m] ?? 0) <= i) lo = m;
        else hi = m - 1;
      }
      return (b.lines[lo]?.from ?? 0) + i - (starts[lo] ?? 0);
    },
  };
}

/** The name a heading is linked by, as GitHub makes it. */
export const slugOf = (words: string) =>
  words
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .replace(/\s/g, "-");
