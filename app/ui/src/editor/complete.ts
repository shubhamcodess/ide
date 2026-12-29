/**
 * Completion from the language server, as its own chunk loaded once the server
 * is ready (D-122). No glyph icons: each option shows its kind as a word.
 */
import {
  autocompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
  closeBrackets,
  closeBracketsKeymap,
  completionKeymap,
  insertCompletionText,
  startCompletion,
} from "@codemirror/autocomplete";
import { indentMore } from "@codemirror/commands";
import { EditorState, Prec } from "@codemirror/state";
import { type EditorView, keymap } from "@codemirror/view";
import { codePref } from "../core/codePrefs";
import { call } from "../core/rpc";
import type { CompletionItem, LspFile } from "./lsp";
import { signatures } from "./signature";

export { showSignature } from "./signature";

/** LSP CompletionItemKind numbers to the words shown in the list. */
const KIND: Record<number, string> = {
  2: "method",
  3: "function",
  4: "constructor",
  5: "field",
  6: "variable",
  7: "class",
  8: "interface",
  9: "module",
  10: "property",
  13: "enum",
  14: "keyword",
  15: "snippet",
  20: "enum member",
  21: "constant",
  25: "type",
};

/** The server may send snippet syntax; insert plain text. */
const plain = (s: string) => s.replace(/\$\{\d+:([^}]*)\}/g, "$1").replace(/\$\{\d+\}|\$\d+/g, "");

/** Offset of a line/column in the view's text, or null when it is gone. */
function offset(view: EditorView, line: number, col: number): number | null {
  if (line >= view.state.doc.lines) return null;
  const l = view.state.doc.line(line + 1);
  return Math.min(l.from + col, l.to);
}

/**
 * Inserts the completion, then adds what else it needs (its import) once the
 * server says. Those edits sit above the insertion, so the cursor stays put;
 * any that would land at or after it are left out.
 */
function applyWithImports(lsp: LspFile, i: CompletionItem, text: string) {
  return (view: EditorView, _c: Completion, from: number, to: number) => {
    view.dispatch(insertCompletionText(view.state, text, from, to));
    if (i.index === undefined) return;
    void lsp.resolveCompletion(i.index).then(({ edits }) => {
      if (!edits.length || !view.dom.isConnected) return;
      const changes = [];
      for (const e of edits) {
        const a = offset(view, e.range.start.line, e.range.start.col);
        const b = offset(view, e.range.end.line, e.range.end.col);
        if (a === null || b === null || b > from) return;
        changes.push({ from: a, to: b, insert: e.text });
      }
      view.dispatch({ changes, userEvent: "input.complete" });
    });
  };
}

/**
 * A completion the server writes itself, from the text as it is now: its name,
 * brackets and import in one step, and the cursor where the server wants it.
 */
export function insertPicked(lsp: LspFile, index: number) {
  return async (view: EditorView) => {
    // What was typed since the list came.
    await lsp.flush();
    const doc = view.state.doc;
    const { edits, cursor } = await lsp.resolveCompletion(index);
    // Typed on meanwhile: the answer is about older text.
    if (!edits.length || !view.dom.isConnected || view.state.doc !== doc) return;
    const changes = [];
    for (const e of edits) {
      const a = offset(view, e.range.start.line, e.range.start.col);
      const b = offset(view, e.range.end.line, e.range.end.col);
      if (a === null || b === null) return;
      changes.push({ from: a, to: b, insert: e.text });
    }
    const set = view.state.changes(changes);
    const after = set.apply(doc);
    // Said for the text with the edits in it.
    const line = cursor && cursor.line < after.lines ? after.line(cursor.line + 1) : null;
    view.dispatch({
      changes: set,
      selection: {
        anchor: line
          ? Math.min(line.from + (cursor?.col ?? 0), line.to)
          : set.mapPos(view.state.selection.main.head, 1),
      },
      userEvent: "input.complete",
      scrollIntoView: true,
    });
  };
}

/** The Java server writes a type as "Bean - org.shop": the name, and once its package. */
export function typeLabel(label: string): { name: string; from?: string } {
  const m = /^([\w$<>]+) - ([\w$]+(?:\.[\w$]+)*)$/.exec(label);
  return m?.[1] ? { name: m[1], from: m[2] } : { name: label };
}

