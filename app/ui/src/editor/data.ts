/**
 * JSON, YAML and properties as text: format, sort, and the path of the key at
 * the cursor. JSON is laid out anew from its own words, so numbers, escapes
 * and comments come through as they were written.
 */

/** Files laid out by the program itself: JSON here, XML and YAML in the daemon. */
export function layoutOf(path: string): "json" | "xml" | "yaml" | null {
  if (/\.(xml|xsd|xsl|xslt|wsdl|pom|fxml|jrxml|iml)$/i.test(path)) return "xml";
  const data = dataFormat(path);
  return data === "properties" ? null : data;
}

export type DataFormat = "json" | "yaml" | "properties";

export function dataFormat(path: string): DataFormat | null {
  if (/\.(json|avsc|jsonc|geojson|webmanifest)$/i.test(path)) return "json";
  if (/\.ya?ml$/i.test(path)) return "yaml";
  return /\.properties$/i.test(path) ? "properties" : null;
}

// ---- JSON ---------------------------------------------------------------

interface Entry {
  key: string | null;
  value: Value;
  /** Comments on the lines above it. */
  before: string[];
  /** A comment behind it on its line. */
  after: string;
  from: number;
  to: number;
}
type Value =
  { kind: "word"; text: string } | { kind: "list" | "object"; items: Entry[]; end: string[] };

const TOKEN = /\s+|\/\/[^\n]*|\/\*[\s\S]*?\*\/|"(?:[^"\\\n]|\\.)*"|[{}[\],:]|[^\s{}[\],:"/]+/gy;

class Bad extends Error {}

