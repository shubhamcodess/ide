/** Asks once per folder whether its build may run; stays until answered. */
import { Show } from "solid-js";
import { reviewOf } from "../core/review";
import { askLater, trust, undecided } from "../core/trust";
import { LANGS, lspState, restartAll } from "../editor/lsp";

export function TrustBar() {
  const yes = async (root: string) => {
    if ((await trust(root)) && LANGS.some((l) => lspState(l) !== "off")) await restartAll();
  };
  return (
    <Show when={undecided()}>
      {(root) => (
        <div class="trust-bar" role="alertdialog" aria-label="Trust this folder">
          <span class="grow">
            Do you trust the code in <span class="strong">{root().split(/[\\/]/).pop()}</span>? To
            find libraries, its own Maven or Gradle build runs, and that can run any code in it.
            <Show when={reviewOf(root())}>
              {(r) => (
                <span class="strong">
                  {" "}
                  This is pull request #{r().number}
                  {r().fork ? " from a fork" : ""}
                  {r().files.some((f) => f.risky)
                    ? `, and it changes ${r().files.filter((f) => f.risky).length} of the files that decide what runs`
                    : ""}
                  .
                </span>
              )}
            </Show>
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
