/** Split, Unified or the whole file: how one touched file of a review is read. */
import { For, Show } from "solid-js";
import { closeComparison, openChanged, type ReviewView, reviewOf } from "../core/review";
import { setUnified } from "./diffLayout";
import { registerEditorTool, type ToolProps } from "./EditorTools";

const VIEWS: [ReviewView, string][] = [
  ["split", "Split"],
  ["unified", "Unified"],
  ["file", "Whole file"],
];

export function ReviewViews(props: {
  root: string;
  path: string;
  now: ReviewView;
  /** The comparison's tab, closed when the file is read as code. */
  diff?: string;
}) {
  const choose = (to: ReviewView) => {
    if (to === props.now) return;
    // The same comparison, laid out the other way.
    if (props.now !== "file" && to !== "file") return setUnified(to === "unified");
    openChanged(props.root, props.path, to);
    if (props.diff && to === "file") closeComparison(props.diff);
  };
  return (
    <div class="segmented">
      <For each={VIEWS}>
        {([id, label]) => (
          <button
            type="button"
            class="btn sm"
            classList={{ on: props.now === id }}
            aria-pressed={props.now === id}
            onClick={() => choose(id)}
          >
            {label}
          </button>
        )}
      </For>
    </div>
  );
}

registerEditorTool((p: ToolProps) => (
  <Show when={reviewOf(p.root)?.files.some((f) => f.path === p.path)}>
    <ReviewViews root={p.root} path={p.path} now="file" />
  </Show>
));
