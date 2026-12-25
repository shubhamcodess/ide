/**
 * Templates at work: offered while one types, expanded with Tab, chosen from a
 * list, put behind a value (`users.for`) or around lines. What is known of the
 * code around comes from the daemon's syntax tree, so all of it works before a
 * language server is ready, and without one.
 */
import {
  acceptCompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
  completionStatus,
  selectedCompletionIndex,
  snippet,
} from "@codemirror/autocomplete";
import type { EditorState } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { notify } from "../core/notify";
import { openPicker, type PickItem } from "../core/palette";
import { call } from "../core/rpc";
import type { OutlineItem, Pos, Range } from "./doc";
import { type HandsOn, statementLines } from "./hands";
import {
  type Around,
  aroundsFor,
  aroundText,
  BEHIND,
  type Behind,
  behindText,
  filled,
  importsToAdd,
  langOfPath,
  literal,
  nameFor,
  type Template,
  wordsFor,
} from "./templates";

export interface CodeHere extends HandsOn {
  root: string;
  path: string;
  /** Inside a text or a comment, where words mean nothing. */
  inText(at: number): boolean;
  /** What the language server says about a place. */
  hover(p: Pos): Promise<string | null>;
}

const at = (state: EditorState, p: Pos) => {
  const line = state.doc.line(Math.min(p.line + 1, state.doc.lines));
  return line.from + Math.min(p.col, line.length);
};
const leadOf = (state: EditorState, pos: number) =>
  /^[\t ]*/.exec(state.doc.lineAt(pos).text)?.[0] ?? "";
/** Lines after the first without the indent of the line they began on: the template adds it. */
const flush = (text: string, lead: string) =>
  text
    .split("\n")
    .map((l, i) => (i && l.startsWith(lead) ? l.slice(lead.length) : l))
    .join("\n");

// --- where one is --------------------------------------------------------------

const BODY = /^(method|constructor|function|fun)$/;
/** The class and the method around a line, by the structure of the file. */
export function whereIs(list: OutlineItem[], line: number) {
  let type: OutlineItem | undefined;
  let method: OutlineItem | undefined;
  for (let items = list; ; ) {
    const o = items.find(
      (x) => !x.generated && x.range.start.line <= line && x.range.end.line >= line,
    );
    if (!o) return { type, method };
    if (BODY.test(o.kind)) method = o;
    else if (/class|interface|enum|record|object|annotation/.test(o.kind)) {
      type = o;
      method = undefined;
    }
    items = o.children ?? [];
  }
}
/** `(Map<String, Long> limits, int max)` → limits, max; Kotlin writes the name first. */
export function paramNames(detail: string | undefined, kotlin: boolean): string[] {
  const inner = /^\((.*)\)/s.exec(detail ?? "")?.[1] ?? "";
  const parts: string[] = [];
  let depth = 0;
  let from = 0;
  for (let i = 0; i <= inner.length; i++) {
    const c = inner[i];
    if (c && "<([{".includes(c)) depth++;
    else if (c && ">)]}".includes(c) && inner[i - 1] !== "-") depth--;
    if (i === inner.length || (c === "," && !depth)) {
      parts.push(inner.slice(from, i).trim());
      from = i + 1;
    }
  }
  return parts.flatMap((p) => {
    const name = kotlin ? /(?:^|\s)(\w+)\s*:/.exec(p)?.[1] : /([\w$]+)\s*(?:\[\])*$/.exec(p)?.[1];
    return name ? [name] : [];
  });
}

function known(here: CodeHere, line: number): Record<string, string> {
  const kotlin = langOfPath(here.path) === "kotlin";
  const { type, method } = whereIs(here.outline(), line);
  const file =
    here.path
      .split("/")
      .pop()
      ?.replace(/\.\w+$/, "") ?? "";
  const names = paramNames(method?.detail, kotlin);
  const params = names.length
    ? kotlin
      ? `"${names.map((n) => `${n} = $${n}`).join(", ")}"`
      : names.map((n, i) => `"${i ? ", " : ""}${n} = " + ${n}`).join(" + ")
    : '""';
  return { CLASS: type?.name ?? file, METHOD: method?.name ?? "", PARAMS: params };
}

