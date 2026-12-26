/** Over words chosen in a conversation: take them along with what one says next. */
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { Portal } from "solid-js/web";
import { addToChat, answerPiece } from "../core/agentPieces";
import { copyText } from "../editor/gitActions";
import { Icon } from "../kit/icons";

export function PickedBar(props: { host: HTMLElement }) {
  const [at, setAt] = createSignal<{ x: number; y: number; words: string } | null>(null);
  let pressed = false;
  const see = () => {
    const s = getSelection();
    const words = s && !s.isCollapsed ? s.toString().trim() : "";
    const inside =
      s?.rangeCount && [s.anchorNode, s.focusNode].every((n) => n && props.host.contains(n));
    if (!s || !words || !inside) return setAt(null);
    // While the button is down the words are still being chosen.
    if (pressed) return;
    const r = s.getRangeAt(0).getBoundingClientRect();
    const box = props.host.getBoundingClientRect();
    const above = r.top - 36 > box.top;
    const y = above ? r.top - 36 : Math.min(r.bottom + 6, box.bottom - 36);
    const x = Math.max(box.left + 90, Math.min(box.right - 90, r.left + r.width / 2));
    setAt({ x, y, words });
  };
  const down = (e: PointerEvent) => {
    pressed = props.host.contains(e.target as Node);
  };
  const up = () => {
    pressed = false;
    requestAnimationFrame(see);
  };
  onMount(() => {
    document.addEventListener("selectionchange", see);
    document.addEventListener("pointerdown", down);
    document.addEventListener("pointerup", up);
    props.host.addEventListener("scroll", see, { passive: true });
    onCleanup(() => {
      document.removeEventListener("selectionchange", see);
      document.removeEventListener("pointerdown", down);
      document.removeEventListener("pointerup", up);
      props.host.removeEventListener("scroll", see);
    });
  });
  return (
    <Show when={at()}>
      {(p) => (
        <Portal>
          <div
            class="picked-bar"
            role="toolbar"
            aria-label="The chosen words"
            style={{ left: `${p().x}px`, top: `${p().y}px` }}
            // The words stay chosen while one presses.
            onPointerDown={(e) => e.preventDefault()}
          >
            <button
              type="button"
              class="btn ghost sm"
              onClick={() => {
                addToChat([answerPiece(p().words)]);
                getSelection()?.removeAllRanges();
              }}
            >
              <Icon name="plus" size={12} /> Add to chat
            </button>
            <button
              type="button"
              class="btn ghost sm"
              onClick={() => void copyText(p().words, "the chosen words")}
            >
              <Icon name="copy" size={12} /> Copy
            </button>
          </div>
        </Portal>
      )}
    </Show>
  );
}
