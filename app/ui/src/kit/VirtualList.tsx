/**
 * One virtualised list for every long list (northstar §24.2): only the rows in
 * view (plus a margin) are in the DOM. Rows have one fixed height.
 */
import { createMemo, createSignal, For, type JSX, onCleanup, onMount } from "solid-js";

const OVERSCAN = 8;

export function VirtualList<T>(props: {
  items: T[];
  rowHeight: number;
  children: (item: T, index: number) => JSX.Element;
  class?: string;
  ref?: (el: HTMLDivElement) => void;
  role?: "tree" | "listbox" | "list";
  label?: string;
  onKeyDown?: (e: KeyboardEvent) => void;
  activeId?: string;
  /** Several rows can be chosen at once. */
  multi?: boolean;
}) {
  let el: HTMLDivElement | undefined;
  const [top, setTop] = createSignal(0);
  const [height, setHeight] = createSignal(600);
  const range = createMemo(() => {
    const first = Math.max(0, Math.floor(top() / props.rowHeight) - OVERSCAN);
    const count = Math.ceil(height() / props.rowHeight) + OVERSCAN * 2;
    return { first, last: Math.min(props.items.length, first + count) };
  });
  // A row that is still in view keeps its element: scrolling builds only what comes in.
  const slice = createMemo<{ first: number; rows: { item: T; index: number }[] }>(
    (last) => {
      const { first } = range();
      return {
        first,
        rows: props.items.slice(first, range().last).map((item, i) => {
          const was = last.rows[first + i - last.first];
          return was && was.item === item ? was : { item, index: first + i };
        }),
      };
    },
    { first: 0, rows: [] },
  );

  onMount(() => {
    if (!el) return;
    const ro = new ResizeObserver(() => {
      setHeight(el?.clientHeight ?? 600);
      // Shown again after it was hidden, the browser may have moved it without saying so.
      setTop(el?.scrollTop ?? 0);
    });
    ro.observe(el);
    onCleanup(() => ro.disconnect());
  });

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions lint/a11y/useAriaPropsSupportedByRole: the caller passes the role (tree, listbox); keys move the active row
    <div
      class={`vlist ${props.class ?? ""}`}
      ref={(e) => {
        el = e;
        props.ref?.(e);
      }}
      role={props.role}
      aria-label={props.label}
      aria-multiselectable={props.multi || undefined}
      aria-activedescendant={props.activeId}
      tabIndex={props.onKeyDown ? 0 : undefined}
      onKeyDown={props.onKeyDown}
      onScroll={(e) => setTop(e.currentTarget.scrollTop)}
    >
      <div style={{ height: `${props.items.length * props.rowHeight}px`, position: "relative" }}>
        <div style={{ transform: `translateY(${range().first * props.rowHeight}px)` }}>
          <For each={slice().rows}>{(r) => props.children(r.item, r.index)}</For>
        </div>
      </div>
    </div>
  );
}

/** Scroll a row into view inside a VirtualList's container. */
export function revealRow(el: HTMLElement | undefined, index: number, rowHeight: number) {
  if (!el) return;
  const y = index * rowHeight;
  if (y < el.scrollTop) el.scrollTop = y;
  else if (y + rowHeight > el.scrollTop + el.clientHeight)
    el.scrollTop = y + rowHeight - el.clientHeight;
}
