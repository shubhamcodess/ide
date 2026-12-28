/**
 * The picker: one question of a command with a short list of answers (theme,
 * branch, a new name). The search for everything is in Search.tsx.
 */

import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { runCommand } from "../core/commands";
import { contextMenu, type MenuEntry, openContextMenu, setContextMenu } from "../core/menu";
import {
  closePalette,
  closeSearch,
  match,
  type PickItem,
  paletteText,
  picker,
  searchOpen,
  searchStays,
  setPaletteText,
} from "../core/palette";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { fileKind } from "../views/fileKinds";

export interface Row extends PickItem {
  hits: number[];
  score: number;
}

export function rank(items: PickItem[], q: string): Row[] {
  const out: Row[] = [];
  for (const it of items) {
    const m = match(q, it.label);
    if (m) out.push({ ...it, ...m });
  }
  return q ? out.sort((a, b) => b.score - a.score) : out;
}

const build = (text: string): Row[] => {
  const p = picker();
  if (!p) return [];
  if (p.asTyped) return p.items(text).map((it) => ({ ...it, hits: it.hits ?? [], score: 0 }));
  return rank(p.items(text), text);
};

export function Label(props: { text: string; hits: number[] }) {
  const parts = () => {
    const set = new Set(props.hits);
    const out: { t: string; hit: boolean }[] = [];
    for (const [i, ch] of [...props.text].entries()) {
      const hit = set.has(i);
      const last = out.at(-1);
      if (last && last.hit === hit) last.t += ch;
      else out.push({ t: ch, hit });
    }
    return out;
  };
  return (
    <span class="truncate pl-label">
      <For each={parts()}>{(p) => (p.hit ? <b>{p.t}</b> : p.t)}</For>
    </span>
  );
}

/** The list goes once something of the menu is chosen, and only then. */
const closing = (items: MenuEntry[]): MenuEntry[] =>
  items.map((x) => {
    if (x === "-" || x.heading) return x;
    if (x.items) return { ...x, items: closing(x.items) };
    return {
      ...x,
      run: () => {
        closePalette(false);
        if (x.run) x.run();
        else if (x.command) runCommand(x.command);
      },
    };
  });

export function Palette() {
  return (
    <Show when={picker() && !picker()?.inside}>
      <div class="catcher" onPointerDown={() => closePalette(true)} />
      <div
        class="palette pop"
        role="dialog"
        aria-label={picker()?.title}
        // The menu of a row goes when one turns to the list; another row then opens its own.
        on:pointerdown={{ handleEvent: () => setContextMenu(null), capture: true }}
        onWheel={() => setContextMenu(null)}
      >
        <PickerBody />
      </div>
    </Show>
  );
}

