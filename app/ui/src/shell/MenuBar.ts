/**
 * Puts the menus where the platform has them (D-250). On macOS the shell gets
 * them as data and gives back the id of what was chosen. Keys stay with the
 * page: a key that the page did not take must not run the menu's command, as
 * the key means something else where the person is.
 */
import { createEffect, onCleanup } from "solid-js";
import { runCommand } from "../core/commands";
import { isMac, keyFor } from "../core/keymap";
import { cleanMenu, type MenuEntry, openContextMenu } from "../core/menu";
import { menusNow } from "../core/menus";
import { inShell } from "../core/os";
import { allTools } from "./Dock";

interface Tauri {
  core?: { invoke(cmd: string, args: unknown): Promise<unknown> };
  event?: { listen(name: string, cb: (e: { payload: string }) => void): Promise<() => void> };
}
const tauri = () => (window as { __TAURI__?: Tauri }).__TAURI__;
/** The system has a bar for them. */
export const nativeMenus = isMac && inShell();

/** An entry as the shell reads it; `run` stays here under its id. */
export type Native =
  | "-"
  | {
      id: string;
      label: string;
      key?: string;
      checked?: boolean;
      enabled: boolean;
      items?: Native[];
    };

/** "mod+shift+o" as the system writes it; two strokes after one another have no form there. */
export function accelerator(key: string | undefined): string | undefined {
  if (!key || key.includes(" ")) return undefined;
  const parts = key.split("+");
  const last = key.endsWith("++") ? "Plus" : (parts.pop() ?? "");
  const mods = parts.filter(Boolean).map((m) => MODS[m]);
  if (!last || last === "shift" || mods.some((m) => !m)) return undefined;
  const name = NAMES[last] ?? (last.length === 1 || /^f\d+$/.test(last) ? last.toUpperCase() : "");
  // A plain letter would take it from the text.
  if (!name || (!mods.length && !/^F\d/.test(name))) return undefined;
  return [...mods, name].join("+");
}
const MODS: Record<string, string> = {
  mod: "Super",
  meta: "Super",
  ctrl: "Control",
  alt: "Alt",
  shift: "Shift",
};
const NAMES: Record<string, string> = {
  arrowup: "Up",
  arrowdown: "Down",
  arrowleft: "Left",
  arrowright: "Right",
  backspace: "Backspace",
  delete: "Delete",
  enter: "Enter",
  escape: "Escape",
  space: "Space",
  tab: "Tab",
};

/** The entries as data, and what each id does. */
export function forShell(entries: MenuEntry[], runs: Map<string, () => void>): Native[] {
  return cleanMenu(entries).map((e) => {
    if (e === "-") return e;
    const id = e.command ?? `own.${runs.size}`;
    if (!e.items) runs.set(id, e.run ?? (() => runCommand(id)));
    return {
      id,
      label: e.label,
      key: accelerator(e.keys ?? (e.command && keyFor(e.command))),
      checked: e.checked,
      enabled: !e.disabled,
      items: e.items && forShell(e.items, runs),
    };
  });
}

/** A key pressed this shortly before was meant for the page. */
const KEY_MS = 400;

/** Called once, in the window's root. */
export function useMenus() {
  if (!nativeMenus) return;
  let runs = new Map<string, () => void>();
  let sent = "";
  let timer: ReturnType<typeof setTimeout> | undefined;
  let keyAt = Number.NEGATIVE_INFINITY;
  const onKey = (e: KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey || /^F\d/.test(e.key)) keyAt = performance.now();
  };
  window.addEventListener("keydown", onKey, true);
  createEffect(() => {
    const next = new Map<string, () => void>();
    const menus = forShell(menusNow(allTools()), next);
    clearTimeout(timer);
    timer = setTimeout(() => {
      runs = next;
      const text = JSON.stringify(menus);
      if (text === sent) return;
      sent = text;
      void tauri()?.core?.invoke("set_menus", { menus });
    }, 200);
  });
  const off = tauri()?.event?.listen("menu", ({ payload: id }) => {
    const byKey = performance.now() - keyAt < KEY_MS;
    if (byKey && id !== "edit.undo" && id !== "edit.redo") return;
    runs.get(id)?.();
  });
  onCleanup(() => {
    window.removeEventListener("keydown", onKey, true);
    clearTimeout(timer);
    void off?.then((f) => f());
  });
}

/** The menus behind one button, where the system has no bar for them. */
export function openMenus(button: HTMLElement) {
  const box = button.getBoundingClientRect();
  // What is chosen is for the place that had the keyboard.
  const at = document.activeElement;
  const back = at instanceof HTMLElement && at !== document.body ? at : button;
  openContextMenu(box.left + 4, box.bottom + 2, menusNow(allTools()), { back });
}
