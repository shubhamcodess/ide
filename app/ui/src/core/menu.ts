/**
 * Right-click menus. Whoever opens one passes the items for what is under the
 * pointer; items run commands (shown with their keys) or a function.
 */
import { createSignal, type JSX } from "solid-js";
import type { IconName } from "../kit/icons";

export interface MenuItem {
  label: string;
  /** A sign before the label; the others of its menu keep their place for it. */
  icon?: IconName;
  /** Drawn in place of the icon, such as the mark of an agent. */
  sign?: () => JSX.Element;
  /** A title row for what follows; not a choice. */
  heading?: boolean;
  /** Shown as code (the label is then read out only). */
  code?: string;
  /** Quiet text at the right, such as a file and line. */
  meta?: string;
  /** A quiet second line: what this choice is good for. */
  about?: string;
  /** A command id: shows its key, and runs it unless `run` says what to do. */
  command?: string;
  /** A key that is not in the keymap: the system's own, such as that of Copy. */
  keys?: string;
  run?: () => void;
  disabled?: boolean;
  /** Why it is disabled, shown on hover. */
  reason?: string;
  danger?: boolean;
  /** In a list to choose from: this is the one chosen now, or not. */
  checked?: boolean;
  /** A submenu (opens to the side on hover, →, or Enter). */
  items?: MenuEntry[];
}
/** Items, with `"-"` between groups. */
export type MenuEntry = MenuItem | "-";

export const [contextMenu, setContextMenu] = createSignal<{
  x: number;
  y: number;
  items: MenuEntry[];
  /** At least this wide: a list under the box it belongs to. */
  width?: number;
  /** Without room below, it ends here: over the box it belongs to. */
  above?: number;
  /** Gets the keyboard back when the menu goes. */
  back?: HTMLElement;
} | null>(null);

/** No separators at the ends or twice in a row. */
export const cleanMenu = (items: MenuEntry[]) =>
  items.filter((e, i, a) => e !== "-" || (i > 0 && i < a.length - 1 && a[i - 1] !== "-"));

export function openContextMenu(
  x: number,
  y: number,
  items: MenuEntry[],
  more?: { width?: number; above?: number; back?: HTMLElement },
) {
  setContextMenu({ x, y, items: cleanMenu(items), ...more });
}

export const closeContextMenu = () => {
  const back = contextMenu()?.back;
  setContextMenu(null);
  if (back?.isConnected) (back.querySelector("input") ?? back).focus();
};
