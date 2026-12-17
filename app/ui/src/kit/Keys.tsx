/** Key caps for a command in the active keymap (or for a given key sequence). */
import { For, Show } from "solid-js";
import { keyCaps, keyFor } from "../core/keymap";

export function Keys(props: { command?: string; keys?: string }) {
  const key = () => props.keys ?? (props.command ? keyFor(props.command) : undefined);
  return (
    <Show when={key()}>
      {(k) => (
        <span class="keys">
          <For each={keyCaps(k())}>
            {(stroke, i) => (
              <>
                <Show when={i() > 0}>
                  <span class="key-then" />
                </Show>
                <For each={stroke}>{(cap) => <kbd>{cap}</kbd>}</For>
              </>
            )}
          </For>
        </span>
      )}
    </Show>
  );
}
