/**
 * What a program prints, the same in the Run and the Tests window: coloured,
 * following its end until one scrolls up, with places that open and the frames
 * of libraries folded.
 */
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { call } from "../core/rpc";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { isLibraryFrame, type Link, paint, plain } from "../editor/logPaint";
import { relative } from "../editor/navigate";
import { Icon } from "./icons";
import { VirtualList } from "./VirtualList";

export interface OutLine {
  n: number;
  text: string;
  level?: string;
}
type Row = OutLine | { fold: number; count: number };
const ROW = 18;
const WRAPPED = 1500;
/** Fewer library frames in a row than this are shown. */
const FOLD = 3;

/** The rows to draw: runs of library frames as one, unless opened. */
export function foldFrames(lines: OutLine[], opened: ReadonlySet<number>): Row[] {
  const out: Row[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] as OutLine;
    let end = i;
    while (end < lines.length && isLibraryFrame(plain((lines[end] as OutLine).text))) end++;
    if (end - i >= FOLD && !opened.has(line.n)) {
      out.push({ fold: line.n, count: end - i });
      i = end - 1;
    } else if (end > i) {
      out.push(...lines.slice(i, end));
      i = end - 1;
    } else out.push(line);
  }
  return out;
}

const places = new Map<string, Promise<string | null>>();
/** Opens what a line names: a page, a file, or the source of a class. */
export async function openLink(link: Link, root: string) {
  if (link.kind === "web") return void openWeb(link.url);
  let file: string | null = link.kind === "file" ? link.path : null;
  if (link.kind === "class") {
    const key = `${root}\n${link.name}`;
    const asked =
      places.get(key) ??
      call<{ source: string | null }>("run.source", { root, class: link.name }).then(
        (r) => r.source,
        () => null,
      );
    places.set(key, asked);
    file = await asked;
    // It may be written a moment later.
    if (!file) places.delete(key);
  }
  if (!file)
    return notify({
      kind: "info",
      text: `${link.kind === "class" ? link.name : "It"} is not in this repository.`,
    });
  const at = relative(file) ?? { root, path: file.replace(`${root}/`, "") };
  goTo(at.root, at.path, link.line, link.kind === "file" ? link.col : undefined);
}

/** One output with its tools; `lines` may grow all the time. */
export function createOutput(lines: () => OutLine[], root: () => string, clear?: () => void) {
  const [words, setWords] = createSignal("");
  const [wrap, setWrap] = createSignal(false);
  const [follow, setFollow] = createSignal(true);
  const [opened, setOpened] = createSignal<ReadonlySet<number>>(new Set());
  let box: HTMLElement | undefined;
  let was = 0;

  const rows = createMemo<Row[]>(() => {
    const q = words().trim().toLowerCase();
    return q
      ? lines().filter((l) => l.text.toLowerCase().includes(q))
      : foldFrames(lines(), opened());
  });
  const toEnd = () => box?.scrollTo(0, box.scrollHeight);
  createEffect(
    on([rows, follow, wrap], () => {
      if (!follow()) return;
      queueMicrotask(toEnd);
      // Once more when the new rows have their height.
      requestAnimationFrame(() => follow() && toEnd());
    }),
  );
  const watch = (el: HTMLElement) => {
    box = el;
    was = 0;
    // The hand on the wheel is asked first: a new line in between must not pull back.
    el.addEventListener(
      "wheel",
      (e) => {
        if (e.deltaY < 0 && el.scrollHeight > el.clientHeight && el.scrollTop > 0) setFollow(false);
      },
      { passive: true },
    );
    el.addEventListener(
      "scroll",
      () => {
        const top = el.scrollTop;
        const left = el.scrollHeight - el.clientHeight - top;
        // Up leaves the end, however little; down to the end follows again.
        if (top < was && left > 1) setFollow(false);
        else if (top > was && left < ROW / 2) setFollow(true);
        was = top;
      },
      { passive: true },
    );
    // Opened, made larger or shown again: the end stays the end.
    const size = new ResizeObserver(() => requestAnimationFrame(() => follow() && toEnd()));
    size.observe(el);
    onCleanup(() => size.disconnect());
  };
  /** Brings a line into view, a little below the top. */
  const reveal = (n: number) => {
    setFollow(false);
    setWords("");
    setWrap(false);
    requestAnimationFrame(() => {
      const at = rows().findIndex((r) => !("fold" in r) && r.n === n);
      if (at >= 0) box?.scrollTo(0, Math.max(0, (at - 2) * ROW));
    });
  };
  const copy = () =>
    void copyText(
      (words() ? (rows() as OutLine[]) : lines()).map((l) => plain(l.text)).join("\n"),
      "Output copied",
    );

  const One = (p: { row: Row }) =>
    "fold" in p.row ? (
      <div class="run-line mono">
        <button
          type="button"
          class="log-fold"
          onClick={() => {
            const at = (p.row as { fold: number }).fold;
            setOpened((s) => new Set([...s, at]));
          }}
        >
          {p.row.count} frames of libraries
        </button>
      </div>
    ) : (
      <div class="run-line mono">
        <For each={paint(p.row.text || " ", p.row.level)}>
          {(piece) =>
            piece.link ? (
              <button
                type="button"
                class={`link ${piece.cls ?? ""}`}
                onClick={() => piece.link && void openLink(piece.link, root())}
              >
                {piece.text}
              </button>
            ) : (
              <span class={piece.cls}>{piece.text}</span>
            )
          }
        </For>
      </div>
    );

  const Tools = () => (
    <>
      <input
        class="input run-filter"
        placeholder="Filter output"
        aria-label="Filter output"
        value={words()}
        onInput={(e) => setWords(e.currentTarget.value)}
      />
      <button
        type="button"
        class="icon-btn"
        classList={{ on: follow() }}
        aria-pressed={follow()}
        title="Follow the end"
        aria-label="Follow the end"
        onClick={() => setFollow(!follow())}
      >
        <Icon name="toEnd" size={14} />
      </button>
      <button
        type="button"
        class="icon-btn"
        classList={{ on: wrap() }}
        aria-pressed={wrap()}
        title="Wrap long lines"
        aria-label="Wrap long lines"
        onClick={() => setWrap(!wrap())}
      >
        <Icon name="wrap" size={14} />
      </button>
      <button
        type="button"
        class="icon-btn"
        title="Copy the output"
        aria-label="Copy the output"
        onClick={copy}
      >
        <Icon name="copy" size={14} />
      </button>
      <Show when={clear}>
        <button
          type="button"
          class="icon-btn"
          title="Clear"
          aria-label="Clear"
          onClick={() => clear?.()}
        >
          <Icon name="trash" size={14} />
        </button>
      </Show>
    </>
  );
  const Lines = () => (
    <Show
      when={wrap()}
      fallback={
        <VirtualList
          items={rows()}
          rowHeight={ROW}
          class="run-out grow selectable"
          label="Output"
          ref={watch}
        >
          {(r) => <One row={r} />}
        </VirtualList>
      }
    >
      {/* Wrapped lines have no fixed height: the last part is shown. */}
      <div class="run-out grow selectable wrap" ref={watch}>
        <For each={rows().slice(-WRAPPED)}>{(r) => <One row={r} />}</For>
      </div>
    </Show>
  );
  return { Tools, Lines, follow, setFollow, reveal };
}
