/** Problems in the open files, grouped by file: syntax issues and language-server diagnostics. */

import { createMemo, For, Show } from "solid-js";
import { goTo } from "../editor/goto";
import { problems } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { fileKind } from "./fileKinds";

export function Problems() {
  const files = createMemo(() =>
    Object.values(problems)
      .filter((f) => f?.issues.length)
      .sort((a, b) => a.path.localeCompare(b.path)),
  );
  const total = () => files().reduce((n, f) => n + f.issues.length, 0);
  return (
    <Show when={total()} fallback={<div class="view-empty">No problems in the open files.</div>}>
      <div class="list scroll" role="tree" aria-label="Problems">
        <For each={files()}>
          {(f) => (
            <>
              <div
                class="prob-file"
                role="treeitem"
                aria-level={1}
                aria-selected={false}
                tabIndex={-1}
              >
                <FileIcon kind={fileKind(f.path)} />
                <span class="truncate">{f.path.split("/").pop()}</span>
                <span class="meta truncate">{f.path.split("/").slice(0, -1).join("/")}</span>
                <span class="meta num">{f.issues.length}</span>
              </div>
              <For each={f.issues}>
                {(i) => (
                  <button
                    type="button"
                    role="treeitem"
                    aria-level={2}
                    class="row prob-row"
                    onClick={() =>
                      goTo(f.root, f.path, i.range.start.line + 1, i.range.start.col + 1)
                    }
                  >
                    <span
                      class={`prob-kind ${i.severity === "warning" ? "s-warn" : i.severity === "error" || !i.severity ? "s-danger" : "fg3"}`}
                      title={i.severity ?? "error"}
                    >
                      <Icon
                        name={
                          !i.severity || i.severity === "error"
                            ? "error"
                            : i.severity === "warning"
                              ? "warning"
                              : "alert"
                        }
                        size={13}
                      />
                    </span>
                    <span class="truncate grow">{i.message}</span>
                    <span class="meta mono num">
                      {i.range.start.line + 1}:{i.range.start.col + 1}
                    </span>
                  </button>
                )}
              </For>
            </>
          )}
        </For>
      </div>
    </Show>
  );
}

/** Number of problems across the open files, for the status line. */
export function problemCount(): number {
  return Object.values(problems).reduce((n, f) => n + (f?.issues.length ?? 0), 0);
}