/** Reads JSON (comments and commas at the end allowed); throws where it is wrong. */
function parse(text: string): { value: Value; before: string[]; end: string[] } {
  const tokens: { t: string; at: number; line: boolean }[] = [];
  TOKEN.lastIndex = 0;
  let line = true;
  while (TOKEN.lastIndex < text.length) {
    const at = TOKEN.lastIndex;
    const m = TOKEN.exec(text);
    if (!m) throw new Bad(`line ${text.slice(0, at).split("\n").length}: ${text[at]} is not JSON`);
    if (/^\s/.test(m[0])) {
      line ||= m[0].includes("\n");
      continue;
    }
    tokens.push({ t: m[0], at, line });
    line = false;
  }
  let i = 0;
  const wrong = (what: string): never => {
    const at = tokens[i]?.at ?? text.length;
    throw new Bad(`line ${text.slice(0, at).split("\n").length}: ${what}`);
  };
  const isNote = (t?: string) => !!t && /^\/[/*]/.test(t);
  const notes = () => {
    const out: string[] = [];
    while (isNote(tokens[i]?.t)) out.push(tokens[i++]?.t ?? "");
    return out;
  };
  const read = (depth: number): Value => {
    const t = tokens[i]?.t;
    if (depth > 500) wrong("too deeply nested");
    if (t === "{" || t === "[") {
      i++;
      const object = t === "{";
      const items: Entry[] = [];
      for (;;) {
        const before = notes();
        const next = tokens[i];
        if (!next) return wrong(`the ${t} is not closed`);
        if (next.t === (object ? "}" : "]")) {
          i++;
          return { kind: object ? "object" : "list", items, end: before };
        }
        let key: string | null = null;
        if (object) {
          if (!next.t.startsWith('"')) wrong("a key in quotes is expected here");
          key = next.t;
          i++;
          if (tokens[i]?.t !== ":") wrong("a : is expected here");
          i++;
          before.push(...notes());
        }
        const value = read(depth + 1);
        const to = (tokens[i - 1]?.at ?? 0) + (tokens[i - 1]?.t.length ?? 0);
        const e: Entry = { key, value, before, after: "", from: next.at, to };
        items.push(e);
        const behind = () => {
          const n = tokens[i];
          const next = tokens[i + 1];
          // One with more behind it on the line belongs to what follows.
          if (n && isNote(n.t) && !n.line && !e.after && (!next || next.line || next.t === ",")) {
            e.after = n.t;
            i++;
          }
        };
        behind();
        if (tokens[i]?.t === ",") {
          i++;
          behind();
        } else {
          const rest = i;
          const more = notes();
          if (!tokens[i]) wrong(`the ${t} is not closed`);
          if (tokens[i]?.t !== (object ? "}" : "]")) wrong("a , is expected here");
          if (more.length) i = rest;
        }
      }
    }
    if (!t || /^[}\],:]$/.test(t)) return wrong("a value is expected here");
    if (!t.startsWith('"') && !/^(true|false|null|-?\d[\d.eE+-]*)$/.test(t))
      wrong(`${t} is not JSON`);
    i++;
    return { kind: "word", text: t };
  };
  const before = notes();
  const value = read(0);
  const end = notes();
  if (i < tokens.length) wrong("something is left after the end");
  return { value, before, end };
}

function print(v: Value, unit: string, pad: string, sort: boolean): string {
  if (v.kind === "word") return v.text;
  const [open, close] = v.kind === "object" ? "{}" : "[]";
  if (!v.items.length && !v.end.length) return `${open}${close}`;
  const inner = pad + unit;
  const items =
    sort && v.kind === "object"
      ? [...v.items].sort((a, b) => ((a.key ?? "") < (b.key ?? "") ? -1 : 1))
      : v.items;
  const lines = items.flatMap((e, i) => [
    ...e.before.map((c) => inner + c),
    `${inner}${e.key === null ? "" : `${e.key}: `}${print(e.value, unit, inner, sort)}${
      i < items.length - 1 ? "," : ""
    }${e.after ? ` ${e.after}` : ""}`,
  ]);
  return [open, ...lines, ...v.end.map((c) => inner + c), pad + close].join("\n");
}

/** JSON laid out with `unit`; its keys in order when wanted. Throws with the line that is wrong. */
export function formatJson(text: string, unit = "  ", sort = false): string {
  const p = parse(text);
  return `${[...p.before, print(p.value, unit, "", sort), ...p.end].join("\n")}\n`;
}

const word = (k: string) => /^[A-Za-z_$][\w$-]*$/.test(k);
const joined = (path: (string | number)[]) =>
  path
    .map((p, i) =>
      typeof p === "number" ? `[${p}]` : word(p) ? `${i ? "." : ""}${p}` : `[${JSON.stringify(p)}]`,
    )
    .join("");

function jsonPath(text: string, pos: number): (string | number)[] {
  const out: (string | number)[] = [];
  let v: Value | undefined = parse(text).value;
  while (v && v.kind !== "word") {
    const items: Entry[] = v.items;
    const at = items.findIndex((x) => x.from <= pos && pos <= x.to);
    const e: Entry | undefined = items[at];
    if (!e) break;
    out.push(e.key === null ? at : (JSON.parse(e.key) as string));
    v = e.value;
  }
  return out;
}

// ---- YAML and properties ------------------------------------------------

/** By indentation: enough for a path, without reading what the values say. */
function yamlPath(text: string, pos: number): (string | number)[] {
  const upto = text.slice(0, pos);
  const all = text.split("\n");
  const last = upto.split("\n").length - 1;
  /** Open levels: where each starts, its key, or its place in a list. */
  const open: { col: number; key?: string; at?: number }[] = [];
  let block = -1;
  for (let n = 0; n <= last; n++) {
    let line = all[n] ?? "";
    if (/^(---|\.\.\.)\s*$/.test(line)) {
      open.length = 0;
      continue;
    }
    if (!line.trim() || /^\s*#/.test(line)) continue;
    let col = line.length - line.trimStart().length;
    // Inside the text of a `|` or `>`.
    if (block >= 0 && col > block) continue;
    block = -1;
    line = line.trimStart();
    for (;;) {
      const dash = /^-(\s+|$)/.exec(line);
      if (!dash) break;
      let before = -1;
      while (open.length) {
        const top = open[open.length - 1];
        if (!top || top.col < col || (top.col === col && top.at === undefined)) break;
        if (top.col === col) before = top.at ?? -1;
        open.pop();
      }
      open.push({ col, at: before + 1 });
      col += dash[0].length;
      line = line.slice(dash[0].length);
    }
    const m = /^("(?:[^"\\]|\\.)*"|'(?:[^']|'')*'|[^\s#'"[{][^#]*?)\s*:(\s|$)(.*)$/.exec(line);
    if (!m?.[1]) continue;
    while ((open[open.length - 1]?.col ?? -1) >= col) open.pop();
    open.push({ col, key: m[1].replace(/^(["'])(.*)\1$/, "$2") });
    if (/^[|>][-+\d]*\s*(#.*)?$/.test(m[3] ?? "")) block = col;
  }
  return open.map((o) => o.key ?? o.at ?? 0);
}

/** Each entry with the comments above it; a line that ends with `\` goes on. */
function propertyBlocks(text: string): { key: string; lines: string[]; at: number }[] {
  const out: { key: string; lines: string[]; at: number }[] = [];
  let lines: string[] = [];
  let at = 0;
  let from = 0;
  const all = text.split("\n");
  for (let i = 0; i < all.length; i++) {
    let line = all[i] ?? "";
    lines.push(line);
    at += line.length + 1;
    if (!line.trim() || /^\s*[#!]/.test(line)) continue;
    const key = /^\s*((?:\\.|[^\s=:\\])*)/.exec(line)?.[1] ?? "";
    while (/(^|[^\\])(\\\\)*\\$/.test(line) && i + 1 < all.length) {
      line = all[++i] ?? "";
      lines.push(line);
      at += line.length + 1;
    }
    out.push({ key: key.replace(/\\(.)/g, "$1"), lines, at: from });
    lines = [];
    from = at;
  }
  if (lines.some((l) => l.trim())) out.push({ key: "\uffff", lines, at: from });
  return out;
}

/** Properties by key, each with its own comments; documents (`#---`) apart. */
export function sortProperties(text: string): string {
  const docs = text.split(/^(?=[#!]---\s*$)/m);
  return docs
    .map((d) => {
      const mark = /^[#!]---[^\n]*\n/.exec(d)?.[0] ?? "";
      const blocks = propertyBlocks(d.slice(mark.length));
      blocks.sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
      const body = blocks.map((b) => b.lines.join("\n").replace(/^\n+/, "")).join("\n");
      return `${mark}${body.replace(/\n+$/, "")}\n`;
    })
    .join("");
}

/** The path of the key at `pos` (`spring.datasource.url`), "" when there is none. */
export function keyPath(format: DataFormat, text: string, pos: number): string {
  try {
    if (format === "json") return joined(jsonPath(text, pos));
    if (format === "yaml") return joined(yamlPath(text, pos));
    const b = propertyBlocks(text).filter((x) => x.at <= pos && x.key !== "\uffff");
    return b.at(-1)?.key ?? "";
  } catch {
    return "";
  }
}
