/**
 * Focus manager (northstar §24.2): every stack is reachable from the keyboard,
 * F6 cycles stacks, and Esc returns to the editor.
 */
import { activeSurface } from "../editor/state";
import { focusStack, stacks, ws } from "./layout";

function focusInside(id: string) {
  queueMicrotask(() => {
    const el = document.querySelector<HTMLElement>(`.stack[data-stack="${id}"] .tab.on`);
    el?.focus();
  });
}

/** Move focus to the next (1) or previous (-1) visible stack. */
export function cycleFocus(dir: 1 | -1) {
  const w = ws();
  if (!w) return;
  const shown = new Set(
    [...document.querySelectorAll<HTMLElement>(".stack[data-stack]")].map((e) => e.dataset.stack),
  );
  const order = stacks(w.layout)
    .map((s) => s.id)
    .filter((id) => shown.has(id));
  if (!order.length) return;
  const at = order.indexOf(w.focus);
  const id = order[(at + dir + order.length) % order.length] ?? order[0];
  if (!id) return;
  focusStack(id);
  focusInside(id);
}

/** Back to the editor that last had focus, or to the centre stack. */
export function focusEditor() {
  const s = activeSurface();
  if (s) {
    s.focus();
    return;
  }
  focusStack("main");
  focusInside("main");
}
