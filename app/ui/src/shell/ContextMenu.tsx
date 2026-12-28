/**
 * The right-click menu (docs/ui.md "Context menu"): keys beside each item,
 * submenus to the side, ↑ ↓ Home End to move, → or Enter to open a submenu,
 * ← or Esc to close it.
 */
import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { runCommand } from "../core/commands";
import {
  cleanMenu,
  closeContextMenu,
  contextMenu,
  type MenuEntry,
  type MenuItem,
} from "../core/menu";
import { tokens } from "../editor/hoverText";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";

/** Keeps a menu inside the window; `side` is the item it opened from. */
function place(el: HTMLElement, x: number, y: number, side?: DOMRect, above?: number) {
  const r = el.getBoundingClientRect();
  let left = x;
  if (left + r.width > window.innerWidth - 4)
    left = side ? Math.max(4, side.left - r.width) : window.innerWidth - r.width - 4;
  const low = above === undefined ? window.innerHeight - 4 : Math.max(above, r.height + 4);
  const top = y + r.height > window.innerHeight - 4 ? Math.max(4, low - r.height) : y;
  el.style.left = `${Math.max(4, left)}px`;
  el.style.top = `${top}px`;
}

function Panel(props: {
  items: MenuEntry[];
  x: number;
  y: number;
  side?: DOMRect;
  depth: number;
  width?: number;
  above?: number;
  onBack?: () => void;
}) {
  let el: HTMLDivElement | undefined;
  const [sub, setSub] = createSignal<{ i: number; items: MenuEntry[]; rect: DOMRect } | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));
  const signs = () => props.items.some((x) => x !== "-" && (x.icon || x.sign));

  createEffect(() => {
    if (!el) return;
    place(el, props.x, props.y, props.side, props.above);
    (
      el.querySelector<HTMLElement>(".menu-item[aria-checked=true]:not(:disabled)") ??
      el.querySelector<HTMLElement>(".menu-item:not(:disabled)") ??
      // Nothing to choose: the keyboard still belongs to the menu, for Escape.
      el
    ).focus();
  });

  const open = (i: number, item: MenuItem, target: HTMLElement, focus: boolean) => {
    if (!item.items || item.disabled) return;
    setSub({ i, items: cleanMenu(item.items), rect: target.getBoundingClientRect() });
    // Opened by hover, the pointer keeps the parent menu's keyboard.
    if (!focus) queueMicrotask(() => target.focus());
  };
  const run = (i: number, item: MenuItem, target: HTMLElement) => {
    if (item.disabled) return;
    if (item.items) {
      open(i, item, target, true);
      return;
    }
    closeContextMenu();
    if (item.run) item.run();
    else if (item.command) runCommand(item.command);
  };

  // Typing goes to the next item that has those letters (long lists of classes).
  let typed = "";
  let typedAt = 0;
  const seek = (key: string, items: HTMLElement[], at: number) => {
    const now = performance.now();
    typed = now - typedAt > 800 ? key : typed + key;
    typedAt = now;
    const from = typed.length > 1 ? Math.max(0, at) : at + 1;
    const order = [...items.slice(from), ...items.slice(0, from)];
    const want = typed.toLowerCase();
    const text = (i: HTMLElement) => (i.textContent ?? "").toLowerCase();
    (
      order.find((i) => text(i).startsWith(want)) ?? order.find((i) => text(i).includes(want))
    )?.focus();
  };

  const onKey = (e: KeyboardEvent) => {
    const items = [
      ...(el?.querySelectorAll<HTMLElement>(":scope > .menu-item:not(:disabled)") ?? []),
    ];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape") {
      if (props.onBack) props.onBack();
      else closeContextMenu();
    } else if (e.key === "ArrowLeft" && props.onBack) props.onBack();
    // One that belongs to a row or a box goes back to it the same way.
    else if (e.key === "ArrowLeft" && contextMenu()?.back) closeContextMenu();
    else if (e.key === "ArrowDown") items[(at + 1) % items.length]?.focus();
    else if (e.key === "ArrowUp") items[(at - 1 + items.length) % items.length]?.focus();
    else if (e.key === "Home") items[0]?.focus();
    else if (e.key === "End") items.at(-1)?.focus();
    else if (e.key === "ArrowRight") (document.activeElement as HTMLElement | null)?.click();
    else if (e.key.length === 1 && e.key !== " " && !e.metaKey && !e.ctrlKey && !e.altKey)
      seek(e.key, items, at);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <>
      <div
        class="menu pop context-menu"
        role="menu"
        tabindex={-1}
        ref={el}
        onKeyDown={onKey}
        style={{
          left: `${props.x}px`,
          top: `${props.y}px`,
          // Over every panel and card it can be opened in.
          "z-index": 600 + props.depth,
          "min-width": props.width ? `${props.width}px` : undefined,
        }}
      >
        <For each={props.items}>
          {(item, i) =>
            item === "-" ? (
              <hr />
            ) : item.heading ? (
              <div class="menu-heading">{item.label}</div>
            ) : (
              // biome-ignore lint/a11y/useAriaPropsSupportedByRole: aria-checked comes only with the radio role
              <button
                type="button"
                role={item.checked === undefined ? "menuitem" : "menuitemradio"}
                aria-checked={item.checked}
                class="menu-item"
                classList={{ danger: item.danger, on: sub()?.i === i() }}
                aria-haspopup={item.items ? "menu" : undefined}
                aria-expanded={item.items ? sub()?.i === i() : undefined}
                disabled={item.disabled}
                title={item.disabled ? item.reason : undefined}
                onClick={(e) => run(i(), item, e.currentTarget)}
                onPointerEnter={(e) => {
                  clearTimeout(timer);
                  const t = e.currentTarget;
                  timer = setTimeout(() => {
                    if (item.items) open(i(), item, t, false);
                    else setSub(null);
                  }, 120);
                }}
              >
                <Show when={item.checked !== undefined}>
                  <span class="menu-check">
                    <Show when={item.checked}>
                      <Icon name="check" size={13} />
                    </Show>
                  </span>
                </Show>
                <Show when={signs()}>
                  <span class="menu-icon">
                    <Show when={item.icon} fallback={item.sign?.()}>
                      {(name) => <Icon name={name()} size={15} />}
                    </Show>
                  </span>
                </Show>
                <Show
                  when={item.code}
                  fallback={
                    <span class="grow menu-words">
                      <span class="truncate">{item.label}</span>
                      <Show when={item.about}>
                        <span class="menu-about">{item.about}</span>
                      </Show>
                    </span>
                  }
                >
                  {(code) => (
                    <span class="menu-code" role="img" aria-label={item.label}>
                      <For each={tokens(code())}>
                        {(t) => (t.cls ? <span class={t.cls}>{t.text}</span> : t.text)}
                      </For>
                    </span>
                  )}
                </Show>
                <Show when={item.meta}>
                  <span class="menu-meta">{item.meta}</span>
                </Show>
                <Show when={item.items}>
                  <span class="menu-sub" aria-hidden="true">
                    ›
                  </span>
                </Show>
                <Show when={!item.items && item.command}>
                  {(c) =>
                    item.keys ? <Keys keys={item.keys} /> : <Keys command={c() as string} />
                  }
                </Show>
              </button>
            )
          }
        </For>
      </div>
      <Show when={sub()}>
        {(s) => (
          <Panel
            items={s().items}
            x={s().rect.right}
            y={s().rect.top - 4}
            side={s().rect}
            depth={props.depth + 1}
            onBack={() => {
              const i = s().i;
              setSub(null);
              el?.querySelectorAll<HTMLElement>(":scope > .menu-item")[
                props.items.slice(0, i).filter((x) => x !== "-").length
              ]?.focus();
            }}
          />
        )}
      </Show>
    </>
  );
}

export function ContextMenu() {
  const onBlur = () => closeContextMenu();
  window.addEventListener("blur", onBlur);
  window.addEventListener("resize", onBlur);
  onCleanup(() => {
    window.removeEventListener("blur", onBlur);
    window.removeEventListener("resize", onBlur);
  });
  return (
    <Show when={contextMenu()} keyed>
      {(m) => (
        <>
          {/* biome-ignore lint/a11y/noStaticElementInteractions: closes the menu; Escape does the same */}
          <div
            class="scrim"
            onPointerDown={closeContextMenu}
            onContextMenu={(e) => {
              e.preventDefault();
              closeContextMenu();
            }}
          />
          <Panel items={m.items} x={m.x} y={m.y} depth={0} width={m.width} above={m.above} />
        </>
      )}
    </Show>
  );
}
