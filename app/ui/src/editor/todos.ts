/**
 * What the code says is still to do: which words count, where they count
 * (in a comment, or a call of Kotlin's `TODO()`), and what is said after them.
 */
import { createSignal } from "solid-js";
import type { FileMatches } from "./find";

export const USUAL_MARKS = ["TODO", "FIXME", "HACK", "XXX"];
const KEPT = "ui.todo.marks";

/** The words as one writes them in the settings: apart by commas or spaces. */
export function marksFrom(said: unknown): string[] {
  const list = typeof said === "string" ? said.split(/[\s,]+/) : Array.isArray(said) ? said : [];
  const out = new Set<string>();
  for (const m of list) if (typeof m === "string" && /^@?[\w-]{2,30}$/.test(m)) out.add(m);
  return [...out].slice(0, 12);
}
function first(): string[] {
  try {
    const kept = marksFrom(JSON.parse(localStorage.getItem(KEPT) ?? "null"));
    return kept.length ? kept : USUAL_MARKS;
  } catch {
    return USUAL_MARKS;
  }
}
const [marks, setSignal] = createSignal<string[]>(first());

export { marks };
export function setMarks(list: string[]) {
  setSignal(list.length ? list : USUAL_MARKS);
  localStorage.setItem(KEPT, JSON.stringify(marks()));
}

/** For the search and for a line alike; longer words first, so that none hides another. */
export const markPattern = (list: string[]) =>
  `(?:${[...list]
    .sort((a, b) => b.length - a.length)
    .map((m) => `${/^\w/.test(m) ? "\\b" : ""}${m}${/\w$/.test(m) ? "\\b" : ""}`)
    .join("|")})`;

export interface Todo {
  kind: string;
  text: string;
  /** Who is named: `TODO(sam)` or `TODO @sam`. */
  who: string;
  /** Both from 1. */
  line: number;
  col: number;
}

const PROSE = /\.(md|markdown|mdx|txt|adoc|asciidoc|rst)$/i;
const HASH =
  /(\.(ya?ml|properties|toml|sh|bash|zsh|fish|py|rb|pl|tf|hcl|conf|cfg|env|ps1|graphqls?|dockerfile)|(^|\/)(\.[^/.]+|(Docker|Make|Jenkins|Vagrant|Gem|Rake)file[^/]*))$/i;
const TAGS = /\.(xml|html?|xhtml|svg|vue|svelte|jsp|ftl|xsd|xsl|wsdl)$/i;
const DASHES = /\.(sql|lua|hs)$/i;

/** Behind something that begins a comment, and not one inside a text. */
function inComment(before: string, path: string): boolean {
  // Further into a line of a comment with stars.
  if (/^\s*\*\s/.test(before) && !HASH.test(path)) return true;
  const begins = HASH.test(path)
    ? /(?:^|\s)[#;]|(?<!:)\/\/|\/\*/g
    : DASHES.test(path)
      ? /--|\/\*|#/g
      : TAGS.test(path)
        ? /<!--|<%--|\/\*|(?<!:)\/\//g
        : /\.\w+$/.test(path)
          ? /(?<!:)\/\/|\/\*|<!--/g
          : /(?<!:)\/\/|\/\*|<!--|#/g;
  for (const m of before.matchAll(begins)) {
    const quotes = before.slice(0, m.index).replace(/\\./g, "").match(/"/g)?.length ?? 0;
    if (quotes % 2 === 0) return true;
  }
  return false;
}
/** A line of a comment that began further up: the word is the first in it. */
function opensLine(before: string, after: string, path: string): boolean {
  if (HASH.test(path) && !/\.(py|rb)$/i.test(path)) return false;
  return (
    /^\s*(\*+\s*|[-+]\s+|\d+\.\s+)?$/.test(before) &&
    // A name of the code: a constant, a call, something assigned or sent on.
    !/^\s*([=,;).[{<]|$|\(\s*["')]|\([^)]*\)\s*[;,{])/.test(after)
  );
}

/** What a line of a file has still to do; none when the word only happens to be in it. */
export function todoIn(line: string, path: string, list = marks()): Omit<Todo, "line"> | null {
  for (const m of line.matchAll(new RegExp(markPattern(list), "g"))) {
    const before = line.slice(0, m.index);
    let rest = line.slice(m.index + m[0].length);
    const call = m[0] === "TODO" && /\.kts?$/i.test(path) && /^\s*\(/.test(rest);
    const said = inComment(before, path);
    if (!said && call) {
      if ((before.match(/"/g)?.length ?? 0) % 2 || /\bfun\s+$/.test(before)) continue;
      const words = /^\s*\(\s*(?:reason\s*=\s*)?"((?:[^"\\]|\\.)*)"/.exec(rest)?.[1] ?? "";
      return { kind: m[0], text: words, who: "", col: m.index + 1 };
    }
    if (!said && !PROSE.test(path) && !opensLine(before, rest, path)) continue;
    let who = "";
    rest = rest.replace(/^\s*(?:\(\s*@?([^()]{1,60}?)\s*\)|@([\w.-]+))/, (_, a, b) => {
      who = a ?? b;
      return "";
    });
    const text = rest
      .replace(/\s*(\*\/|--%?>|\*\))\s*$/, "")
      .replace(/^\s*[:\-–]?\s*/, "")
      .trim();
    return { kind: m[0], text, who, col: m.index + 1 };
  }
  return null;
}

export interface TodoFile {
  root: string;
  path: string;
  todos: Todo[];
}
/** The files of a search with what is to do in each; one for each line. */
export function todosOf(files: FileMatches[], list = marks()): TodoFile[] {
  const out: TodoFile[] = [];
  for (const f of files) {
    const todos: Todo[] = [];
    let last = -1;
    for (const m of f.matches) {
      if (m.line === last) continue;
      last = m.line;
      const t = todoIn(m.text, f.path, list);
      if (t) todos.push({ ...t, line: m.line + 1 });
    }
    if (todos.length) out.push({ root: f.root, path: f.path, todos });
  }
  return out;
}
