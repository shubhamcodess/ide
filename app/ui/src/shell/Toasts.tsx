/** Toasts: at most three, bottom right, above the status line (docs/ui.md §10). */
import { For, Show } from "solid-js";
import { dismiss, shown } from "../core/notify";
import { Icon } from "../kit/icons";

export function Toasts() {
  return (
    <div class="toasts" role="status" aria-live="polite">
      <For each={shown()}>
        {(n) => (
          <div class="toast pop" classList={{ error: n.kind === "error" }}>
            <span class="toast-text">{n.text}</span>
            <Show when={n.actions}>
              {(acts) => (
                <For each={acts()}>
                  {(a) => (
                    <button
                      type="button"
                      class="btn sm"
                      onClick={() => {
                        dismiss(n.id);
                        a.run();
                      }}
                    >
                      {a.label}
                    </button>
                  )}
                </For>
              )}
            </Show>
            <button
              type="button"
              class="icon-btn"
              aria-label="Dismiss"
              onClick={() => dismiss(n.id)}
            >
              <Icon name="close" size={13} />
            </button>
          </div>
        )}
      </For>
    </div>
  );
}