/** Whether a word means something where it was typed. */
export function fits(
  t: Template,
  before: string,
  where: "statement" | "member" | "top",
  kotlin: boolean,
) {
  if (/[.@:\\\w$"'`]$/.test(before)) return false;
  if (t.at === "any" || !t.at) return true;
  const starts = /(^|[;{}])\s*$/.test(before);
  if (t.at === "member") return starts && where !== "statement" && (where === "member" || kotlin);
  return where === "statement" && (starts || /(->|\)|\belse|\bdo)\s*$/.test(before));
}
function spotOf(here: CodeHere, line: number) {
  const w = whereIs(here.outline(), line);
  return w.method ? "statement" : w.type ? "member" : "top";
}

// --- Java before `var` ------------------------------------------------------------

const levels = new Map<string, Promise<number>>();
/** The Java version a repository is written for; a new one when it does not say. */
const levelOf = (root: string) => {
  let l = levels.get(root);
  if (!l) {
    l = call<{ requirement?: { major?: number } | null }>("jdk.for_repo", { path: root })
      .then((r) => r.requirement?.major ?? 99)
      .catch(() => 99);
    levels.set(root, l);
    // The build file may say another one later.
    setTimeout(() => levels.delete(root), 60_000);
  }
  return l;
};
/** `List<User> com.acme.Repo.all()` → `List<User>`, for the name one asked about. */
export function typeFrom(hover: string | null, name: string): string | null {
  const line = (hover ?? "").split("\n").find((l) => l.trim() && !l.startsWith("```"));
  const m = new RegExp(
    `^\\s*(?:[a-z]+\\s+)*?([\\w.<>,?&\\[\\] ]+?)\\s+[\\w.$<>]*\\b${name}\\b`,
  ).exec(line ?? "");
  const type = m?.[1]?.replace(/\b(?:\w+\.)+(?=\w)/g, "").trim();
  return type && !/^(void|class|interface|enum|record)$/.test(type) ? type : null;
}
/** The type a name was declared with, closest before a place: `List<User> users =`. */
export function declaredAs(before: string, name: string): string | null {
  const found = [
    ...before.matchAll(
      new RegExp(
        `([\\w.]+(?:<[\\w.<>,?&\\[\\] ]*>)?(?:\\[\\])*)\\s+${name.replace(/\$/g, "\\$")}\\s*[=;,):]`,
        "g",
      ),
    ),
  ]
    .map((m) => m[1] ?? "")
    .filter((t) => !/^(return|new|throw|case|else|var|import|package|final)$/.test(t));
  return found.at(-1) ?? null;
}
export const elementOf = (type: string | null) =>
  /^(.+)\[\]$/.exec(type ?? "")?.[1] ?? /<([^<>,]+(?:<.*>)?)>$/.exec(type ?? "")?.[1] ?? null;

/** Before Java 10 there is no `var`: the type is written, or asked for. */
async function withTypes(text: string, here: CodeHere, state: EditorState, value?: Value) {
  if (langOfPath(here.path) !== "java" || !/\bvar /.test(text)) return text;
  if ((await levelOf(here.root)) >= 10) return text;
  let type: string | null = null;
  if (value) {
    const said = state.sliceDoc(value.from, value.to);
    type = /^new\s+([\w.]+(?:<.*?>)?)/.exec(said)?.[1] ?? (/^"/.test(said) ? "String" : null);
    const name = /([\w$]+)(?:\([^()]*\))?$/.exec(said);
    if (!type && name?.[1]) {
      const p = value.from + name.index;
      const line = state.doc.lineAt(p);
      // A word such as `for` behind it leaves the server without an answer.
      const plain = said === name[1] ? declaredAs(state.sliceDoc(0, value.from), said) : null;
      type =
        plain ??
        typeFrom(
          await here.hover({ line: line.number - 1, col: p - line.from }).catch(() => null),
          name[1],
        );
    }
    if (/for \(var /.test(text)) type = elementOf(type);
  }
  // biome-ignore lint/suspicious/noTemplateCurlyInString: a place to fill in.
  return text.replace(/\b(final )?var /, (_all, fin) => `${fin ?? ""}${type ?? "${Type}"} `);
}

// --- putting one in -----------------------------------------------------------------

interface Put {
  from: number;
  to: number;
  text: string;
  imports?: string[];
  /** Lines of the text that were empty: they stay so. */
  empty?: number[];
}
function put(view: EditorView, p: Put, picked: Completion | null = null) {
  const lang = langOfPath(here(view)?.path ?? "");
  const add = p.imports && lang ? importsToAdd(view.state.doc.toString(), p.imports, lang) : null;
  let by = 0;
  if (add && add.at <= p.from) {
    view.dispatch({ changes: { from: add.at, insert: add.insert }, userEvent: "input.complete" });
    by = add.insert.length;
  }
  const from = p.from + by;
  // The cursor decides what is replaced; it may have moved on.
  view.dispatch({ selection: { anchor: p.to + by } });
  snippet(p.text)(view, picked, from, p.to + by);
  const first = view.state.doc.lineAt(from).number;
  const blank = (p.empty ?? []).flatMap((n) => {
    const l = view.state.doc.line(first + n);
    return l.text && !l.text.trim() ? [{ from: l.from, to: l.to }] : [];
  });
  if (blank.length) view.dispatch({ changes: blank, userEvent: "input.complete" });
}

const heres = new WeakMap<EditorView, CodeHere>();
const here = (view: EditorView) => heres.get(view);
/** An editor takes part with what is known of its code. */
export const templatesIn = (view: EditorView, h: CodeHere) => void heres.set(view, h);

async function putWord(
  view: EditorView,
  h: CodeHere,
  t: Template,
  from: number,
  to: number,
  c: Completion | null,
) {
  const { state } = view;
  const line = state.doc.lineAt(from).number - 1;
  const text = await withTypes(filled(t.text, known(h, line)), h, state);
  if (view.state.doc !== state.doc) return;
  put(view, { from, to, text, imports: t.imports }, c);
}

// --- behind a value ---------------------------------------------------------------------

interface Value {
  from: number;
  to: number;
  whole: boolean;
  statement: number | null;
}
/** The values that end at the dot, as if nothing stood behind it yet. */
async function valuesAt(
  state: EditorState,
  h: CodeHere,
  dot: number,
  end: number,
): Promise<Value[]> {
  const line = state.doc.lineAt(end);
  const open = langOfPath(h.path) === "java" && !line.text.slice(end - line.from).trim();
  const text = `${state.sliceDoc(0, dot)}${open ? ";" : ""}${state.sliceDoc(end)}`;
  // `user?.` is the value `user`.
  const to = state.sliceDoc(dot - 1, dot) === "?" ? dot - 1 : dot;
  const l = state.doc.lineAt(to);
  const r = await call<{ values: { range: Range; whole: boolean; statement: Pos | null }[] }>(
    "doc.ending",
    { path: h.path, text, at: { line: l.number - 1, col: to - l.from } },
  ).catch(() => ({ values: [] }));
  return r.values.map((v) => ({
    from: at(state, v.range.start),
    to,
    whole: v.whole,
    statement: v.statement && at(state, v.statement),
  }));
}
/** The value a word is for; null where it cannot go. */
export function valueFor<V extends { whole: boolean; statement: number | null }>(
  b: Behind,
  values: V[],
): V | null {
  if (b.statement) return values.findLast((v) => v.whole) ?? null;
  const v = b.long ? values.at(-1) : values[0];
  if (!v) return null;
  return /^va[rl]$/.test(b.word) && !v.whole && v.statement === null ? null : v;
}

async function putBehind(
  view: EditorView,
  h: CodeHere,
  b: Behind,
  v: Value,
  end: number,
  c: Completion | null,
) {
  const { state } = view;
  const lead = leadOf(state, v.from);
  const value = flush(state.sliceDoc(v.from, v.to), lead);
  let from = v.from;
  let to = end;
  let text = behindText(b, value, langOfPath(h.path) ?? undefined);
  if (/^va[rl]$/.test(b.word) && !v.whole && v.statement !== null) {
    // In the middle of a statement: the variable goes before it, its name stays here.
    from = v.statement;
    const place = `\${${nameFor(value)}}`;
    text = `${text.replace(/\$\{\}$/, "")}\n${literal(flush(state.sliceDoc(from, v.from), leadOf(state, from)))}${place}\${}`;
  } else if (state.sliceDoc(to, to + 1) === ";" && /[;}](\$\{\})?$/.test(b.text)) to++;
  text = await withTypes(text, h, state, v);
  if (view.state.doc !== state.doc) return;
  put(view, { from, to, text, imports: b.imports }, c);
}

// --- while one types ----------------------------------------------------------------------

/** What it becomes, drawn beside the list. */
const shows = (text: string) => () => {
  const el = document.createElement("pre");
  el.className = "tpl-shows mono";
  el.textContent = text
    .replace(/\$\{([^{}]*)\}/g, (_all, name: string) => name || "▏")
    .replace(/\\([{}])/g, "$1")
    .replace(/\t/g, "    ");
  return el;
};

export const templateWords =
  (h: CodeHere) =>
  async (ctx: CompletionContext): Promise<CompletionResult | null> => {
    const word = ctx.matchBefore(/[\w$-]+/);
    if (!word || h.inText(ctx.pos)) return null;
    const line = ctx.state.doc.lineAt(word.from);
    const before = line.text.slice(0, word.from - line.from);
    const kotlin = langOfPath(h.path) === "kotlin";
    const where = spotOf(h, line.number - 1);
    const list = wordsFor(h.path).filter((t) => fits(t, before, where, kotlin));
    if (!list.some((t) => t.word.startsWith(word.text.slice(0, 1)))) return null;
    const k = known(h, line.number - 1);
    return {
      from: word.from,
      validFor: /^[\w$-]*$/,
      options: list.map((t) => ({
        label: t.word,
        detail: t.says,
        type: "template",
        boost: -20,
        info: shows(filled(t.text, k)),
        apply: (v: EditorView, c: Completion, from: number, to: number) =>
          void putWord(v, h, t, from, to, c),
      })),
    };
  };

export const templatesBehind =
  (h: CodeHere) =>
  async (ctx: CompletionContext): Promise<CompletionResult | null> => {
    const lang = langOfPath(h.path);
    const m = ctx.matchBefore(/\.\w*/);
    if (!lang || !m || h.inText(m.from)) return null;
    const typed = m.text.slice(1);
    // All of them behind every dot would only be in the way.
    if (!typed && !ctx.explicit) return null;
    if (!BEHIND[lang].some((b) => b.word.startsWith(typed))) return null;
    const values = await valuesAt(ctx.state, h, m.from, ctx.pos);
    if (ctx.aborted || !values.length) return null;
    const options = BEHIND[lang].flatMap((b) => {
      const v = valueFor(b, values);
      if (!v) return [];
      const said = ctx.state.sliceDoc(v.from, v.to);
      if (b.word === "new" && !/^[A-Z][\w.]*$/.test(said)) return [];
      return [
        {
          label: b.word,
          detail: b.says,
          type: "template",
          boost: -40,
          info: shows(behindText(b, flush(said, leadOf(ctx.state, v.from)), lang)),
          apply: (view: EditorView, c: Completion, _from: number, to: number) =>
            void putBehind(view, h, b, v, to, c),
        },
      ];
    });
    return options.length ? { from: m.from + 1, validFor: /^\w*$/, options } : null;
  };

/**
 * Tab: a word that is a template becomes one; else what the list has chosen is
 * taken; else it is a Tab like any other.
 */
export function expandWord(view: EditorView, otherwise: (v: EditorView) => boolean): boolean {
  const h = here(view);
  const { state } = view;
  const { main, ranges } = state.selection;
  const listed = completionStatus(state) === "active";
  const accept = () => listed && acceptCompletion(view);
  if (!h || !main.empty || ranges.length > 1 || state.readOnly || h.inText(main.head))
    return accept();
  // Someone who went down the list means what they chose there.
  if (listed && (selectedCompletionIndex(state) ?? 0) > 0) return accept();
  const line = state.doc.lineAt(main.head);
  const typed = line.text.slice(0, main.head - line.from);
  const behind = /\.(\w+)$/.exec(typed);
  const lang = langOfPath(h.path);
  if (behind && lang) {
    const b = BEHIND[lang].find((x) => x.word === behind[1]);
    if (!b) return accept();
    const dot = line.from + behind.index;
    void valuesAt(state, h, dot, main.head).then((values) => {
      if (view.state.doc !== state.doc) return;
      const v = valueFor(b, values);
      if (v) void putBehind(view, h, b, v, main.head, null);
      else if (!acceptCompletion(view)) otherwise(view);
    });
    return true;
  }
  const word = /[\w$-]+$/.exec(typed);
  const t = word && wordsFor(h.path).find((x) => x.word === word[0]);
  if (!t || !fits(t, typed.slice(0, word.index), spotOf(h, line.number - 1), lang === "kotlin"))
    return accept();
  void putWord(view, h, t, line.from + word.index, main.head, null);
  return true;
}

/** Insert a template: all that go where the cursor is. */
export function pickTemplate(view: EditorView) {
  const h = here(view);
  if (!h) return;
  const { main } = view.state.selection;
  const line = view.state.doc.lineAt(main.head);
  const before = line.text.slice(0, main.from - line.from);
  const where = spotOf(h, line.number - 1);
  const list = wordsFor(h.path).filter((t) =>
    fits(t, before, where, langOfPath(h.path) === "kotlin"),
  );
  if (!list.length)
    return notify({
      kind: "info",
      text: "No template goes here. Your own can be added in Settings, Templates.",
    });
  openPicker({
    title: "Insert a template",
    placeholder: "Word or what it does",
    items: () =>
      list.map((t) => ({
        id: t.word,
        label: t.word,
        description: t.says,
        run: () => {
          view.focus();
          void putWord(view, h, t, main.from, main.to, null);
        },
      })),
  });
}

/** Puts something around the chosen lines, the statement at the cursor, or a part of a line. */
export async function surround(view: EditorView) {
  const h = here(view);
  if (!h || view.state.readOnly) return;
  const { state } = view;
  const { main } = state.selection;
  const all = aroundsFor(h.path);
  if (!all.length)
    return notify({ kind: "info", text: "Nothing to put around code in a file like this." });
  const first = state.doc.lineAt(main.from);
  const said = state.sliceDoc(main.from, main.to);
  const part =
    !main.empty &&
    !said.includes("\n") &&
    said.trim() !== first.text.trim() &&
    said.trim() !== first.text.trim().replace(/;$/, "");
  const lines = part || !main.empty ? null : await statementLines(state, h);
  if (view.state !== state) return;
  const last = state.doc.line(
    lines?.last ??
      state.doc.lineAt(main.to > main.from && first.to < main.to ? main.to - 1 : main.to).number,
  );
  const start = lines ? state.doc.line(lines.first) : first;
  if (!part && !state.sliceDoc(start.from, last.to).trim())
    return notify({ kind: "info", text: "Select what to put something around first." });
  const run = (a: Around) => () => {
    if (view.state.doc !== state.doc) return;
    view.focus();
    if (part) return put(view, { from: main.from, to: main.to, text: aroundText(a, said) });
    const body = state.sliceDoc(start.from, last.to);
    const above = a.text.split("\n").findIndex((l) => l.includes("$SELECTION$"));
    const empty = body.split("\n").flatMap((l, i) => (l.trim() ? [] : [above + i]));
    put(view, {
      from: start.from + leadOf(state, start.from).length,
      to: last.to,
      text: filled(aroundText(a, body), known(h, start.number - 1)),
      empty,
    });
  };
  const items: PickItem[] = all
    .filter((a) => !!a.value === part)
    .map((a) => ({ id: a.name, label: a.name, run: run(a) }));
  openPicker({ title: "Surround with", placeholder: "Filter", items: () => items });
}
