/**
 * Reads what the Java server sends for a hover (a signature in a code fence,
 * then the Javadoc as Markdown) into parts the hover card can lay out.
 * Pure: no DOM, nothing from the server becomes HTML.
 */

export type Inline =
  { kind: "text" | "code" | "strong"; text: string } | { kind: "link"; text: string; uri: string };
export type DocBlock =
  | { kind: "para" | "item"; parts: Inline[] }
  | { kind: "code"; text: string }
  | { kind: "section"; title: string; items: { term?: string; parts: Inline[] }[] };

export interface Signature {
  /** What it is, as a word. */
  word: "method" | "constructor" | "type" | "field" | "variable" | "package";
  /** Package and enclosing types, apart so the package can be faded. */
  pkg: string;
  owner: string;
  /** Before the name: modifiers, type parameters, the type. */
  before: string;
  name: string;
  /** Parameters as written; null when it is not called. */
  params: { type: string; name: string }[] | null;
  /** After it: `throws …`, `= 3`. */
  after: string;
}

/** Splits at `sep` outside of <>, () and []. */
function split(s: string, sep: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let cur = "";
  for (const c of s) {
    if ("<([".includes(c)) depth++;
    if (">)]".includes(c)) depth--;
    if (c === sep && depth === 0) {
      out.push(cur);
      cur = "";
    } else cur += c;
  }
  out.push(cur);
  return out.map((x) => x.trim()).filter(Boolean);
}

/** `com.acme.Outer.Inner` → package and types, by the first capital. */
function owner(path: string): { pkg: string; owner: string } {
  const parts = path.split(".").filter(Boolean);
  const i = parts.findIndex((p) => /^[A-Z]/.test(p));
  if (i < 0) return { pkg: parts.join("."), owner: "" };
  return { pkg: parts.slice(0, i).join("."), owner: parts.slice(i).join(".") };
}

