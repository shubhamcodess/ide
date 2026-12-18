/** The right-click menu (docs/ui.md "Menu"): keys beside each item, arrows and Enter. */
import { createEffect, For, onCleanup, Show } from "solid-js";
import { runCommand } from "../core/commands";
import { closeContextMenu, contextMenu, type MenuItem } from "../core/menu";
import { Keys } from "../kit/Keys";

export function ContextMenu() {
  let el: HTMLDivElement | undefined;

  const run = (item: MenuItem) => {
    if (item.disabled) return;
    closeContextMenu();
    if (item.command) runCommand(item.command);
    else item.run?.();
  };

  // Keep the menu inside the window and give it the keyboard.
  createEffect(() => {
    const m = contextMenu();
    if (!m || !el) return;
    const r = el.getBoundingClientRect();
    const x = Math.max(4, Math.min(m.x, window.innerWidth - r.width - 4));
    const y = m.y + r.height > window.innerHeight - 4 ? Math.max(4, m.y - r.height) : m.y;
    el.style.left = `${x}px`;
    el.style.top = `${y}px`;
    el.querySelector<HTMLElement>(".menu-item:not(:disabled)")?.focus();
  });

  const onKey = (e: KeyboardEvent) => {
    const items = [...(el?.querySelectorAll<HTMLElement>(".menu-item:not(:disabled)") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape") closeContextMenu();
    else if (e.key === "ArrowDown") items[(at + 1) % items.length]?.focus();
    else if (e.key === "ArrowUp") items[(at - 1 + items.length) % items.length]?.focus();
    else if (e.key === "Home") items[0]?.focus();
    else if (e.key === "End") items.at(-1)?.focus();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const onBlur = () => closeContextMenu();
  window.addEventListener("blur", onBlur);
  window.addEventListener("resize", onBlur);
  onCleanup(() => {
    window.removeEventListener("blur", onBlur);
    window.removeEventListener("resize", onBlur);
  });

  return (
    <Show when={contextMenu()}>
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
          <div
            class="menu pop context-menu"
            role="menu"
            ref={el}
            onKeyDown={onKey}
            style={{ left: `${m().x}px`, top: `${m().y}px` }}
          >
            <For each={m().items}>
              {(item) =>
                item === "-" ? (
                  <hr />
                ) : (
                  <button
                    type="button"
                    role="menuitem"
                    class="menu-item"
                    classList={{ danger: item.danger }}
                    disabled={item.disabled}
                    title={item.disabled ? item.reason : undefined}
                    onClick={() => run(item)}
                  >
                    <span class="truncate">{item.label}</span>
                    <Show when={item.command}>{(c) => <Keys command={c()} />}</Show>
                  </button>
                )
              }
            </For>
          </div>
        </>
      )}
    </Show>
  );
}
