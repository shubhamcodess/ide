/**
 * Right-click menus. Whoever opens one passes the items for what is under the
 * pointer; items run commands (shown with their keys) or a function.
 */
import { createSignal } from "solid-js";

export interface MenuItem {
  label: string;
  /** A title row for what follows; not a choice. */
  heading?: boolean;
  /** Shown as code (the label is then read out only). */
  code?: string;
  /** Quiet text at the right, such as a file and line. */
  meta?: string;
  /** A command id: shows its key, and runs it unless `run` says what to do. */
  command?: string;
  run?: () => void;
  disabled?: boolean;
  /** Why it is disabled, shown on hover. */
  reason?: string;
  danger?: boolean;
  /** A submenu (opens to the side on hover, →, or Enter). */
  items?: MenuEntry[];
}
/** Items, with `"-"` between groups. */
export type MenuEntry = MenuItem | "-";

export const [contextMenu, setContextMenu] = createSignal<{
  x: number;
  y: number;
  items: MenuEntry[];
} | null>(null);

/** No separators at the ends or twice in a row. */
export const cleanMenu = (items: MenuEntry[]) =>
  items.filter((e, i, a) => e !== "-" || (i > 0 && i < a.length - 1 && a[i - 1] !== "-"));

export function openContextMenu(x: number, y: number, items: MenuEntry[]) {
  setContextMenu({ x, y, items: cleanMenu(items) });
}

export const closeContextMenu = () => setContextMenu(null);
