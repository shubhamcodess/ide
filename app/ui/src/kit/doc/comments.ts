/** Comments of Java, Kotlin, Groovy and Scala: where they are, and what they say (ADR-0068). */
import { decoded, type Span, textOf } from "./read";

export interface Comment extends Span {
  kind: "doc" | "block" | "line";
}

// Texts first, so that `//` in an address is none. `${}` in Kotlin may hold texts of its own.
const FIND =
  /"""[\s\S]*?"""|'''[\s\S]*?'''|"(?:[^"\\\n$]|\\.|\$\{(?:[^{}"\n]|"(?:[^"\\\n]|\\.)*")*\}|\$(?!\{))*"|'(?:[^'\\\n]|\\.)*'|\/\*[\s\S]*?\*\/|\/\/[^\n]*/g;

export function commentsOf(text: string): Comment[] {
  const out: Comment[] = [];
  for (const m of text.matchAll(FIND)) {
    const t = m[0];
    if (t[0] !== "/") continue;
    const kind = t[1] === "/" ? "line" : /^\/\*\*[^*/]/.test(t) ? "doc" : "block";
    out.push({ from: m.index, to: m.index + t.length, kind });
  }
  return out;
}

/** `//` that says something, and is not code put aside, a ruler or a word for a tool. */
export function isProse(line: string): boolean {
  const t = line.replace(/^\/\/+/, "").trim();
  if (!/[\p{L}]{2}/u.test(t) || line.startsWith("///")) return false;
  if (
    /^(?:noinspection|region|endregion|#region|<editor-fold|<\/editor-fold|language=|@formatter|CHECKSTYLE|NOSONAR|spotless|ktlint|detekt)/i.test(
      t,
    )
  )
    return false;
  if (
    /[;{}]$|^[}\])]|^(?:import|package|return|val|var|fun|if|for|while|public|private|protected|@\w+)\b.*[(){}=;]|^@\w+(?:\(.*\))?$|^[\w.]+\(.*\)$|^\w[\w.<>[\]]* \w+ = |\s[=!]=\s|->$|&&|\|\|/.test(
      t,
    )
  )
    return false;
  return true;
}

export interface Row {
  label: string;
  items: { name?: string; text: string }[];
}
export interface Doc {
  /** Markdown; a link `sym:12` leads to what is named at place 12 of the comment. */
  body: string;
  /** Said by `@deprecated`. */
  deprecated?: string;
  rows: Row[];
  /** Drawn as it is written: a picture made of characters, or columns. */
  raw?: boolean;
}

const LABELS: Record<string, string> = {
  param: "Parameters",
  property: "Properties",
  return: "Returns",
  returns: "Returns",
  throws: "Throws",
  exception: "Throws",
  see: "See",
  since: "Since",
  author: "Author",
  version: "Version",
  receiver: "Receiver",
  constructor: "Constructor",
  sample: "Sample",
  apinote: "API note",
  implspec: "Must do",
  implnote: "How it works",
  suppress: "Hidden",
};
const ORDER = ["Parameters", "Properties", "Receiver", "Returns", "Throws"];

