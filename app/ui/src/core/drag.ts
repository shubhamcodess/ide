/**
 * Dragging a file or folder from a list onto something that takes it. Built on
 * pointer events: the desktop shell keeps the system's drag and drop to itself.
 */
import { createSignal } from "solid-js";

export interface Dragged {
  /** Full path on disk. */
  path: string;
  dir: boolean;
  name: string;
  /** Every full path that goes along, when several are chosen. */
  all?: string[];
}
interface Target {
  /** What letting go would do, or null when it does not take this. */
  hint: (d: Dragged, under: Element) => string | null;
  drop: (d: Dragged, under: Element) => void;
  /** Follows the pointer over it (null once it left), for one that marks its own parts. */
  over?: (at: { d: Dragged; under: Element; y: number } | null) => void;
}

const targets = new Map<Element, Target>();
/** Takes things dropped on an element; returns how to stop. */
export function dropTarget(el: Element, t: Target): () => void {
  targets.set(el, t);
  return () => targets.delete(el);
}

/** What is being dragged, for the label at the pointer. */
export const [dragLabel, setDragLabel] = createSignal<{
  x: number;
  y: number;
  text: string;
  takes: boolean;
} | null>(null);

/** Starts once the pointer has moved a little, so a click stays a click. */
export function dragFrom(e: PointerEvent, what: Dragged) {
  if (e.button !== 0 || e.pointerType === "touch") return;
  const { clientX, clientY } = e;
  let on = false;
  let over: Element | null = null;
  let into: Target | null = null;
  const at = (x: number, y: number) => {
    const under = document.elementFromPoint(x, y);
    for (const [el, t] of targets) if (under && el.contains(under)) return { el, t, under };
    return null;
  };
  const mark = (el: Element | null) => {
    if (over === el) return;
    over?.classList.remove("drop-here");
    el?.classList.add("drop-here");
    over = el;
  };
  const move = (m: PointerEvent) => {
    if (!on && Math.hypot(m.clientX - clientX, m.clientY - clientY) < 6) return;
    on = true;
    const hit = at(m.clientX, m.clientY);
    const hint = hit?.t.hint(what, hit.under) ?? null;
    mark(hint && hit && !hit.t.over ? hit.el : null);
    if (into !== (hit?.t ?? null)) into?.over?.(null);
    into = hit?.t ?? null;
    if (hit) into?.over?.({ d: what, under: hit.under, y: m.clientY });
    setDragLabel({ x: m.clientX, y: m.clientY, text: hint ?? what.name, takes: !!hint });
  };
  const end = () => {
    mark(null);
    into?.over?.(null);
    into = null;
    setDragLabel(null);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", end);
    window.removeEventListener("blur", end);
    window.removeEventListener("keydown", key, true);
  };
  const up = (u: PointerEvent) => {
    const hit = on ? at(u.clientX, u.clientY) : null;
    if (on) {
      // Letting go over the row it came from is not a click on it.
      const swallow = (c: Event) => {
        c.stopPropagation();
        c.preventDefault();
      };
      window.addEventListener("click", swallow, true);
      setTimeout(() => window.removeEventListener("click", swallow, true));
    }
    end();
    if (hit?.t.hint(what, hit.under)) hit.t.drop(what, hit.under);
  };
  const key = (k: KeyboardEvent) => {
    if (k.key !== "Escape" || !on) return;
    k.preventDefault();
    k.stopPropagation();
    end();
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", end);
  window.addEventListener("blur", end);
  window.addEventListener("keydown", key, true);
}
