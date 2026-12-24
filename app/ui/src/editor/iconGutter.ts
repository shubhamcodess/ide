/**
 * One narrow column beside the line numbers for every icon a line can have:
 * run, arrows to parents and children, beans and endpoints. Two on one line
 * share its width, so the code never moves when marks arrive. Where a line has
 * no icon the column belongs to breakpoints.
 */
import { type Extension, Facet, type RangeSet } from "@codemirror/state";
import { type EditorView, type GutterMarker, gutter, type WidgetType } from "@codemirror/view";

type Act = (view: EditorView, line: { from: number }, event: Event) => boolean;

export interface IconSource {
  /** What its icons are, as a selector. */
  icon: string;
  markers: (view: EditorView) => RangeSet<GutterMarker>;
  mousedown: Act;
  contextmenu?: Act;
  /** Its icon beside something drawn in place of lines. */
  widget?: (view: EditorView, widget: WidgetType) => GutterMarker | null;
}
export const gutterIcons = Facet.define<IconSource>();

export function iconGutter(rest: Record<string, Act> = {}): Extension {
  const act =
    (name: "mousedown" | "contextmenu") => (v: EditorView, l: { from: number }, e: Event) => {
      const at = e.target instanceof Element ? e.target : null;
      const own = v.state.facet(gutterIcons).find((s) => at?.closest(s.icon));
      return (own ? own[name] : rest[name])?.(v, l, e) ?? false;
    };
  return gutter({
    class: "cm-icon-gutter",
    markers: (v) => v.state.facet(gutterIcons).map((s) => s.markers(v)),
    widgetMarker(v, w) {
      for (const s of v.state.facet(gutterIcons)) {
        const m = s.widget?.(v, w);
        if (m) return m;
      }
      return null;
    },
    // Every line has its place, so that a click beside its number is one on the line.
    renderEmptyElements: true,
    domEventHandlers: {
      ...rest,
      mousedown: act("mousedown"),
      contextmenu: act("contextmenu"),
    },
  });
}
