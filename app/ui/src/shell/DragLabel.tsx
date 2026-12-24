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
          style={{
            // Left of the pointer near the right edge, above it near the bottom.
            left: `${d().x + 12}px`,
            top: `${d().y + (d().y > window.innerHeight - 50 ? -34 : 14)}px`,
            transform: d().x > window.innerWidth / 2 ? "translateX(calc(-100% - 24px))" : undefined,
          }}
        >
          {d().text}
        </div>
      )}
    </Show>
  );
}
