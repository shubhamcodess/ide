/**
 * Hints on hover, one look for the whole app (docs/ui.md §9a). Every `title`
 * in the app is shown here in place of the system's own: while the pointer is
 * on it the attribute is taken away, and put back when it leaves.
 */
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { hintParts } from "./hintText";

const WAIT = 450;
/** From one button to the next there is no wait. */
const WARM = 400;
const GAP = 6;

export function Hints() {
  const [text, setText] = createSignal("");
  let box: HTMLDivElement | undefined;
  let on: Element | null = null;
  let title = "";
  let timer = 0;
  let hidden = 0;
  let point = { x: 0, y: 0 };

  const place = () => {
    if (!box || !on) return;
    const a = on.getBoundingClientRect();
    const b = box.getBoundingClientRect();
    const [w, h] = [window.innerWidth, window.innerHeight];
    const dock = on.closest(".dock");
    let x = a.left + a.width / 2 - b.width / 2;
    let y = a.bottom + GAP;
    if (dock) {
      x = dock.classList.contains("right") ? a.left - b.width - GAP : a.right + GAP;
      y = a.top + a.height / 2 - b.height / 2;
    } else {
      // Something wide, such as a row: by the pointer, not in its far middle.
      if (a.width > 360) x = point.x - 12;
      if (y + b.height > h - 4) y = a.top - b.height - GAP;
    }
    x = Math.max(4, Math.min(w - b.width - 4, x));
    y = Math.max(4, Math.min(h - b.height - 4, y));
    box.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
  };
  const show = () => {
    if (!on?.isConnected || !title.trim()) return;
    setText(title);
    place();
  };
  const hide = () => {
    clearTimeout(timer);
    if (text()) hidden = performance.now();
    setText("");
  };
  // The app may give it a new title meanwhile (Run becomes Run again).
  const watch = new MutationObserver(() => {
    const now = on?.getAttribute("title");
    if (now == null) return;
    title = now;
    on?.removeAttribute("title");
    if (text()) show();
  });
  const leave = () => {
    hide();
    watch.disconnect();
    if (on && !on.hasAttribute("title")) on.setAttribute("title", title);
    on = null;
  };
  /** A name that is whole on screen needs no hint that says it again. */
  const says = (el: Element, t: string) => {
    if ((el.textContent ?? "").trim() !== t.trim()) return true;
    return [el, ...el.querySelectorAll("*")].some((x) => x.scrollWidth > x.clientWidth + 1);
  };
  const enter = (el: Element) => {
    on = el;
    title = el.getAttribute("title") ?? "";
    el.removeAttribute("title");
    watch.observe(el, { attributes: true, attributeFilter: ["title"] });
    if (says(el, title))
      timer = window.setTimeout(show, performance.now() - hidden < WARM ? 0 : WAIT);
  };
  const over = (e: PointerEvent) => {
    point = { x: e.clientX, y: e.clientY };
    if (e.pointerType === "touch" || e.buttons) return;
    const under = e.target instanceof Element ? e.target : null;
    const el = under?.closest("[title]") ?? null;
    // Inside the one it already is on, unless something in it has its own.
    if (on && under && on.contains(under) && !(el && on !== el && on.contains(el))) return;
    if (on) leave();
    if (el) enter(el);
  };
  const out = (e: PointerEvent) => {
    if (!e.relatedTarget) leave();
  };
  onMount(() => {
    const o = { capture: true, passive: true };
    window.addEventListener("pointerover", over, o);
    window.addEventListener("pointerout", out, o);
    window.addEventListener("pointerdown", hide, o);
    window.addEventListener("keydown", hide, o);
    window.addEventListener("wheel", hide, o);
    window.addEventListener("blur", leave);
    onCleanup(() => {
      leave();
      window.removeEventListener("pointerover", over, o);
      window.removeEventListener("pointerout", out, o);
      window.removeEventListener("pointerdown", hide, o);
      window.removeEventListener("keydown", hide, o);
      window.removeEventListener("wheel", hide, o);
      window.removeEventListener("blur", leave);
    });
  });
  const parts = () => hintParts(text());
  return (
    <Show when={text()}>
      <div class="hint pop" role="tooltip" ref={box}>
        <div class="hint-text">
          {parts().name}
          <Show when={parts().more}>
            <div class="hint-more">{parts().more}</div>
          </Show>
        </div>
        <Show when={parts().keys}>
          <kbd>{parts().keys}</kbd>
        </Show>
      </div>
    </Show>
  );
}
