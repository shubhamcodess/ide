/** SQL with its colours: to read, or to write with the names of a database at hand. */
import type { Completion, CompletionContext, CompletionResult } from "@codemirror/autocomplete";
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
  toggleComment,
} from "@codemirror/commands";
import { bracketMatching } from "@codemirror/language";
import { search, searchKeymap } from "@codemirror/search";
import { EditorState, Prec, type Range } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  keymap,
  lineNumbers,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import { createEffect, on, onCleanup, onMount } from "solid-js";
import { type Offer, pieces } from "../core/dbSql";
import { shown } from "../editor/complete";
import { SEARCH_PHRASES } from "../kit/codeKit";

/** A comment or a text may go over many lines, so all of it is read; what is huge stays plain. */
const MOST = 300_000;
const paint = (view: EditorView): DecorationSet => {
  if (view.state.doc.length > MOST) return Decoration.none;
  const out: Range<Decoration>[] = [];
  for (const p of pieces(view.state.doc.toString()))
    if (p.cls && p.to > p.from) out.push(Decoration.mark({ class: p.cls }).range(p.from, p.to));
  return Decoration.set(out);
};
const colours = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(v: EditorView) {
      this.decorations = paint(v);
    }
    update(u: ViewUpdate) {
      if (u.docChanged) this.decorations = paint(u.view);
    }
  },
  { decorations: (p) => p.decorations },
);

export function SqlBox(props: {
  label: string;
  value: string;
  /** Without it the text is only read. */
  onInput?: (text: string) => void;
  offers?: (sql: string, at: number) => { from: number; offers: Offer[] } | null;
  /** Mod+Enter. */
  onRun?: () => void;
  ready?: (view: EditorView) => void;
}) {
  let host!: HTMLDivElement;
  let view: EditorView | undefined;
  const writes = !!props.onInput;
  const source = async (ctx: CompletionContext): Promise<CompletionResult | null> => {
    const word = ctx.matchBefore(/[\w$]+$/);
    if (!ctx.explicit && !word && !ctx.matchBefore(/[\w"`\]]\.$/)) return null;
    const r = props.offers?.(ctx.state.doc.toString(), ctx.pos);
    if (!r) return null;
    return {
      from: r.from,
      options: r.offers.map(
        (o): Completion => ({
          label: o.label,
          detail: o.detail,
          type: o.kind,
          apply: o.insert,
          boost: o.boost,
        }),
      ),
      validFor: /^[\w$]*$/,
    };
  };
  onMount(() => {
    view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: props.value,
        extensions: [
          lineNumbers(),
          colours,
          EditorView.lineWrapping,
          drawSelection(),
          bracketMatching(),
          search({ top: true }),
          EditorState.phrases.of(SEARCH_PHRASES),
          EditorView.contentAttributes.of({ "aria-label": props.label }),
          EditorState.readOnly.of(!writes),
          EditorState.languageData.of(() => [{ commentTokens: { line: "--" } }]),
          Prec.highest(
            keymap.of([
              {
                key: "Mod-Enter",
                run: () => {
                  props.onRun?.();
                  return !!props.onRun;
                },
              },
              { key: "Mod-/", run: toggleComment },
            ]),
          ),
          ...(writes ? [shown(source)] : []),
          keymap.of([
            ...searchKeymap,
            ...(writes ? [...historyKeymap, indentWithTab] : []),
            ...defaultKeymap,
          ]),
          ...(writes
            ? [
                history(),
                EditorView.updateListener.of((u) => {
                  if (u.docChanged) props.onInput?.(u.state.doc.toString());
                }),
              ]
            : []),
        ],
      }),
    });
    props.ready?.(view);
  });
  createEffect(
    on(
      () => props.value,
      (value) => {
        if (!view || value === view.state.doc.toString()) return;
        view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: value } });
      },
      { defer: true },
    ),
  );
  onCleanup(() => view?.destroy());
  return <div class="cm-host code-box" ref={host} />;
}
