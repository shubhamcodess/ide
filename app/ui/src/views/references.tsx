/** Usages and other multi-location results, grouped by file; click to go there. */

import { createMemo, For, Show } from "solid-js";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import type { Location } from "../editor/lsp";
import { references, relative, show } from "../editor/navigate";
import { FileIcon } from "../kit/fileIcons";
import { fileKind } from "./fileKinds";

/** Lines of a workspace file, read once per result group (files outside the workspace: none). */
function useLines(path: () => string | null) {
  const [lines] = createRead(
    () => relative(path())?.path ?? null,
    async (rel) => {
      const root = relative(path())?.root;
      if (!root) return [];
      const r = await call<{ text?: string | null }>("file.read", { root, path: rel });
      return (r.text ?? "").split(/\r?\n/);
    },
  );
  return lines;
}

function Preview(props: { text: string | undefined; from: number; to: number }) {
  const t = () => props.text ?? "";
  const lead = () => t().length - t().trimStart().length;
  return (
    <span class="ref-code mono truncate">
      {t().slice(lead(), props.from)}
      <mark>{t().slice(props.from, props.to)}</mark>
      {t().slice(props.to)}
    </span>
  );
}

/** The symbol's name inside a result (the server's range can cover a whole call). */
function nameIn(l: Location, text: string | undefined, name?: string) {
  const from = l.range.start.character;
  const at = name && text ? text.indexOf(name, from) : -1;
  if (name && at >= 0) return { from: at, to: at + name.length };
  return { from, to: l.range.start.line === l.range.end.line ? l.range.end.character : from };
}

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
          <div class="ref-head meta" role="status">
            <Show when={r().busy}>
              <span class="busy-ring" aria-hidden="true" />
            </Show>
            <span>
              <Show
                when={r().items.length || r().busy}
                fallback={`No ${r().title.toLowerCase()}${r().name ? ` of ${r().name}` : ""}`}
              >
                {r().title}
                {r().name ? ` of ${r().name}` : ""}
                {r().items.length
                  ? `: ${r().items.length} in ${groups().length} ${groups().length === 1 ? "file" : "files"}`
                  : ""}
                {r().busy ? ` · searching ${r().busy}…` : ""}
              </Show>
            </span>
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
                  <FileIcon kind={fileKind(file)} />
                  <span class="truncate">{file.split("/").pop()}</span>
                  <span class="meta truncate">{file.split("/").slice(0, -1).join("/")}</span>
                  <span class="meta num">{items.length}</span>
                </div>
                {(() => {
                  const lines = useLines(() => items[0]?.path ?? null);
                  return (
                    <For each={items}>
                      {(l) => (
                        <button
                          type="button"
                          role="treeitem"
                          aria-level={2}
                          class="row prob-row ref-row"
                          onClick={() => show(l)}
                        >
                          <span class="meta mono num ref-pos">{l.range.start.line + 1}</span>
                          <Preview
                            text={lines()?.[l.range.start.line]}
                            {...nameIn(l, lines()?.[l.range.start.line], r().name)}
                          />
                        </button>
                      )}
                    </For>
                  );
                })()}
              </>
            )}
          </For>
        </div>
      )}
    </Show>
  );
}
