/** The code around the chosen result, read only, in its colours. */
import { EditorState } from "@codemirror/state";
import { Decoration, EditorView, lineNumbers } from "@codemirror/view";
import { createEffect, createSignal, on, onCleanup, Show } from "solid-js";
import { call } from "../core/rpc";
import { codeColours } from "../editor/diffKit";
import { leadOf } from "../editor/quickDefinition";
import { openEditors } from "../editor/state";
import type { Place } from "./searchRows";

const KEPT = 20;
const LONGEST = 2_000_000;
const texts = new Map<string, string>();

async function read(at: Place, fresh?: boolean): Promise<string> {
  if (fresh) {
    const open = openEditors.get(`${at.root}/${at.path}`);
    if (open) return open.text();
    texts.delete(`${at.root}|${at.path}`);
  }
  const key = `${at.root}|${at.path}`;
  const known = texts.get(key);
  if (known !== undefined) return known;
  const r = await call<{ text?: string | null }>("file.read", { root: at.root, path: at.path });
  if (typeof r.text !== "string") throw new Error("This file is not text.");
  if (r.text.length > LONGEST) throw new Error("This file is too long to show here.");
  texts.set(key, r.text);
  const oldest = texts.keys().next().value;
  if (texts.size > KEPT && oldest !== undefined) texts.delete(oldest);
  return r.text;
}
/** Files may have changed since the window was open last. */
export const forgetTexts = () => texts.clear();

export function SearchPreview(props: {
  at: Place;
  /** As the file is now, with what is typed and not saved. */
  fresh?: boolean;
  /** The declaration at the top, with the comment above it. */
  lead?: boolean;
}) {
  let host!: HTMLDivElement;
  let view: EditorView | undefined;
  let shown = "";
  const [problem, setProblem] = createSignal("");
  let turn = 0;
  const mark = (state: EditorState, at: Place) => {
    if (!at.line || at.line > state.doc.lines) return Decoration.none;
    const line = state.doc.line(at.line);
    const from = line.from + Math.min(at.from ?? 0, line.length);
    const to = line.from + Math.min(at.to ?? 0, line.length);
    return Decoration.set([
      Decoration.line({ class: "se-line" }).range(line.from),
      ...(to > from ? [Decoration.mark({ class: "se-hit" }).range(from, to)] : []),
    ]);
  };
  createEffect(
    on(
      () => props.at,
      async (at) => {
        const mine = ++turn;
        try {
          const text = await read(at, props.fresh);
          if (mine !== turn) return;
          setProblem("");
          const state = EditorState.create({
            doc: text,
            extensions: [
              lineNumbers(),
              EditorState.readOnly.of(true),
              EditorView.editable.of(false),
              codeColours(at.path),
              EditorView.decorations.of((v) => mark(v.state, at)),
            ],
          });
          const key = `${at.root}|${at.path}|${at.line ?? 0}|${at.from ?? 0}`;
          if (view && key === shown) return;
          shown = key;
          const there = at.line && at.line <= state.doc.lines ? at.line : 1;
          const top = props.lead ? leadOf(text.split("\n"), there) : there;
          const line = state.doc.line(top).from;
          view?.destroy();
          view = new EditorView({
            state,
            parent: host,
            scrollTo: EditorView.scrollIntoView(line, {
              y: at.line && !props.lead ? "center" : "start",
            }),
          });
        } catch (e) {
          if (mine !== turn) return;
          view?.destroy();
          view = undefined;
          shown = "";
          setProblem(e instanceof Error ? e.message : String(e));
        }
      },
    ),
  );
  onCleanup(() => {
    turn = -1;
    view?.destroy();
  });
  return (
    <>
      <div class="cm-host se-code" ref={host} classList={{ hidden: !!problem() }} />
      <Show when={problem()}>
        <p class="meta se-problem">{problem()}</p>
      </Show>
    </>
  );
}
