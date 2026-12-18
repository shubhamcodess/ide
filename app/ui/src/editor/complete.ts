/**
 * Completion from the language server, as its own chunk loaded once the server
 * is ready (D-122). No glyph icons: each option shows its kind as a word.
 */
import {
  autocompletion,
  type Completion,
  type CompletionContext,
  completionKeymap,
} from "@codemirror/autocomplete";
import { Prec } from "@codemirror/state";
import { keymap } from "@codemirror/view";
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

function toOption(i: CompletionItem): Completion {
  const kind = KIND[i.kind ?? 0] ?? "text";
  return {
    label: i.label,
    apply: plain(i.insert ?? i.label),
    // "String.length() : int" repeats the label: show the owning type only.
    detail: i.detail?.match(/^(.+?)\.[\w$]+\(/)?.[1] ?? i.detail ?? undefined,
    type: kind.replace(/\s/g, "-"),
    boost: 0,
  };
}

export function completion(lsp: LspFile) {
  const source = async (ctx: CompletionContext) => {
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
      options: items.map(toOption),
      validFor: /^[\w$]*$/,
    };
  };
  return [
    autocompletion({
      override: [source],
      icons: false,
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
    signatures(lsp),
  ];
}
