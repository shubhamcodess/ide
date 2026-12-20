/** Structure of the active file, from the daemon's tree-sitter outline (`doc.outline`). */
import { createMemo, Show } from "solid-js";
import type { OutlineItem } from "../editor/doc";
import { goTo } from "../editor/goto";
import { activeFile, activeOutline, cursor } from "../editor/state";
import { VirtualList } from "../kit/VirtualList";

interface Row {
  item: OutlineItem;
  depth: number;
}

export function flattenOutline(items: OutlineItem[], depth = 0, out: Row[] = []): Row[] {
  for (const item of items) {
    out.push({ item, depth });
    if (item.children) flattenOutline(item.children, depth + 1, out);
  }
  return out;
}

export function Structure() {
  const rows = createMemo(() => flattenOutline(activeOutline()));
  /** The innermost symbol around the cursor. */
  const here = createMemo(() => {
    const c = cursor();
    if (!c) return -1;
    let at = -1;
    rows().forEach((r, i) => {
      const { start, end } = r.item.range;
      if (c.line - 1 >= start.line && c.line - 1 <= end.line) at = i;
    });
    return at;
  });
  return (
    <Show
      when={activeFile() && rows().length}
      fallback={
        <div class="view-empty">
          {activeFile() ? "No structure in this file." : "Open a file to see its structure."}
        </div>
      }
    >
      <VirtualList items={rows()} rowHeight={24} role="tree" label="Structure">
        {(r, i) => (
          <button
            type="button"
            role="treeitem"
            aria-level={r.depth + 1}
            class="row sym-row"
            classList={{ on: here() === i }}
            style={{ "padding-left": `${16 + r.depth * 14}px`, height: "24px" }}
            onClick={() => {
              const f = activeFile();
              if (f)
                goTo(
                  f.root,
                  f.path,
                  r.item.selection.start.line + 1,
                  r.item.selection.start.col + 1,
                );
            }}
          >
            <span class="sym-kind">{r.item.kind.replace(/_/g, " ")}</span>
            <span class="truncate" classList={{ fg3: r.item.generated }}>
              {r.item.name}
            </span>
            <Show when={r.item.detail}>
              <span class="meta truncate">{r.item.detail}</span>
            </Show>
            <Show when={r.item.generated}>
              <span class="meta">Lombok</span>
            </Show>
          </button>
        )}
      </VirtualList>
    </Show>
  );
}
