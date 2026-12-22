/** Toasts: at most three, bottom right, above the status line (docs/ui.md §10). */
import { For, Show } from "solid-js";
import { dismiss, shown } from "../core/notify";
import { Icon } from "../kit/icons";

export function Toasts() {
  return (
    <div class="toasts" role="status" aria-live="polite">
      <For each={shown()}>
        {(n) => (
          <div
            class="toast pop"
            classList={{ error: n.kind === "error", many: (n.actions?.length ?? 0) > 1 }}
          >
            <Icon
              name={n.kind === "error" ? "error" : n.kind === "success" ? "check" : "bell"}
              size={14}
              class={n.kind === "error" ? "s-danger" : n.kind === "success" ? "s-ok" : "fg3"}
            />
            <span class="toast-text">{n.text}</span>
            <Show when={n.actions}>
              {(acts) => (
                <div class="toast-acts">
                  <For each={acts()}>
                    {(a) => (
                      <button
                        type="button"
                        class="toast-act"
                        onClick={() => {
                          dismiss(n.id);
                          a.run();
                        }}
                      >
                        {a.label}
                      </button>
                    )}
                  </For>
                </div>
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
