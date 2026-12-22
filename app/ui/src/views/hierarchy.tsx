/** The Hierarchy view: callers or callees, supertypes or subtypes, as a lazy tree. */

import { createSignal, For, Show } from "solid-js";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { goTo } from "../editor/goto";
import { DIRECTIONS, hierarchyStart } from "../editor/hierarchy";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";

interface Item {
  name: string;
  kind: string;
  detail?: string | null;
  path: string | null;
  selection?: { start: { line: number; character: number } };
  item: unknown;
}
interface Reply {
  of: Item | null;
  results: (Item | { item: Item })[];
}

const asItem = (r: Item | { item: Item }): Item => ("name" in r ? r : r.item);

/** One row per symbol, with how many times it appears (a method calling twice). */
function grouped(list: Item[]): (Item & { count: number })[] {
  const by = new Map<string, Item & { count: number }>();
  for (const it of list) {
    const k = `${it.path}|${it.name}|${it.selection?.start.line ?? ""}`;
    const had = by.get(k);
    if (had) had.count++;
    else by.set(k, { ...it, count: 1 });
  }
  return [...by.values()];
}

function go(it: Item) {
  const rel = relative(it.path);
  const pos = it.selection?.start;
  if (rel && pos) goTo(rel.root, rel.path, pos.line + 1, pos.character + 1);
}

function Node(props: {
  item: Item & { count?: number };
  command: string;
  dir: string;
  depth: number;
}) {
  const [open, setOpen] = createSignal(false);
  const [kids] = createRead(
    () => (open() ? props.item.item : null),
    async (raw) =>
      grouped(
        (await call<Reply>(props.command, { item: raw, direction: props.dir })).results.map(asItem),
      ),
  );
  const rel = () => relative(props.item.path)?.path ?? props.item.path ?? "";
  return (
    <>
      <button
        type="button"
        role="treeitem"
        aria-level={props.depth + 1}
        aria-expanded={open()}
        class="row hier-row"
        style={{ "padding-left": `${12 + props.depth * 14}px` }}
        onClick={(e) => {
          // The arrow opens the node; the rest of the row goes to the symbol.
          if ((e.target as Element).closest(".hier-twisty")) setOpen(!open());
          else go(props.item);
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowRight") setOpen(true);
          if (e.key === "ArrowLeft") setOpen(false);
        }}
      >
        <span class="hier-twisty">
          <Icon name="chevron" size={12} class={open() ? "" : "rot"} />
        </span>
        <span class="meta hier-kind">{props.item.kind}</span>
        <span class="truncate">{props.item.name}</span>
        <Show when={(props.item.count ?? 1) > 1}>
          <span class="meta num">×{props.item.count}</span>
        </Show>
        <span class="meta truncate">{props.item.detail ?? ""}</span>
        <span class="meta truncate hier-file">{rel().split("/").pop()}</span>
      </button>
      <Show when={open()}>
        <Show when={!kids.loading} fallback={<div class="meta hier-note">Loading…</div>}>
          <For
            each={kids() ?? []}
            fallback={
              <div class="meta hier-note" style={{ "padding-left": `${40 + props.depth * 14}px` }}>
                None
              </div>
            }
          >
            {(k) => (
              <Node item={k} command={props.command} dir={props.dir} depth={props.depth + 1} />
            )}
          </For>
        </Show>
      </Show>
    </>
  );
}

export function Hierarchy() {
  const [dir, setDir] = createSignal<string | null>(null);
  const start = hierarchyStart;
  const command = () => (start()?.kind === "calls" ? "lsp.call_hierarchy" : "lsp.type_hierarchy");
  const direction = () => dir() ?? DIRECTIONS[start()?.kind ?? "calls"][0]?.[0] ?? "incoming";
  const [data] = createRead(
    () => {
      const s = start();
      return s ? { ...s, d: direction() } : null;
    },
    async (s) => {
      const r = await call<Reply>(command(), {
        path: s.path,
        line: s.line,
        character: s.character,
        direction: s.d,
      });
      return { of: r.of, results: grouped(r.results.map(asItem)) };
    },
  );
  return (
    <Show
      when={start()}
      fallback={
        <div class="view-empty">
          Show the call or type hierarchy of a symbol from the editor (Go to ›).
        </div>
      }
    >
      {(s) => (
        <div class="hier">
          <div class="hier-head">
            <For each={DIRECTIONS[s().kind]}>
              {([d, label]) => (
                <button
                  type="button"
                  class="find-toggle"
                  classList={{ on: direction() === d }}
                  aria-pressed={direction() === d}
                  onClick={() => setDir(d)}
                >
                  {label}
                </button>
              )}
            </For>
            <span class="meta truncate">
              {data()?.of ? `of ${data()?.of?.name}` : data.loading ? "Loading…" : ""}
            </span>
          </div>
          <div class="hier-tree scroll" role="tree" aria-label="Hierarchy">
            <Show when={data.error}>
              <div class="view-empty">{String(data.error?.message ?? data.error)}</div>
            </Show>
            <For
              each={data()?.results ?? []}
              fallback={
                <Show when={data() && !data.loading}>
                  <div class="view-empty">Nothing here.</div>
                </Show>
              }
            >
              {(it) => <Node item={it} command={command()} dir={direction()} depth={0} />}
            </For>
          </div>
        </div>
      )}
    </Show>
  );
}