/** Its title, field and rows; also shown beside the results of a search. */
export function PickerBody() {
  const [sel, setSel] = createSignal(0);
  let list: HTMLDivElement | undefined;
  let field: HTMLInputElement | undefined;

  const rows = createMemo(() => build(paletteText()));

  createEffect(on([paletteText, picker], () => setSel(firstEnabled(0, 1))));
  createEffect(
    on(sel, (i) => {
      rows()[i]?.preview?.();
      list?.querySelector(`[data-i="${i}"]`)?.scrollIntoView({ block: "nearest" });
    }),
  );

  function firstEnabled(from: number, step: 1 | -1): number {
    const r = rows();
    for (let i = from; i >= 0 && i < r.length; i += step) if (!r[i]?.disabled) return i;
    return Math.max(0, Math.min(from, r.length - 1));
  }

  /** Beside the row, or where the pointer is. */
  const actions = (i: number, at?: { x: number; y: number }) => {
    const items = rows()[i]?.menu?.();
    const r = list?.querySelector(`[data-i="${i}"]`)?.getBoundingClientRect();
    if (!items || !r) return;
    setSel(i);
    openContextMenu(at?.x ?? r.right + 6, at?.y ?? r.top - 4, closing(items), {
      back: field?.parentElement ?? undefined,
    });
  };
  const direct = (i: number) => {
    const go = rows()[i]?.direct;
    if (!go) return accept(i);
    closePalette(false);
    go();
  };

  const accept = (i: number) => {
    const row = rows()[i];
    if (!row || row.disabled) return;
    if (row.menu) return actions(i);
    if (row.stay) return row.run();
    const inside = picker()?.inside;
    closePalette(false);
    row.run();
    // Done, unless it asks more or the search was told to stay.
    if (inside && !picker() && searchOpen() && !searchStays()) closeSearch();
  };

  /** Right first goes through the text one typed. */
  const atEnd = () => (field?.selectionStart ?? 0) === paletteText().length;
  const key = (e: KeyboardEvent) => {
    const n = rows().length;
    if (e.key === "ArrowDown") setSel((s) => firstEnabled(Math.min(s + 1, n - 1), 1));
    else if (e.key === "ArrowUp") setSel((s) => firstEnabled(Math.max(s - 1, 0), -1));
    else if (e.key === "PageDown") setSel((s) => firstEnabled(Math.min(s + 10, n - 1), 1));
    else if (e.key === "PageUp") setSel((s) => firstEnabled(Math.max(s - 10, 0), -1));
    else if (e.key === "Enter") (e.metaKey || e.ctrlKey ? direct : accept)(sel());
    else if (e.key === "ArrowRight" && rows()[sel()]?.menu && atEnd()) actions(sel());
    else if (!paletteText() && e.key === (rows()[sel()]?.open ? "ArrowLeft" : "ArrowRight")) {
      if (rows()[sel()]?.open === undefined) return;
      accept(sel());
    } else if (e.key === "Escape") closePalette(true);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <>
      <Show when={picker()}>
        {(p) => (
          <div class="pl-title">
            <span class="truncate grow">{p().title}</span>
            <span class="pl-says">{p().says?.()}</span>
            <For each={p().tools}>
              {(t) => (
                <button
                  type="button"
                  class="btn ghost sm"
                  title={t.title}
                  aria-busy={t.busy()}
                  disabled={t.busy()}
                  // The field keeps the keyboard.
                  onPointerDown={(e) => e.preventDefault()}
                  onClick={() => t.run()}
                >
                  <Show when={!t.busy()} fallback={<span class="busy-ring" aria-hidden="true" />}>
                    <Icon name={t.icon} size={13} />
                  </Show>
                  {t.label}
                </button>
              )}
            </For>
          </div>
        )}
      </Show>
      <div class="pl-input">
        <Icon name="search" size={14} />
        <input
          ref={(el) => {
            field = el;
            queueMicrotask(() => {
              el.focus();
              // A starting name (renaming) is selected up to its extension.
              const init = picker()?.initial;
              if (init) {
                const dot = init.lastIndexOf(".");
                el.setSelectionRange(0, dot > 0 ? dot : init.length);
              }
            });
          }}
          value={paletteText()}
          placeholder={picker()?.placeholder ?? ""}
          spellcheck={false}
          autocomplete="off"
          aria-controls="palette-list"
          aria-activedescendant={`pl-opt-${sel()}`}
          onInput={(e) => setPaletteText(e.currentTarget.value)}
          onKeyDown={key}
        />
      </div>
      <div class="pl-list scroll" id="palette-list" role="listbox" ref={list}>
        <For each={rows()} fallback={<div class="pl-empty">Nothing matches.</div>}>
          {(row, i) => (
            <>
              <Show when={row.group && (i() === 0 || rows()[i() - 1]?.group !== row.group)}>
                <div class="pl-group" classList={{ first: i() === 0 }}>
                  {row.group}
                </div>
              </Show>
              <div
                class="pl-row"
                classList={{ on: sel() === i(), disabled: !!row.disabled }}
                role="option"
                id={`pl-opt-${i()}`}
                tabIndex={-1}
                aria-selected={sel() === i()}
                title={row.description ? `${row.label}\n${row.description}` : row.label}
                aria-label={
                  row.open === undefined
                    ? undefined
                    : `${row.label}, ${row.description}, ${row.open ? "open" : "closed"}`
                }
                style={
                  row.depth ? { "padding-left": `calc(var(--sp-5) + ${row.depth * 16}px)` } : {}
                }
                data-i={i()}
                onPointerMove={() =>
                  !row.disabled && !contextMenu() && sel() !== i() && setSel(i())
                }
                onPointerDown={(e) => {
                  e.preventDefault();
                  // The other button, and Ctrl on a Mac, ask for the menu.
                  if (e.button || (e.ctrlKey && row.menu)) return;
                  (e.metaKey ? direct : accept)(i());
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  actions(i(), { x: e.clientX, y: e.clientY });
                }}
              >
                <Show when={row.open !== undefined}>
                  <Icon name="chevron" size={12} class={row.open ? "" : "rot"} />
                </Show>
                <Show when={row.file}>{(p) => <FileIcon kind={fileKind(p())} />}</Show>
                <Show when={row.icon}>{(ic) => <Icon name={ic()} size={14} />}</Show>
                <Label text={row.label} hits={row.hits} />
                <Show when={row.description}>
                  <span class="pl-desc truncate">{row.description}</span>
                </Show>
                <span class="grow" />
                <Keys keys={row.keys} />
                <Show when={row.menu}>
                  <span class="menu-sub" aria-hidden="true">
                    ›
                  </span>
                </Show>
              </div>
            </>
          )}
        </For>
      </div>
    </>
  );
}
