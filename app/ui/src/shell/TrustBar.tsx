/** Asks once per folder whether its build may run; stays until answered. */
import { Show } from "solid-js";
import { askLater, trust, undecided } from "../core/trust";
import { lspState, restartAll } from "../editor/lsp";

export function TrustBar() {
  const yes = async (root: string) => {
    if ((await trust(root)) && lspState() !== "off") await restartAll();
  };
  return (
    <Show when={undecided()}>
      {(root) => (
        <div class="trust-bar" role="alertdialog" aria-label="Trust this folder">
          <span class="grow">
            Do you trust the code in <span class="strong">{root().split(/[\\/]/).pop()}</span>? To
            find libraries, its own Maven or Gradle build runs, and that can run any code in it.
          </span>
          <button type="button" class="btn ghost sm" onClick={() => askLater(root())}>
            Not now
          </button>
          <button type="button" class="btn primary sm" onClick={() => void yes(root())}>
            Trust folder
          </button>
        </div>
      )}
    </Show>
  );
}