function toOption(lsp: LspFile, i: CompletionItem, at: number): Completion {
  const kind = KIND[i.kind ?? 0] ?? "text";
  const { name, from } = typeLabel(i.label);
  if (i.by_server && i.index !== undefined)
    return {
      label: name,
      displayLabel: i.signature?.startsWith("(") ? i.label + i.signature : undefined,
      apply: insertPicked(lsp, i.index),
      detail: from ?? i.result ?? (i.signature?.startsWith("(") ? undefined : i.signature?.trim()),
      // The Kotlin server names no kind for a Java class: it is told by its package.
      type:
        !KIND[i.kind ?? 0] && i.signature?.startsWith(" (") && /^[A-Z]/.test(i.label)
          ? "class"
          : kind.replace(/\s/g, "-"),
      // Its order is the better one of two that match alike.
      boost: -at / 100,
    };
  const text = plain(i.insert ?? i.label);
  return {
    label: name,
    apply: applyWithImports(lsp, i, text),
    // "String.length() : int" repeats the label: show the owning type only.
    detail: from ?? i.detail?.match(/^(.+?)\.[\w$]+\(/)?.[1] ?? i.detail ?? undefined,
    type: kind.replace(/\s/g, "-"),
    boost: 0,
  };
}

interface Member {
  name: string;
  kind: string;
  detail: string;
  class: string;
  generated: boolean;
}

/**
 * Members after a dot from the daemon's index, with no language server: used
 * while it starts, or when it is stopped (Lombok's members included).
 */
async function fromIndex(ctx: CompletionContext, root: string, path: string) {
  const word = ctx.matchBefore(/[\w$]*/);
  const from = word?.from ?? ctx.pos;
  if (ctx.state.sliceDoc(Math.max(0, from - 1), from) !== ".") return null;
  const line = ctx.state.doc.lineAt(ctx.pos);
  const r = await call<{ members: Member[] }>("nav.members", {
    root,
    path,
    text: ctx.state.doc.toString(),
    line: line.number - 1,
    col: ctx.pos - line.from,
  }).catch(() => ({ members: [] }));
  if (ctx.aborted || !r.members.length) return null;
  return {
    from,
    options: r.members.map((m) => ({
      label: m.kind === "method" ? `${m.name}${m.detail || "()"}` : m.name,
      apply: m.kind === "method" ? `${m.name}()` : m.name,
      detail: m.class,
      type: m.kind.replace(/_/g, "-"),
    })),
    validFor: /^[\w$]*$/,
  };
}

type Source = (ctx: CompletionContext) => Promise<CompletionResult | null>;

export function completion(lsp: LspFile, root: string, path: string, more: Source[] = []) {
  const source = async (ctx: CompletionContext) => {
    if (!lsp.ready) return fromIndex(ctx, root, path);
    const word = ctx.matchBefore(/[\w$]*/);
    const afterDot =
      ctx.matchBefore(/\.\s*$/) !== null ||
      ctx.state.sliceDoc(Math.max(0, (word?.from ?? ctx.pos) - 1), word?.from ?? ctx.pos) === ".";
    if (!ctx.explicit && !afterDot && (!word || word.from === word.to)) return null;
    const line = ctx.state.doc.lineAt(ctx.pos);
    const items = await lsp.complete(line.number - 1, ctx.pos - line.from);
    if (ctx.aborted || !items.length) return null;
    return {
      from: word?.from ?? ctx.pos,
      options: items.map((i, at) => toOption(lsp, i, at)),
      validFor: /^[\w$]*$/,
    };
  };
  return [shown(...more, source), signatures(lsp)];
}

/**
 * An opening bracket or quote brings the one that closes it, or goes around
 * what is selected. In prose an apostrophe is one.
 */
export const pairs = (path: string) => [
  closeBrackets(),
  EditorState.languageData.of(() => [
    {
      closeBrackets: {
        brackets: /\.(java|kts?|groovy|gradle|toml|py)$/i.test(path)
          ? ["(", "[", "{", '"', "'", '"""']
          : /\.(md|markdown|txt|adoc|log)$/i.test(path)
            ? ["(", "[", "{"]
            : ["(", "[", "{", '"', "'"],
        before: ")]}:;>,",
      },
    },
  ]),
  keymap.of(closeBracketsKeymap),
];

/** Tab for a template and for what the list has chosen, before it stands in lines. */
export const tabTakes = (run: (v: EditorView, otherwise: (v: EditorView) => boolean) => boolean) =>
  Prec.high(keymap.of([{ key: "Tab", run: (v) => run(v, indentMore) }]));

/** The list as it looks in every language: the kind as a word. */
export const shown = (...sources: Source[]) => [
  autocompletion({
    override: sources,
    icons: false,
    activateOnTyping: codePref("editor.suggest_typing"),
    activateOnTypingDelay: 120,
    addToOptions: [
      {
        position: 90,
        render: (c) => {
          const el = document.createElement("span");
          el.className = "cm-completion-kind";
          el.textContent = (c.type ?? "").replace(/-/g, " ");
          return el;
        },
      },
    ],
  }),
  Prec.high(keymap.of(completionKeymap)),
];

interface Choice {
  label: string;
  detail: string;
  kind: string;
  /** `|` is where the cursor goes. */
  insert: string;
  /** What it does. */
  doc?: string;
}

/** A short explanation; what stands in backticks is code. */
const told = (doc: string) => () => {
  const el = document.createElement("span");
  for (const [i, t] of doc.split("`").entries()) {
    const part = document.createElement(i % 2 ? "code" : "span");
    part.textContent = t;
    el.append(part);
  }
  return el;
};

const typed = (c: Choice, then?: (view: EditorView) => void) => ({
  label: c.label,
  detail: c.detail || undefined,
  info: c.doc ? told(c.doc) : undefined,
  type: c.kind,
  apply: (view: EditorView, _c: Completion, from: number, to: number) => {
    const cursor = c.insert.indexOf("|");
    const text = c.insert.replace("|", "");
    view.dispatch({
      changes: { from, to, insert: text },
      selection: { anchor: from + (cursor < 0 ? text.length : cursor) },
      userEvent: "input.complete",
      scrollIntoView: true,
    });
    then?.(view);
  },
});

/** Keys, values and names of a Compose file, instructions of a Dockerfile, from the daemon. */
export function boxCompletion(path: string) {
  return shown(async (ctx) => {
    const line = ctx.state.doc.lineAt(ctx.pos);
    const before = line.text.slice(0, ctx.pos - line.from);
    // On an empty line, unasked, it would only be in the way.
    if (!ctx.explicit && !/[\w.-]$|[^\s:]: $|- $|[[,] ?$|--from=$|\$\{?$/.test(before)) return null;
    const r = await call<{ from: number; to: number; choices: Choice[] }>("doc.complete", {
      path,
      text: ctx.state.doc.toString(),
      at: ctx.pos,
    }).catch(() => null);
    if (ctx.aborted || !r?.choices.length) return null;
    // Already written in full: nothing to choose.
    const there = ctx.state.sliceDoc(r.from, r.to);
    if (!ctx.explicit && r.choices.length === 1 && r.choices[0]?.label === there) return null;
    return {
      from: r.from,
      to: r.to,
      filter: false,
      options: r.choices.map((c) =>
        typed(c, (view) => {
          // What follows a name can be chosen as well.
          if (/(:|:\n\s*(- )?|=| )\|$/.test(c.insert) && c.kind !== "volume") startCompletion(view);
        }),
      ),
    };
  });
}

/** Elements, libraries, versions and names of a Maven or Gradle file, from the daemon. */
export function buildCompletion(f: { root: string; path: string }) {
  return shown(async (ctx) => {
    const word = ctx.matchBefore(/[\w.-]*/);
    const lead = ctx.state.sliceDoc(Math.max(0, (word?.from ?? ctx.pos) - 1), word?.from);
    // Unasked, between elements, it would only be in the way.
    if (!ctx.explicit && !word?.text && !/[<>{"':]/.test(lead)) return null;
    if (
      !ctx.explicit &&
      !word?.text &&
      lead === ">" &&
      ctx.state.sliceDoc(ctx.pos, ctx.pos + 2) !== "</"
    )
      return null;
    const r = await call<{ from: number; to: number; choices: Choice[] }>("build.complete", {
      ...f,
      text: ctx.state.doc.toString(),
      at: ctx.pos,
    }).catch(() => null);
    if (ctx.aborted || !r?.choices.length) return null;
    return {
      from: r.from,
      to: r.to,
      // The daemon chose them for what is typed, and in their order.
      filter: false,
      options: r.choices.map((c) =>
        typed(c, (view) => {
          // A library is asked for right away.
          if (c.kind === "element" && /<(groupId|artifactId|version|scope)>\|/.test(c.insert))
            startCompletion(view);
        }),
      ),
    };
  });
}
