/** A small panel at the button it belongs to; Escape or a click elsewhere closes it. */
import { type JSX, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";

export function Popover(props: {
  label: string;
  /** The button it hangs at, and gives the keyboard back to. */
  at: HTMLElement;
  width: number;
  close: () => void;
  children: JSX.Element;
}) {
  let box!: HTMLDivElement;
  const place = () => {
    const r = props.at.getBoundingClientRect();
    const h = box.offsetHeight;
    const left = Math.min(r.left, window.innerWidth - props.width - 8);
    // Above when there is room, as its buttons are low in the window.
    const top =
      r.top - h - 6 > 8 ? r.top - h - 6 : Math.min(r.bottom + 6, window.innerHeight - h - 8);
    box.style.left = `${Math.max(8, left)}px`;
    box.style.top = `${Math.max(8, top)}px`;
  };
  // Heard everywhere: the button one pressed in it may be gone, and the focus with it.
  const key = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    e.preventDefault();
    e.stopPropagation();
    close();
  };
  onMount(() => {
    place();
    document.addEventListener("keydown", key);
    box.focus({ preventScroll: true });
    const watch = new ResizeObserver(place);
    watch.observe(box);
    window.addEventListener("resize", place);
    onCleanup(() => {
      document.removeEventListener("keydown", key);
      watch.disconnect();
      window.removeEventListener("resize", place);
    });
  });
  const close = () => {
    props.close();
    props.at.focus({ preventScroll: true });
  };
  return (
    <Portal>
      <div class="scrim" onPointerDown={close} />
      <div
        class="pop popover"
        role="dialog"
        aria-label={props.label}
        tabIndex={-1}
        ref={box}
        style={{ width: `${props.width}px` }}
      >
        {props.children}
      </div>
    </Portal>
  );
}
