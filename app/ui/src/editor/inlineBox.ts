/** A box of the app's own between the lines of an editor, as wide as what is seen. */
import { type EditorView, WidgetType } from "@codemirror/view";

const ends = new WeakMap<HTMLElement, () => void>();

export class InlineBox extends WidgetType {
  constructor(
    /** Which box it is; what it shows follows the state by itself. */
    readonly key: string,
    readonly owner: object,
    /** Draws into the box; gives what takes it away again. */
    readonly draw: (dom: HTMLElement) => () => void,
    readonly high = 96,
  ) {
    super();
  }
  override eq(o: InlineBox) {
    return o.key === this.key && o.owner === this.owner;
  }
  override get estimatedHeight() {
    return this.high;
  }
  override toDOM(view: EditorView) {
    const dom = document.createElement("div");
    dom.className = "talk-box";
    const stop = this.draw(dom);
    // A box that grows while it is written in moves the code below it.
    const watch = new ResizeObserver(() => {
      // As wide as what is seen, not as the longest line; it stays put when that is scrolled.
      const side = view.dom.querySelector<HTMLElement>(".cm-gutters")?.offsetWidth ?? 0;
      dom.style.left = `${side}px`;
      dom.style.width = `${Math.max(0, view.scrollDOM.clientWidth - side)}px`;
      view.requestMeasure();
    });
    watch.observe(dom);
    watch.observe(view.scrollDOM);
    ends.set(dom, () => {
      watch.disconnect();
      stop();
    });
    return dom;
  }
  override destroy(dom: HTMLElement) {
    ends.get(dom)?.();
  }
  override ignoreEvent() {
    return true;
  }
}
