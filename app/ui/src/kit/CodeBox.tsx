/**
 * A text with colours that scrolls by itself: JSON, XML or plain, to read or to
 * write. Only the lines in view are drawn, so an answer of megabytes is no work.
 */
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { codeFolding, foldGutter, foldKeymap, foldService } from "@codemirror/language";
import { openSearchPanel, search, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState, type Range, type Text } from "@codemirror/state";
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
import type { Kind } from "../core/httpText";
import { foldMarker, SEARCH_PHRASES } from "./codeKit";

const JSON_PARTS =
  /(\{\{[\w.-]+\}\})|("(?:[^"\\\n]|\\.)*")(\s*:)?|(-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b)|\b(true|false|null)\b/g;
const XML_PARTS =
  /(<!--.*?-->)|(<[?!/]?[\w:.-]+|[?/]?>)|([\w:.-]+)(?==["'])|("[^"\n]*"|'[^'\n]*')/g;

const YAML_PARTS =
  /(^\s*#.*$)|^\s*(?:- )*([\w./-]+)(?=:(?:\s|$))|("(?:[^"\\\n]|\\.)*"|'[^'\n]*')|(?<=: |- )(-?\d+(?:\.\d+)?)(?=\s*$)|(?<=: )(true|false|null)(?=\s*$)/gm;
const YAML_CLS = ["", "t-comment", "t-property", "t-string", "t-number", "t-constant"];

export function partsOf(kind: Kind, text: string): { from: number; to: number; cls: string }[] {
  if (kind === "text") return [];
  if (kind === "yaml")
    return [...text.matchAll(YAML_PARTS)].map((m) => {
      const at = m.findIndex((g, i) => i > 0 && g !== undefined);
      const to = m.index + m[0].length;
      return { from: to - (m[at]?.length ?? 0), to, cls: YAML_CLS[at] ?? "" };
    });
  return [...text.matchAll(kind === "json" ? JSON_PARTS : XML_PARTS)].map((m) => {
    const cls =
      kind === "json"
        ? m[1]
          ? "t-param"
          : m[2]
            ? m[3]
              ? "t-property"
              : "t-string"
            : m[4]
              ? "t-number"
              : "t-constant"
        : m[1]
          ? "t-comment"
          : m[2]
            ? "t-keyword"
            : m[3]
              ? "t-property"
              : "t-string";
    return {
      from: m.index,
      to: m.index + (kind === "json" && m[2] ? m[2].length : m[0].length),
      cls,
    };
  });
}
const colours = (kind: Kind) => {
  const paint = (view: EditorView): DecorationSet => {
    const out: Range<Decoration>[] = [];
    for (const { from, to } of view.visibleRanges)
      for (const p of partsOf(kind, view.state.sliceDoc(from, to)))
        out.push(Decoration.mark({ class: p.cls }).range(from + p.from, from + p.to));
    return Decoration.set(out);
  };
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(v: EditorView) {
        this.decorations = paint(v);
      }
      update(u: ViewUpdate) {
        if (u.viewportChanged || u.docChanged) this.decorations = paint(u.view);
      }
    },
    { decorations: (p) => p.decorations },
  );
};

/** Where each opening line ends, found once for a text. */
const ends = new WeakMap<Text, Map<number, number>>();
function endsOf(doc: Text): Map<number, number> {
  const known = ends.get(doc);
  if (known) return known;
  const out = new Map<number, number>();
  const stack: number[] = [];
  let from = 0;
  for (const line of doc.iterLines()) {
    const t = line.trim();
    if (/^[}\]]/.test(t)) {
      const start = stack.pop();
      if (start !== undefined) out.set(start, from + line.search(/\S/));
    }
    if (/[{[]$/.test(t)) stack.push(from);
    from += line.length + 1;
  }
  ends.set(doc, out);
  return out;
}
const folds = foldService.of((state, start, end) => {
  const to = endsOf(state.doc).get(start);
  return to !== undefined && to > end ? { from: end, to } : null;
});
export function CodeBox(props: {
  label: string;
  value: string;
  kind: Kind;
  /** Without it the text is only read. */
  onInput?: (text: string) => void;
  /** Gets what opens the search in it. */
  finder?: (find: () => void) => void;
}) {
  let host!: HTMLDivElement;
  let view: EditorView | undefined;
  const look = new Compartment();
  const writes = !!props.onInput;
  const looks = (kind: Kind) => [
    colours(kind),
    ...(kind === "json" && !writes
      ? [folds, codeFolding(), foldGutter({ markerDOM: foldMarker }), keymap.of(foldKeymap)]
      : []),
  ];
  onMount(() => {
    view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: props.value,
        extensions: [
          lineNumbers(),
          look.of(looks(props.kind)),
          EditorView.lineWrapping,
          drawSelection(),
          search({ top: true }),
          EditorState.phrases.of(SEARCH_PHRASES),
          EditorView.contentAttributes.of({ "aria-label": props.label }),
          EditorState.readOnly.of(!writes),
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
    props.finder?.(() => view && openSearchPanel(view));
  });
  createEffect(
    on(
      () => [props.value, props.kind] as const,
      ([value, kind], was) => {
        if (!view || !was) return;
        const other = value !== view.state.doc.toString();
        view.dispatch({
          ...(other ? { changes: { from: 0, to: view.state.doc.length, insert: value } } : {}),
          ...(kind !== was[1] ? { effects: look.reconfigure(looks(kind)) } : {}),
          ...(other && !writes ? { selection: { anchor: 0 }, scrollIntoView: true } : {}),
        });
      },
    ),
  );
  onCleanup(() => view?.destroy());
  return <div class="cm-host code-box" ref={host} />;
}
