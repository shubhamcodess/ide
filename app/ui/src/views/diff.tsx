/**
 * The diff viewer (U2c): two texts side by side or unified, unchanged
 * stretches folded, previous/next change. Its own chunk: the merge code
 * loads only when a diff opens.
 */

import {
  getChunks,
  goToNextChunk,
  goToPreviousChunk,
  MergeView,
  unifiedMergeView,
} from "@codemirror/merge";
import { EditorState } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import { createEffect, createResource, createSignal, onCleanup, Show } from "solid-js";
import { loadSides } from "../editor/compare";
import { Keys } from "../kit/Keys";
import type { ViewProps } from "./registry";

const base = () => [
  lineNumbers(),
  EditorView.editable.of(false),
  EditorState.readOnly.of(true),
  EditorView.lineWrapping,
];

export function Diff(props: ViewProps) {
  const [sides] = createResource(
    () => props.view.props ?? {},
    (p) => loadSides(p),
  );
  const [unified, setUnified] = createSignal(false);
  const [count, setCount] = createSignal(0);
  let host: HTMLDivElement | undefined;
  let merge: MergeView | null = null;
  let single: EditorView | null = null;

  const destroy = () => {
    merge?.destroy();
    single?.destroy();
    merge = null;
    single = null;
  };
  onCleanup(destroy);

  const build = () => {
    const s = sides();
    if (!s || !host) return;
    destroy();
    host.textContent = "";
    const collapse = { margin: 3, minSize: 6 };
    if (unified()) {
      single = new EditorView({
        parent: host,
        state: EditorState.create({
          doc: s.right,
          extensions: [
            ...base(),
            unifiedMergeView({
              original: s.left,
              mergeControls: false,
              collapseUnchanged: collapse,
            }),
          ],
        }),
      });
      setCount(getChunks(single.state)?.chunks.length ?? 0);
    } else {
      merge = new MergeView({
        parent: host,
        a: { doc: s.left, extensions: base() },
        b: { doc: s.right, extensions: base() },
        collapseUnchanged: collapse,
        gutter: true,
      });
      setCount(getChunks(merge.b.state)?.chunks.length ?? 0);
    }
  };

  // Build once the texts are in (and the host exists).
  createEffect(() => {
    if (sides()) queueMicrotask(build);
  });

  const view = () => single ?? merge?.b ?? null;
  const step = (dir: 1 | -1) => {
    const v = view();
    if (!v) return;
    (dir > 0 ? goToNextChunk : goToPreviousChunk)(v);
    v.focus();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "F7") {
      e.preventDefault();
      step(e.shiftKey ? -1 : 1);
    }
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: F7 / Shift+F7 move between changes
    <div class="diff-view" onKeyDown={onKey}>
      <div class="diff-bar">
        <Show
          when={sides()}
          fallback={
            <span class="meta">
              {sides.error ? String(sides.error.message ?? sides.error) : "Loading…"}
            </span>
          }
        >
          {(s) => (
            <>
              <span class="meta truncate diff-label">{s().leftLabel}</span>
              <span class="meta">↔</span>
              <span class="meta truncate diff-label">{s().rightLabel}</span>
            </>
          )}
        </Show>
        <span class="diff-actions">
          <span class="meta">{count() === 1 ? "1 change" : `${count()} changes`}</span>
          <button type="button" class="btn sm" disabled={!count()} onClick={() => step(-1)}>
            Previous <Keys keys="shift+f7" />
          </button>
          <button type="button" class="btn sm" disabled={!count()} onClick={() => step(1)}>
            Next <Keys keys="f7" />
          </button>
          <button
            type="button"
            class="btn sm"
            aria-pressed={unified()}
            onClick={() => {
              setUnified(!unified());
              build();
            }}
          >
            {unified() ? "Side by side" : "Unified"}
          </button>
        </span>
      </div>
      <div
        class="diff-host cm-host"
        ref={(el) => {
          host = el;
        }}
      />
    </div>
  );
}
