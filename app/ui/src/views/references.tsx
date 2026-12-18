/** Usages and other multi-location results, grouped by file; click to go there. */
import { createMemo, For, Show } from "solid-js";
import { references, relative, show } from "../editor/navigate";

export function References() {
  const groups = createMemo(() => {
    const by = new Map<string, NonNullable<ReturnType<typeof references>>["items"]>();
    for (const l of references()?.items ?? []) {
      const key = relative(l.path)?.path ?? l.path ?? l.uri;
      by.set(key, [...(by.get(key) ?? []), l]);
    }
    return [...by.entries()].sort(([a], [b]) => a.localeCompare(b));
  });
  return (
    <Show
      when={references()}
      fallback={
        <div class="view-empty">Find usages (or go to implementation) to list results here.</div>
      }
    >
      {(r) => (
        <div class="list scroll" role="tree" aria-label={r().title}>
          <div class="ref-head meta">
            {r().title}: {r().items.length} in {groups().length}{" "}
            {groups().length === 1 ? "file" : "files"}
          </div>
          <For each={groups()}>
            {([file, items]) => (
              <>
                <div
                  class="prob-file"
                  role="treeitem"
                  aria-level={1}
                  aria-selected={false}
                  tabIndex={-1}
                >
                  <span class="truncate">{file.split("/").pop()}</span>
                  <span class="meta truncate">{file.split("/").slice(0, -1).join("/")}</span>
                  <span class="meta num">{items.length}</span>
                </div>
                <For each={items}>
                  {(l) => (
                    <button
                      type="button"
                      role="treeitem"
                      aria-level={2}
                      class="row prob-row"
                      onClick={() => show(l)}
                    >
                      <span class="meta mono num">
                        {l.range.start.line + 1}:{l.range.start.character + 1}
                      </span>
                    </button>
                  )}
                </For>
              </>
            )}
          </For>
        </div>
      )}
    </Show>
  );
}
