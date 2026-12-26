/** Hover over code, or ask from the keyboard: the hover card at a word. */
import { type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { type EditorView, hoverTooltip, keymap, showTooltip, type Tooltip } from "@codemirror/view";
import { render } from "solid-js/web";
import { call } from "../core/rpc";
import { HoverCard } from "./HoverCard";
import { issuesAt } from "./issues";
import type { Location, LspFile } from "./lsp";
import { findUsages, openLocations, show } from "./navigate";
import { quickFixes } from "./refactor";

const setCard = StateEffect.define<Tooltip | null>();
/** The card opened from the keyboard: stays until Escape, an edit or a cursor move. */
const cardField = StateField.define<Tooltip | null>({
  create: () => null,
  update(card, tr) {
    for (const e of tr.effects) if (e.is(setCard)) return e.value;
    return tr.docChanged || tr.selection ? null : card;
  },
  provide: (f) => showTooltip.from(f),
});

type Answer = { text: string | null; origin?: Promise<Location | null> };

/** Answers per word and document, so going back and forth over code asks once. */
const answers = new WeakMap<object, Map<number, Promise<Answer>>>();

function ask(view: EditorView, lsp: LspFile, from: number): Promise<Answer> {
  const doc = view.state.doc;
  let known = answers.get(doc);
  if (!known) {
    known = new Map();
    answers.set(doc, known);
  }
  const had = known.get(from);
  if (had) return had;
  const line = doc.lineAt(from);
  const asked = lsp.hover(line.number - 1, from - line.from).then((text) => {
    // Nothing yet may mean the server was not ready: ask again next time.
    if (!text) known.delete(from);
    return { text };
  });
  known.set(from, asked);
  return asked;
}

/** What another part knows of a position, such as a Spring setting. */
export type About = (
  at: number,
) => Promise<string | { show: (dom: HTMLElement) => () => void } | null>;

/** What the key at a position does, in files whose keys are known. */
export const keyAbout = (path: string, state: EditorState, at: number) =>
  call<{ text: string | null }>("doc.about", { path, text: state.doc.toString(), at }).then(
    (r) => r.text,
    () => null,
  );

async function card(
  view: EditorView,
  lsp: LspFile | null,
  pos: number,
  activate: () => void,
  pinned: boolean,
  about?: About,
): Promise<Tooltip | null> {
  const issues = issuesAt(view.state, pos);
  const word = view.state.wordAt(pos);
  const found = word ? await about?.(pos) : null;
  const held = typeof found === "object" ? found : null;
  const other = typeof found === "string" ? found : null;
  const answer = other
    ? { text: other }
    : !held && lsp?.ready && word
      ? await ask(view, lsp, word.from)
      : null;
  if (!issues.length && !answer?.text && !held) return null;
  const from = word?.from ?? issues[0]?.from ?? pos;
  const end = word?.to ?? issues[0]?.to ?? pos;
  const line = view.state.doc.lineAt(from);
  const at = { line: line.number - 1, col: from - line.from };
  const close = () => view.dispatch({ effects: [setCard.of(null), closeHover] });
  const act = (run: () => void) => () => {
    close();
    activate();
    run();
  };
  const tip: Tooltip & { end: number } = {
    pos: from,
    end,
    above: true,
    create: () => {
      const dom = document.createElement("div");
      dom.className = "hover-card";
      const worst = issues[0];
      const dispose = render(
        () =>
          HoverCard({
            issues,
            text: answer?.text ?? null,
            fixes: worst
              ? async () => {
                  // Those that came with the problem need no server.
                  const own = issues.flatMap((i) =>
                    i.fix
                      ? [
                          {
                            title: i.fix.title,
                            run: act(() => putRight(view, i.fix?.at ?? i, i.fix?.insert)),
                          },
                        ]
                      : [],
                  );
                  if (!lsp?.ready) return own;
                  const l = view.state.doc.lineAt(Math.min(worst.from, view.state.doc.length));
                  const start = { line: l.number - 1, col: worst.from - l.from };
                  const list = await quickFixes(lsp, start, {
                    line: start.line,
                    col: Math.min(worst.to, l.to) - l.from,
                  });
                  return [...own, ...list.map((f) => ({ title: f.title, run: act(f.run) }))];
                }
              : undefined,
            origin:
              lsp && !other
                ? () => lsp.locate("definition", at.line, at.col).then((l) => l[0] ?? null)
                : undefined,
            onGo:
              lsp && answer?.text && !other
                ? act(() => {
                    void lsp
                      .locate("definition", at.line, at.col)
                      .then((l) => openLocations(l, "definition"));
                  })
                : undefined,
            onUsages:
              lsp && !other
                ? act(() => {
                    view.dispatch({ selection: { anchor: from } });
                    void findUsages();
                  })
                : undefined,
            onPin: pinned
              ? undefined
              : () => view.dispatch({ effects: [closeHover, setCard.of(tip)] }),
            onLink: (uri) => {
              if (uri.startsWith("jdt:")) {
                const line = Math.max(0, Number(uri.match(/#(\d+)$/)?.[1] ?? 1) - 1);
                const at = { line, character: 0 };
                act(() =>
                  show({
                    uri: uri.replace(/#\d+$/, ""),
                    path: null,
                    range: { start: at, end: at },
                  }),
                )();
                return;
              }
              const m = uri.match(/^file:(?:\/\/)?([^#]+)(?:#(\d+))?/);
              if (!m?.[1]) return;
              const l = { line: Math.max(0, Number(m[2] ?? 1) - 1), character: 0 };
              act(() =>
                show({ uri, path: decodeURIComponent(m[1] ?? ""), range: { start: l, end: l } }),
              )();
            },
          }),
        dom,
      );
      const gone = held?.show(dom.appendChild(document.createElement("div")));
      return {
        dom,
        destroy() {
          dispose();
          gone?.();
        },
      };
    },
  };
  return tip;
}

function putRight(view: EditorView, at: { from: number; to: number; was?: string }, insert = "") {
  // The text moved on since the place was found.
  if (at.was !== undefined && view.state.doc.sliceString(at.from, at.to) !== at.was) return;
  view.dispatch({ changes: { from: at.from, to: at.to, insert }, userEvent: "input.fix" });
  view.focus();
}

const closeHover = StateEffect.define<null>().of(null);

export function hover(lsp: LspFile | null, activate: () => void, about?: About): Extension {
  return [
    hoverTooltip((v, pos) => card(v, lsp, pos, activate, false, about), {
      hoverTime: 350,
      hideOn: (tr) => tr.docChanged || tr.effects.some((e) => e.is(setCard)),
    }),
    cardField,
    Prec.highest(
      keymap.of([
        {
          key: "Escape",
          run: (v) => {
            if (!v.state.field(cardField)) return false;
            v.dispatch({ effects: setCard.of(null) });
            return true;
          },
        },
      ]),
    ),
  ];
}

/** Opens the card for the word at the cursor (IntelliJ F1, VS Code ⌘K ⌘I). */
export async function hoverAtCursor(
  view: EditorView,
  lsp: LspFile | null,
  activate: () => void,
  about?: About,
) {
  const doc = view.state.doc;
  const c = await card(view, lsp, view.state.selection.main.head, activate, true, about);
  if (view.state.doc === doc) view.dispatch({ effects: setCard.of(c) });
  return c !== null;
}
