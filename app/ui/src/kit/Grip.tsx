/** An edge to drag: the width of a side list or a details pane, remembered. */
import { createSignal } from "solid-js";

export function remembered(
  key: string,
  normally: number,
): readonly [() => number, (v: number) => void];
export function remembered(
  key: string,
  normally: boolean,
): readonly [() => boolean, (v: boolean) => void];
export function remembered<T extends number | boolean>(key: string, normally: T) {
  const at = `ui.size.${key}`;
  let first = normally;
  try {
    const raw = localStorage.getItem(at);
    if (raw !== null) first = JSON.parse(raw) as T;
  } catch {
    // Unreadable: the normal size.
  }
  const [get, set] = createSignal<T>(first);
  return [
    get,
    (v: T) => {
      set(() => v);
      localStorage.setItem(at, JSON.stringify(v));
    },
  ] as const;
}

/**
 * For what is dragged: else WebKit begins to select the words beside it, and
 * scrolls them when the pointer leaves the window. Holding the pointer does not stop that.
 */
export function noPicking(e: MouseEvent & { currentTarget: HTMLElement }) {
  e.preventDefault();
  if (e.currentTarget.tabIndex >= 0) e.currentTarget.focus({ preventScroll: true });
}

/** `grows` is the way to drag to make it wider: a pane on the right grows to the left. */
export function Grip(props: {
  label: string;
  size: number;
  min: number;
  max: number;
  grows: "right" | "left";
  /** As wide as it is on screen, where the room can be less than what was wished. */
  seen?: () => number;
  set: (px: number) => void;
  /** Both sides are one surface: the edge is seen only when it is used. */
  quiet?: boolean;
}) {
  let from = 0;
  let size = 0;
  const way = () => (props.grows === "right" ? 1 : -1);
  const to = (px: number) => props.set(Math.round(Math.max(props.min, Math.min(props.max, px))));
  return (
    // biome-ignore lint/a11y/useSemanticElements: an <hr> cannot be dragged or hold a hit area
    <div
      class="gutter dir-row"
      classList={{ quiet: !!props.quiet }}
      role="separator"
      aria-orientation="vertical"
      aria-label={props.label}
      aria-valuenow={props.size}
      aria-valuemin={props.min}
      aria-valuemax={props.max}
      tabIndex={0}
      onMouseDown={noPicking}
      onPointerDown={(e) => {
        from = e.clientX;
        size = Math.min(props.size, props.seen?.() || props.size);
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={(e) => {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) to(size + (e.clientX - from) * way());
      }}
      onKeyDown={(e) => {
        const step = e.key === "ArrowRight" ? 16 : e.key === "ArrowLeft" ? -16 : 0;
        if (!step) return;
        e.preventDefault();
        to(props.size + step * way());
      }}
    />
  );
}
