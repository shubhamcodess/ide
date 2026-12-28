// biome-ignore-all lint/a11y/noStaticElementInteractions: an edge that only the pointer drags; the grid has the keys
// biome-ignore-all lint/a11y/useSemanticElements: a <table> cannot draw only what is in view
// biome-ignore-all lint/a11y/useFocusableInteractive: the grid has the focus and names the cell
/**
 * Rows and columns of any number: only the cells in view are drawn. Arrow keys
 * move from cell to cell; a long value shows its beginning, the row beside the
 * grid shows it whole.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import type { Cell, Column } from "../core/db";
import { cut, textOf } from "../core/dbSql";
import { noPicking } from "../kit/Grip";
import { Icon } from "../kit/icons";

const ROW = 22;
const HEAD = 24;
const CHAR = 7.3;
const NUM = 44;

export interface Spot {
  row: number;
  col: number;
}
export interface GridProps {
  label: string;
  columns: Column[];
  rows: Cell[][];
  at: Spot | null;
  setAt: (at: Spot) => void;
  order: { column: string; down: boolean } | null;
  /** A click on the name of a column. */
  onOrder: (column: string, index: number) => void;
  /** Near the last row: more of them, please. */
  onEnd?: () => void;
  onMenu?: (at: Spot, x: number, y: number) => void;
  /** Enter or a double click. Gives the start text when the cell takes a new value. */
  onOpen?: (at: Spot) => void;
  /** The cell that is written in. */
  editing?: { at: Spot; text: string } | null;
  onEdited?: (text: string | null) => void;
  /** How a cell stands: changed, or its row new or gone. */
  look?: (row: Cell[], col: number) => { value?: string | null; cls?: string };
  onKey?: (e: KeyboardEvent, at: Spot) => boolean;
}

/** One line of it: a line break would look like a space that is none. */
const line = (t: string) => t.slice(0, 300).replace(/\r?\n/g, " ↵ ");