/** What a whole comment says, `/**` and all. */
export function docOf(raw: string, kotlin: boolean): Doc {
  const lines: Span[] = [];
  const inner = /\s*\**\/$/.exec(raw);
  const stop = inner && inner.index > 2 ? inner.index : raw.length;
  for (let at = 0, first = true; at <= stop; first = false) {
    const n = raw.indexOf("\n", at);
    const to = n < 0 || n > stop ? stop : n;
    const lead = (first ? /^\/\*+[ \t]?/ : /^[ \t]*(?:\*+(?!\/)[ \t]?)?/).exec(raw.slice(at, to));
    lines.push({ from: Math.min(to, at + (lead?.[0].length ?? 0)), to });
    at = to + 1;
  }
  const { text, at } = textOf(raw, { lines });
  // An ordinary comment says nothing by its indent, and has no tags.
  if (!raw.startsWith("/**")) {
    const drawn = /\S {3,}\S|^[ \t]*[-=|+*]{4,}/m.test(text);
    return { body: drawn ? text : text.replace(/^[ \t]+/gm, "").trim(), rows: [], raw: drawn };
  }
  // Cut at `@tag` that starts a line, outside code.
  const cuts: { tag: string; from: number; start: number }[] = [{ tag: "", from: 0, start: 0 }];
  let code = false;
  let pos = 0;
  for (const l of text.split("\n")) {
    if (/^\s*(?:```|~~~)/.test(l)) code = !code;
    if (/<pre\b/i.test(l)) code = true;
    const m = code ? null : /^\s*@(\w+)[ \t]*/.exec(l);
    if (m?.[1]) cuts.push({ tag: m[1], from: pos + m[0].length, start: pos });
    if (/<\/pre>/i.test(l)) code = false;
    pos += l.length + 1;
  }
  const part = (from: number, to: number) =>
    said(text.slice(from, to), (i) => at(from + i), kotlin);
  const doc: Doc = { body: "", rows: [] };
  const rows = new Map<string, Row>();
  cuts.forEach((c, i) => {
    const to = cuts[i + 1]?.start ?? text.length;
    if (!c.tag) {
      doc.body = part(0, to);
      if (!cuts[1] && /\S {3,}\S|^[ \t]*[-=|+*]{4,}/m.test(text) && !/<\w+>|```/.test(text))
        doc.raw = true;
      return;
    }
    const tag = c.tag.toLowerCase();
    if (tag === "deprecated") {
      doc.deprecated = part(c.from, to);
      return;
    }
    const label = LABELS[tag] ?? c.tag.replace(/^./, (x) => x.toUpperCase());
    let row = rows.get(label);
    if (!row) {
      row = { label, items: [] };
      rows.set(label, row);
    }
    let from = c.from;
    let name: string | undefined;
    if (/^(?:param|property|throws|exception)$/.test(tag)) {
      const m = /^(\[?<?[\w.$]+>?\]?)\s*(?:[-–:]\s+)?/.exec(text.slice(from, to));
      if (m?.[1]) {
        const word = m[1].replace(/[[\]]/g, "");
        name =
          tag === "param" || tag === "property"
            ? word
            : symbol(word, at(from + m[1].indexOf(word)));
        from += m[0].length;
      }
    }
    if (tag === "see" || tag === "sample") {
      const rest = text.slice(from, to).trim();
      if (/^[\w.$#[\]]+(?:\([^)]*\))?(?:\s|$)/.test(rest)) {
        const ref = REF.exec(text.slice(from, to))?.[0] ?? rest;
        row.items.push({
          text: `${symbol(ref, at(from) + spot(ref))} ${rest.slice(ref.length).trim()}`.trim(),
        });
        return;
      }
    }
    const t = part(from, to).trim();
    row.items.push(name === undefined ? { text: t } : { name, text: t });
  });
  doc.rows = [...rows.values()].sort((a, b) => rank(a) - rank(b));
  return doc;
}
const rank = (r: Row) => (ORDER.includes(r.label) ? ORDER.indexOf(r.label) : 9);

