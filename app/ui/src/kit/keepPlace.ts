/**
 * Holds what one reads where it is while the width of a list changes: its lines
 * break anew, so the same distance from the top is another text.
 */
export function keepPlace(list: HTMLElement) {
  let at: { el: Element; part: number; off: number } | undefined;
  let wide = list.clientWidth;
  let ours = -1;
  let asked = 0;
  const edge = () => list.getBoundingClientRect().top;

  /** The first block in sight, and how far into it the edge is. */
  const look = () => {
    asked = 0;
    const top = edge();
    let el: Element | undefined;
    for (let from: Element = list, deep = 0; deep < 12; deep++) {
      const next = [...from.children].find((c) => {
        const r = c.getBoundingClientRect();
        return r.height > 0 && r.bottom > top + 1;
      });
      if (!next || getComputedStyle(next).display.startsWith("inline")) break;
      from = el = next;
    }
    if (!el) {
      at = undefined;
      return;
    }
    const r = el.getBoundingClientRect();
    const into = top - r.top;
    at = into > 0 ? { el, part: into / r.height, off: 0 } : { el, part: 0, off: into };
  };
  const soon = () => {
    asked ||= requestAnimationFrame(look);
  };
  return {
    /** After every scroll; what this did itself is no new place. */
    scrolled() {
      if (Math.abs(list.scrollTop - ours) > 1) soon();
    },
    /** After every change of size; `hold` is off while the list follows its end. */
    resized(hold: boolean) {
      const same = list.clientWidth === wide;
      wide = list.clientWidth;
      if (same || !hold || !at?.el.isConnected) return soon();
      const r = at.el.getBoundingClientRect();
      list.scrollTop += r.top + at.part * r.height + at.off - edge();
      ours = list.scrollTop;
    },
    stop: () => cancelAnimationFrame(asked),
  };
}