export function Grid(props: GridProps): JSX.Element {
  let box!: HTMLDivElement;
  const [top, setTop] = createSignal(0);
  const [left, setLeft] = createSignal(0);
  const [size, setSize] = createSignal({ w: 800, h: 300 });
  /** What a person dragged, by the name of the column. */
  const [dragged, setDragged] = createSignal<Record<string, number>>({});

  onMount(() => {
    const ro = new ResizeObserver(() => setSize({ w: box.clientWidth, h: box.clientHeight }));
    ro.observe(box);
    onCleanup(() => ro.disconnect());
  });
  // Other columns are another result: it begins at its top.
  createEffect(
    on(
      () => props.columns,
      () => box.scrollTo(0, 0),
      { defer: true },
    ),
  );

  const natural = createMemo(() => {
    const some = props.rows.slice(0, 60);
    return props.columns.map((c, i) => {
      const long = some.reduce(
        (n, r) => Math.max(n, Math.min(60, textOf(r[i])?.length ?? 4)),
        c.name.length + 3,
      );
      return Math.round(Math.min(340, Math.max(56, long * CHAR + 18)));
    });
  });
  const places = createMemo(() => {
    let x = NUM;
    return props.columns.map((c, i) => {
      const w = dragged()[`${i} ${c.name}`] ?? natural()[i] ?? 100;
      const at = { i, x, w, c };
      x += w;
      return at;
    });
  });
  const wide = () => {
    const l = places().at(-1);
    return l ? l.x + l.w : NUM;
  };
  const cols = createMemo(() =>
    places().filter((p) => p.x + p.w > left() - 200 && p.x < left() + size().w + 200),
  );
  const rows = createMemo<{ row: Cell[]; i: number }[]>((last) => {
    const from = Math.max(0, Math.floor(top() / ROW) - 6);
    const to = Math.min(props.rows.length, from + Math.ceil(size().h / ROW) + 12);
    const was = new Map(last.map((l) => [l.i, l]));
    return props.rows.slice(from, to).map((row, k) => {
      const old = was.get(from + k);
      return old?.row === row ? old : { row, i: from + k };
    });
  }, []);
  createEffect(() => {
    if (props.onEnd && top() + size().h > props.rows.length * ROW - 40 * ROW) props.onEnd();
  });

  const show = (at: Spot) => {
    const p = places()[at.col];
    if (!p) return;
    const y = at.row * ROW;
    if (y < box.scrollTop) box.scrollTop = y;
    else if (y + ROW + HEAD > box.scrollTop + box.clientHeight)
      box.scrollTop = y + ROW + HEAD - box.clientHeight;
    if (p.x - NUM < box.scrollLeft) box.scrollLeft = p.x - NUM;
    else if (p.x + p.w > box.scrollLeft + box.clientWidth)
      box.scrollLeft = Math.min(p.x - NUM, p.x + p.w - box.clientWidth);
  };
  const go = (row: number, col: number) => {
    const at = {
      row: Math.max(0, Math.min(props.rows.length - 1, row)),
      col: Math.max(0, Math.min(props.columns.length - 1, col)),
    };
    props.setAt(at);
    show(at);
  };
  const key = (e: KeyboardEvent) => {
    if (e.target !== box) return;
    const at = props.at ?? { row: 0, col: 0 };
    if (props.at && props.onKey?.(e, at)) return e.preventDefault();
    const page = Math.max(1, Math.floor(size().h / ROW) - 2);
    const all = e.metaKey || e.ctrlKey;
    const to: Record<string, [number, number]> = {
      ArrowDown: [all ? props.rows.length : at.row + 1, at.col],
      ArrowUp: [all ? 0 : at.row - 1, at.col],
      ArrowRight: [at.row, all ? props.columns.length : at.col + 1],
      ArrowLeft: [at.row, all ? 0 : at.col - 1],
      PageDown: [at.row + page, at.col],
      PageUp: [at.row - page, at.col],
      Home: [all ? 0 : at.row, 0],
      End: [all ? props.rows.length : at.row, props.columns.length],
    };
    const next = to[e.key];
    if (next) go(...(props.at ? next : ([0, 0] as [number, number])));
    else if (e.key === "Enter" && props.at) props.onOpen?.(at);
    else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      const r = box.getBoundingClientRect();
      const p = places()[at.col];
      props.onMenu?.(
        at,
        r.left + (p?.x ?? 0) - box.scrollLeft + 12,
        r.top + HEAD + (at.row + 1) * ROW - box.scrollTop,
      );
    } else return;
    e.preventDefault();
  };
  const spotOf = (e: MouseEvent): Spot | null => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-row]");
    return el ? { row: Number(el.dataset.row), col: Number(el.dataset.col) } : null;
  };
  const drag = (e: PointerEvent, i: number, name: string, w: number) => {
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const x = e.clientX;
    const move = (m: PointerEvent) =>
      setDragged({ ...dragged(), [`${i} ${name}`]: Math.max(36, Math.round(w + m.clientX - x)) });
    el.addEventListener("pointermove", move);
    el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", move), {
      once: true,
    });
  };
  const id = (at: Spot) => `db-cell-${at.row}-${at.col}`;

  return (
    <div
      class="db-grid"
      ref={box}
      role="grid"
      tabIndex={0}
      aria-label={props.label}
      aria-rowcount={props.rows.length + 1}
      aria-colcount={props.columns.length}
      aria-activedescendant={props.at ? id(props.at) : undefined}
      onScroll={(e) => {
        setTop(e.currentTarget.scrollTop);
        setLeft(e.currentTarget.scrollLeft);
      }}
      onKeyDown={key}
      onMouseDown={(e) => {
        const at = spotOf(e);
        if (at) props.setAt(at);
      }}
      onDblClick={(e) => {
        const at = spotOf(e);
        if (at) props.onOpen?.(at);
      }}
      onContextMenu={(e) => {
        const at = spotOf(e);
        if (!at) return;
        e.preventDefault();
        props.setAt(at);
        props.onMenu?.(at, e.clientX, e.clientY);
      }}
    >
      <div class="db-grid-head" role="row" style={{ width: `${wide()}px`, height: `${HEAD}px` }}>
        <span class="db-num" style={{ width: `${NUM}px` }} />
        <For each={cols()}>
          {(p) => (
            <div
              class="db-col"
              role="columnheader"
              aria-sort={
                props.order?.column === p.c.name
                  ? props.order.down
                    ? "descending"
                    : "ascending"
                  : "none"
              }
              style={{ left: `${p.x}px`, width: `${p.w}px` }}
              title={`${p.c.name}: ${p.c.type}`}
            >
              <button type="button" tabIndex={-1} onClick={() => props.onOrder(p.c.name, p.i)}>
                <span class="truncate">{p.c.name}</span>
                <Show when={props.order?.column === p.c.name}>
                  <Icon name={props.order?.down ? "down" : "up"} size={11} />
                </Show>
              </button>
              <span
                class="db-edge"
                onMouseDown={noPicking}
                onPointerDown={(e) => drag(e, p.i, p.c.name, p.w)}
                onDblClick={(e) => {
                  e.stopPropagation();
                  const { [`${p.i} ${p.c.name}`]: _, ...rest } = dragged();
                  setDragged(rest);
                }}
              />
            </div>
          )}
        </For>
      </div>
      <div
        role="rowgroup"
        style={{
          position: "relative",
          width: `${wide()}px`,
          height: `${props.rows.length * ROW}px`,
        }}
      >
        <For each={rows()}>
          {(r) => (
            <div
              class="db-line"
              classList={{ on: props.at?.row === r.i }}
              role="row"
              aria-rowindex={r.i + 2}
              style={{ top: `${r.i * ROW}px`, height: `${ROW}px`, width: `${wide()}px` }}
            >
              <span class="db-num" style={{ width: `${NUM}px` }}>
                {r.i + 1}
              </span>
              <For each={cols()}>
                {(p) => {
                  const look = () => props.look?.(r.row, p.i);
                  const value = (): string | null => {
                    const l = look();
                    return l && l.value !== undefined ? l.value : textOf(r.row[p.i]);
                  };
                  const here = () => props.at?.row === r.i && props.at.col === p.i;
                  const writes = () =>
                    props.editing?.at.row === r.i && props.editing.at.col === p.i
                      ? props.editing
                      : null;
                  return (
                    <div
                      id={id({ row: r.i, col: p.i })}
                      class={`db-cell ${p.c.kind} ${look()?.cls ?? ""}`}
                      classList={{ at: here(), null: value() === null }}
                      role="gridcell"
                      tabIndex={-1}
                      aria-colindex={p.i + 1}
                      aria-selected={here()}
                      data-row={r.i}
                      data-col={p.i}
                      style={{ left: `${p.x}px`, width: `${p.w}px` }}
                    >
                      <Show
                        when={writes()}
                        fallback={
                          <span class="truncate">
                            {value() === null ? "null" : line(value() ?? "")}
                            {cut(r.row[p.i]) && look()?.value === undefined ? " …" : ""}
                          </span>
                        }
                      >
                        {(w) => (
                          <input
                            class="db-write mono"
                            aria-label={`New value of ${p.c.name}`}
                            value={w().text}
                            spellcheck={false}
                            ref={(el) =>
                              queueMicrotask(() => {
                                el.focus();
                                el.select();
                              })
                            }
                            onMouseDown={(e) => e.stopPropagation()}
                            onKeyDown={(e) => {
                              if (e.key !== "Enter" && e.key !== "Escape" && e.key !== "Tab")
                                return;
                              e.preventDefault();
                              e.stopPropagation();
                              props.onEdited?.(e.key === "Escape" ? null : e.currentTarget.value);
                              box.focus();
                              if (e.key === "Tab") go(r.i, p.i + (e.shiftKey ? -1 : 1));
                            }}
                            onBlur={(e) => writes() && props.onEdited?.(e.currentTarget.value)}
                          />
                        )}
                      </Show>
                    </div>
                  );
                }}
              </For>
            </div>
          )}
        </For>
      </div>
    </div>
  );
}
