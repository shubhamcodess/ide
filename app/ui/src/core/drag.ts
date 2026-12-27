/**
 * Dragging a file, a view (its tab or its icon) or a row onto something that
 * takes it. Built on pointer events: the desktop shell keeps the system's drag
 * and drop to itself, so `draggable` never works there.
 */
import { createSignal } from "solid-js";
import type { AgentLog } from "./agentPrefs";

export interface Dragged {
  /** Only a target of the same kind sees it; a file when left out. */
  kind?: "file" | "view" | "commit" | "session" | "log";
  /** Full path on disk; the id of a view, the place of a row. */
  path: string;
  dir: boolean;
  name: string;
  /** The full path of the file a view shows, for a target that takes views as files. */
  file?: string;
  /** The log or terminal it shows, for a target that takes those. */
  log?: AgentLog;
  /** Every full path that goes along, when several are chosen. */
  all?: string[];
}
export interface Over {
  d: Dragged;
  under: Element;
  x: number;
  y: number;
}
interface Target {
  kind?: Dragged["kind"];
  /** A view that shows a file is taken as that file. */
  views?: boolean;
  /** Whatever shows a log or a terminal is taken as that. */
  logs?: boolean;
  /** What letting go would do, or null when it does not take this. */
  hint: (d: Dragged, under: Element, at: Over) => string | null;
  drop: (d: Dragged, under: Element, at: Over) => void;
  /** Follows the pointer over it (null once it left), for one that marks its own parts. */
  over?: (at: Over | null) => void;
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
    // One inside another takes it before that one does.
    const here = [...targets].filter(([el]) => under && el.contains(under));
    here.sort(([a], [b]) => (a.contains(b) ? 1 : -1));
    for (const [el, t] of here) {
      if (!under) continue;
      if ((t.kind ?? "file") === (what.kind ?? "file"))
        return { el, t, under, place: { d: what, under, x, y } };
      if (t.logs && what.log) return { el, t, under, place: { d: what, under, x, y } };
      if (t.views && what.file) {
        const d: Dragged = { path: what.file, dir: false, name: what.name };
        return { el, t, under, place: { d, under, x, y } };
      }
    }
    return null;
  };
  // WebKit would choose the words the pointer passes on its way.
  const still = (s: Event) => s.preventDefault();
  const mark = (el: Element | null) => {
    if (over === el) return;
    over?.classList.remove("drop-here");
    el?.classList.add("drop-here");
    over = el;
  };
  const move = (m: PointerEvent) => {
    if (!on && Math.hypot(m.clientX - clientX, m.clientY - clientY) < 6) return;
    if (!on) document.body.classList.add("dragging");
    on = true;
    const hit = at(m.clientX, m.clientY);
    const hint = hit?.t.hint(hit.place.d, hit.under, hit.place) ?? null;
    mark(hint && hit && !hit.t.over ? hit.el : null);
    if (into !== (hit?.t ?? null)) into?.over?.(null);
    into = hit?.t ?? null;
    if (hit) into?.over?.(hit.place);
    setDragLabel({ x: m.clientX, y: m.clientY, text: hint ?? what.name, takes: !!hint });
  };
  const end = () => {
    mark(null);
    into?.over?.(null);
    into = null;
    setDragLabel(null);
    document.body.classList.remove("dragging");
    document.removeEventListener("selectstart", still);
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
    if (hit?.t.hint(hit.place.d, hit.under, hit.place))
      hit.t.drop(hit.place.d, hit.under, hit.place);
  };
  const key = (k: KeyboardEvent) => {
    if (k.key !== "Escape" || !on) return;
    k.preventDefault();
    k.stopPropagation();
    end();
  };
  document.addEventListener("selectstart", still);
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", end);
  window.addEventListener("blur", end);
  window.addEventListener("keydown", key, true);
}