export function parseSignature(raw: string): Signature | null {
  let s = raw.replace(/\s+/g, " ").trim();
  if (!s) return null;
  // `Pay other - a.Pay.find(String, int)`: a local variable and where it lives.
  let home = "";
  const local = s.match(/^(.+?) - ([\w$.]+)(\(.*)?$/);
  if (local?.[1] && local[2]) {
    s = local[1];
    home = local[2];
  }
  const words = split(s, " ");
  const call = words.findIndex((w) => /^[\w$.]+\(/.test(w));
  if (call >= 0) {
    const w = words[call] ?? "";
    const open = w.indexOf("(");
    const path = w.slice(0, open);
    const dot = path.lastIndexOf(".");
    const name = path.slice(dot + 1);
    const o = owner(path.slice(0, Math.max(0, dot)));
    const params = split(w.slice(open + 1, w.lastIndexOf(")")), ",").map((p) => {
      const bits = split(p, " ");
      const last = bits.length > 1 ? (bits.pop() ?? "") : "";
      return { type: bits.join(" "), name: last };
    });
    return {
      word: o.owner.split(".").pop() === name ? "constructor" : "method",
      ...o,
      before: words.slice(0, call).join(" "),
      name,
      params,
      after: words.slice(call + 1).join(" "),
    };
  }
  const eq = words.indexOf("=");
  const head = eq < 0 ? words : words.slice(0, eq);
  const after = eq < 0 ? "" : words.slice(eq).join(" ");
  const last = head.at(-1) ?? "";
  const plain = last.replace(/<.*$/, "");
  const dot = plain.lastIndexOf(".");
  const name = last.slice(dot + 1);
  if (head.length === 1) {
    const isType = /^[A-Z]/.test(name);
    if (!isType)
      return { word: "package", pkg: "", owner: "", before: "", name: last, params: null, after };
    return {
      word: "type",
      ...owner(plain.slice(0, Math.max(0, dot))),
      before: "",
      name,
      params: null,
      after,
    };
  }
  return {
    word: home ? "variable" : "field",
    ...owner(home || plain.slice(0, Math.max(0, dot))),
    before: head.slice(0, -1).join(" "),
    name,
    params: null,
    after,
  };
}

const bare = (s: string) => s.replace(/\\([\\`*_{}[\]()#+\-.!<>~|&])/g, "$1");

export function inline(md: string): Inline[] {
  const out: Inline[] = [];
  const re =
    /`([^`]+)`|\[((?:\\.|[^\]\\])+)\]\(([^)\s]*)\)|\*\*((?:\\.|[^*\\])+)\*\*|(?<![\w\\])[*_]((?:\\.|[^*_\\])+)[*_](?!\w)/g;
  let at = 0;
  const text = (t: string) => {
    if (t) out.push({ kind: "text", text: bare(t) });
  };
  for (const m of md.matchAll(re)) {
    text(md.slice(at, m.index));
    if (m[1] !== undefined) out.push({ kind: "code", text: m[1] });
    else if (m[2] !== undefined)
      out.push({ kind: "link", text: bare(m[2].replace(/`/g, "")), uri: m[3] ?? "" });
    else if (m[4] !== undefined) out.push({ kind: "strong", text: bare(m[4]) });
    else text(m[5] ?? "");
    at = (m.index ?? 0) + m[0].length;
  }
  text(md.slice(at));
  return out;
}

/** A tag's entry: `**phase** the phase` or `[Error](uri) \- when broken`. */
function entry(md: string): { term?: string; parts: Inline[] } {
  const m =
    md.match(/^\*\*((?:\\.|[^*\\])+)\*\*\s*(.*)$/s) ??
    md.match(/^\[([^\]]+)\]\([^)\s]*\)\s*(.*)$/s);
  if (!m?.[1]) return { parts: inline(md) };
  return { term: bare(m[1]), parts: inline((m[2] ?? "").replace(/^\\?-\s*/, "")) };
}

export function docBlocks(md: string): DocBlock[] {
  const out: DocBlock[] = [];
  let para: string[] = [];
  let section: { title: string; raw: string[] } | null = null;
  let item: string | null = null;
  const endPara = () => {
    if (para.length) out.push({ kind: "para", parts: inline(para.join(" ")) });
    para = [];
  };
  const endItem = () => {
    if (item !== null) out.push({ kind: "item", parts: inline(item) });
    item = null;
  };
  const endSection = () => {
    if (section) out.push({ kind: "section", title: section.title, items: section.raw.map(entry) });
    section = null;
  };
  const code = (t: string) => {
    const last = out.at(-1);
    if (last?.kind === "code") last.text += `\n${t}`;
    else out.push({ kind: "code", text: t });
  };
  let fenced = false;
  for (const line of md.split(/\r?\n/)) {
    if (/^\s*```/.test(line)) {
      endPara();
      endItem();
      endSection();
      fenced = !fenced;
      if (fenced) out.push({ kind: "code", text: "" });
      continue;
    }
    if (fenced) {
      const last = out.at(-1);
      if (last?.kind === "code") last.text += (last.text ? "\n" : "") + line;
      continue;
    }
    const tag = line.match(/^ {0,3}\*\s+\*\*(.+?):\*\*\s*$/);
    if (tag?.[1]) {
      endPara();
      endItem();
      endSection();
      section = { title: bare(tag[1]), raw: [] };
      continue;
    }
    const li = line.match(/^(\s*)\*\s+(.*)$/);
    if (section && li && (li[1]?.length ?? 0) >= 4) {
      section.raw.push(li[2] ?? "");
      continue;
    }
    if (!line.trim()) {
      endPara();
      continue;
    }
    if (section && /^\s{4,}/.test(line) && section.raw.length) {
      section.raw[section.raw.length - 1] += ` ${line.trim()}`;
      continue;
    }
    endSection();
    const quote = line.match(/^>\s?(.*)$/);
    if (quote) {
      endPara();
      endItem();
      code((quote[1] ?? "").replace(/^ {4}/, ""));
      continue;
    }
    if (li) {
      endPara();
      endItem();
      item = li[2] ?? "";
      continue;
    }
    if (item !== null) item += ` ${line.trim()}`;
    else para.push(line.trim());
  }
  endPara();
  endItem();
  endSection();
  return out;
}

export interface HoverParts {
  signature: Signature | null;
  blocks: DocBlock[];
}

export function parseHover(text: string): HoverParts {
  const m = text.match(/^\s*```\w*\n([\s\S]*?)\n?```\s*([\s\S]*)$/);
  if (!m) return { signature: null, blocks: docBlocks(text) };
  return { signature: parseSignature(m[1] ?? ""), blocks: docBlocks(m[2] ?? "") };
}

export interface Tok {
  text: string;
  cls: string;
}
const WORDS =
  /^(void|int|long|short|byte|char|float|double|boolean|extends|super|throws|final|static|abstract|default|public|private|protected|null|true|false|var|return|new|if|else|for|while|switch|case|throw|try|catch|finally|this|import|package|class|interface|enum|record|implements|instanceof|do|val|fun|override|suspend|break|continue|synchronized)$/;

/** Colours a piece of a Java signature with the theme's tokens. */
export function tokens(code: string): Tok[] {
  return (code.match(/"(?:\\.|[^"])*"|'[^']*'|@?[\w$]+|\s+|[^\w\s$]/g) ?? []).map((text) => ({
    text,
    cls: WORDS.test(text)
      ? "t-keyword"
      : /^["']/.test(text)
        ? "t-string"
        : /^\d/.test(text)
          ? "t-number"
          : /^@/.test(text)
            ? "t-annot"
            : /^[A-Z]/.test(text)
              ? "t-type"
              : "",
  }));
}

/** Colours one line of code, its comment and calls included, without knowing the file. */
export function lineTokens(line: string): Tok[] {
  const note = line.match(/^\s*(\/\*|\*)|\/\/(?=(?:[^"]*"[^"]*")*[^"]*$)/);
  const code = note ? line.slice(0, note.index) : line;
  const list = tokens(code);
  const out = list.map((t, i) =>
    !t.cls && /^[\w$]+$/.test(t.text) && list[i + 1]?.text === "(" ? { ...t, cls: "t-fn" } : t,
  );
  if (code.length < line.length) out.push({ text: line.slice(code.length), cls: "t-comment" });
  return out;
}