const REF = /^\[?[\w.$#/]*(?:\([^)]*\))?(?:\[\])*\]?/;
/** Where in `a.b.Type#name(…)` the name stands that it is about. */
const spot = (ref: string) => {
  const head = ref.split("(")[0] ?? "";
  return Math.max(head.lastIndexOf("."), head.lastIndexOf("#"), head.lastIndexOf("[")) + 1;
};
const symbol = (ref: string, at: number, label = "") => {
  const words =
    label ||
    ref
      .replace(/[[\]]/g, "")
      .replace(/^#/, "")
      .replace(/#/g, ".")
      .replace(/\b(?:[a-z_]\w*\.)+(?=[A-Z])/g, "");
  return `[\`${words.replace(/`/g, "")}\`](sym:${at})`;
};

/** A piece of Javadoc or KDoc as Markdown. */
function said(text: string, at: (i: number) => number, kotlin: boolean): string {
  const held: string[] = [];
  const hold = (s: string) => `\uE000${held.push(s) - 1}\uE001`;
  const fence = (code: string, lang: string) => {
    const lines = decoded(code.replace(/<\/?[a-z][^<>]*>/gi, ""))
      .replace(/^[ \t]*\n|\s+$/g, "")
      .split("\n");
    const indent = Math.min(
      ...lines.filter((l) => l.trim()).map((l) => /^\s*/.exec(l)?.[0].length ?? 0),
      99,
    );
    return `\n\n${hold(`\`\`\`\`${lang}\n${lines.map((l) => l.slice(indent)).join("\n")}\n\`\`\`\``)}\n\n`;
  };
  // One pass over what must keep its place: code, `{@…}`, and names in brackets.
  let out = "";
  let i = 0;
  const NEXT =
    /<pre\b[^>]*>([\s\S]*?)(?:<\/pre>|$)|\{@(\w+)|(?:^|\n)[ \t]*(```+|~~~+)[\s\S]*?(?:\n[ \t]*\3|$)|`[^`\n]+`|\[([^\]\n]+)\](?:\[([^\]\n]+)\])?(?![(:])/gi;
  for (;;) {
    NEXT.lastIndex = i;
    const m = NEXT.exec(text);
    if (!m) break;
    out += text.slice(i, m.index);
    i = m.index + (m[0].length || 1);
    if (m[1] !== undefined) {
      const c = /^\s*\{@(?:code|literal)\s?([\s\S]*)\}\s*$/.exec(m[1]);
      out += fence(c?.[1] ?? m[1], "java");
    } else if (m[2]) {
      let deep = 1;
      let e = i;
      for (; e < text.length && deep; e++) deep += text[e] === "{" ? 1 : text[e] === "}" ? -1 : 0;
      const body = text.slice(i, deep ? e : e - 1);
      const from = i + (/^\s*/.exec(body)?.[0].length ?? 0);
      i = e;
      const tag = m[2].toLowerCase();
      const words = body.trim();
      if (tag === "snippet") out += fence(words.replace(/^[^\n]*:[ \t]*\n/, ""), "java");
      else if (tag === "code" || tag === "value")
        out += hold(code(words.replace(/\s+/g, " ") || "value"));
      else if (tag === "literal") out += hold(words.replace(/[\\`*_[\]<&]/g, "\\$&"));
      else if (tag === "link" || tag === "linkplain") {
        const ref = REF.exec(words)?.[0] ?? words;
        out += hold(
          symbol(ref, at(from + spot(ref)), words.slice(ref.length).trim().replace(/\s+/g, " ")),
        );
      } else if (tag === "inheritdoc") out += "*(text of what it overrides)*";
      else if (tag !== "docroot") out += words;
    } else if (m[4] !== undefined) {
      const ref = m[5] ?? m[4];
      const from = m.index + 1 + (m[5] === undefined ? 0 : m[4].length + 2);
      out +=
        kotlin && /^[\w.]+$/.test(ref)
          ? hold(symbol(ref, at(from + spot(ref)), m[5] === undefined ? "" : m[4]))
          : m[0];
    } else out += hold(m[0]);
  }
  out += text.slice(i);
  if (!kotlin || /<(?:p|ul|ol|li)\b/i.test(out)) out = fromHtml(out);
  // What was held may hold what was held before.
  for (let n = 0; n < 4 && out.includes("\uE000"); n++)
    out = out.replace(/\uE000(\d+)\uE001/g, (_, k) => held[Number(k)] ?? "");
  return out.trim();
}

function code(words: string) {
  const ticks = words.includes("`") ? "``" : "`";
  return ticks.length > 1 ? `${ticks} ${words} ${ticks}` : `${ticks}${words}${ticks}`;
}

/** The tags Javadoc is written with, as Markdown; tables stay tags. */
function fromHtml(html: string): string {
  const lists: { ordered: boolean; n: number }[] = [];
  return html
    .replace(/<(table|dl)\b[\s\S]*?<\/\1>/gi, (t) => `\n\n${t.replace(/\n\s*\n/g, "\n")}\n\n`)
    .replace(/^[ \t]+/gm, "")
    .replace(
      /<(\/?)(p|ul|ol|li|h[1-6]|hr|blockquote)\b[^>]*>[ \t]*\n?/gi,
      (_, end: string, name: string) => {
        const tag = name.toLowerCase();
        if (tag === "ul" || tag === "ol") {
          if (end) lists.pop();
          else lists.push({ ordered: tag === "ol", n: 0 });
          return lists.length ? "\n" : "\n\n";
        }
        const at = lists.at(-1);
        if (tag === "li") {
          if (end) return "\n";
          if (at) at.n++;
          return `\n${"   ".repeat(Math.max(0, lists.length - 1))}${at?.ordered ? `${at.n}.` : "-"} `;
        }
        if (tag[0] === "h" && tag !== "hr") return end ? "\n\n" : "\n\n#### ";
        if (tag === "hr") return "\n\n---\n\n";
        // A paragraph inside an item goes on in it.
        return at ? " " : "\n\n";
      },
    );
}
