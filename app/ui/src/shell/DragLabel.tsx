/** What is dragged, or what letting go would do, beside the pointer. */
import { Show } from "solid-js";
import { dragLabel } from "../core/drag";

export function DragLabel() {
  return (
    <Show when={dragLabel()}>
      {(d) => (
        <div
          class="drag-label truncate"
          classList={{ takes: d().takes }}
          style={{ left: `${d().x + 12}px`, top: `${d().y + 14}px` }}
        >
          {d().text}
        </div>
      )}
    </Show>
  );
}
