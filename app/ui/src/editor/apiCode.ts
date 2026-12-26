/**
 * An OpenAPI description in the editor (ADR-0087): a triangle beside each
 * operation opens it as a request, the one at `paths` offers all of them.
 */
import type { CompletionContext } from "@codemirror/autocomplete";
import { type Extension, RangeSet, StateEffect, StateField, type Text } from "@codemirror/state";
import { type EditorView, GutterMarker } from "@codemirror/view";
import { type FileAt, wholeOf } from "../core/httpEnv";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import {
  type Description,
  describeApi,
  openOperation,
  pickOperation,
  serverOf,
  writeFile,
} from "../core/openapi";
import { message, refreshRuns } from "../core/running";
import { iconElement } from "../kit/icons";
import { gutterIcons } from "./iconGutter";

/** `method` is "" at `paths`, and at a path. */
export interface Spot {
  line: number;
  path: string;
  method: string;
}
const KEY = /^(\s*)(?:"([^"]+)"|'([^']+)'|([^\s"'#{}[\],][^:]*?))\s*:(?:\s|$|\{)/;
const METHOD = /^(get|post|put|patch|delete|head|options|trace)$/;

export function spotsOf(doc: Text): Spot[] {
  const out: Spot[] = [];
  let paths = -1;
  let at = { deep: -1, path: "", child: -1 };
  for (let n = 1; n <= doc.lines; n++) {
    const m = KEY.exec(doc.line(n).text);
    if (!m) continue;
    const deep = m[1]?.length ?? 0;
    const key = m[2] ?? m[3] ?? m[4] ?? "";
    if (paths < 0) {
      if (key === "paths" && !out.length) {
        paths = deep;
        out.push({ line: n, path: "", method: "" });
      }
      continue;
    }
    if (deep <= paths) break;
    if (at.deep < 0 || deep <= at.deep) at = { deep, path: key, child: -1 };
    else {
      if (at.child < 0) at.child = deep;
      // Only right below its path: a property may be called `get` too.
      if (deep === at.child && METHOD.test(key) && at.path.startsWith("/"))
        out.push({ line: n, path: at.path, method: key });
    }
  }
  return out;
}

class Start extends GutterMarker {
  constructor(readonly spot: Spot) {
    super();
  }
  private get title() {
    const { method, path } = this.spot;
    return method ? `Request ${method.toUpperCase()} ${path}` : "Requests of this description";
  }
  override eq(o: Start) {
    return o.title === this.title;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = `cm-mark cm-api${this.spot.method ? "" : " down"}`;
    el.title = this.title;
    el.setAttribute("aria-label", this.title);
    el.append(iconElement("play", 14));
    return el;
  }
}
const setMarks = StateEffect.define<RangeSet<GutterMarker>>();
const marks = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    let next = tr.docChanged ? set.map(tr.changes) : set;
    for (const e of tr.effects) if (e.is(setMarks)) next = e.value;
    return next;
  },
});

export class ApiCode {
  readonly extension: Extension;
  private spots: Spot[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;
  private gone = false;

  constructor(
    private readonly view: EditorView,
    private readonly f: FileAt,
    _show: (list: never[]) => void,
  ) {
    this.extension = [
      marks,
      gutterIcons.of({
        icon: ".cm-api",
        markers: (v) => v.state.field(marks, false) ?? RangeSet.empty,
        mousedown: (v, line, e) => {
          const { button, clientX, clientY } = e as MouseEvent;
          if (button !== 0) return false;
          this.read();
          const n = v.state.doc.lineAt(line.from).number;
          const spot = this.spots.find((s) => s.line === n);
          if (spot?.method) void this.open(spot);
          else if (spot) openContextMenu(clientX, clientY + 8, this.all());
          return true;
        },
      }),
    ];
  }
  start() {
    this.read();
  }
  soon() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.read(), 400);
  }
  destroy() {
    this.gone = true;
    clearTimeout(this.timer);
  }
  private read() {
    if (this.gone) return;
    const { doc } = this.view.state;
    this.spots = spotsOf(doc);
    const all = this.spots.map((s) => new Start(s).range(doc.line(s.line).from));
    this.view.dispatch({
      effects: setMarks.of(RangeSet.of(all, true) as RangeSet<GutterMarker>),
    });
  }
  /** As it is written here, saved or not. */
  private async described(): Promise<Description | null> {
    try {
      await refreshRuns().catch(() => undefined);
      return await describeApi({ path: wholeOf(this.f), text: this.view.state.doc.toString() });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
      return null;
    }
  }
  private async open(s: Spot) {
    const d = await this.described();
    const o = d?.operations.find(
      (x) => x.path === s.path && x.request.method === s.method.toUpperCase(),
    );
    if (d && o) openOperation(o, serverOf(d, wholeOf(this.f)));
    else if (d) notify({ kind: "info", text: `The description has no ${s.method} at ${s.path}.` });
  }
  private all(): MenuEntry[] {
    return [
      {
        label: "Choose an operation…",
        run: () =>
          void this.described().then((d) => d && pickOperation(d, serverOf(d, wholeOf(this.f)))),
      },
      {
        label: "Write all as a .http file",
        run: () => void this.described().then((d) => d && writeFile(this.f, d)),
      },
    ];
  }
  menu(pos: number): MenuEntry[] {
    const n = this.view.state.doc.lineAt(pos).number;
    const spot = this.spots.findLast((s) => s.line <= n && s.method);
    return [
      ...(spot
        ? [
            {
              label: `Request ${spot.method.toUpperCase()} ${spot.path}`,
              run: () => void this.open(spot),
            },
          ]
        : []),
      ...this.all(),
      "-",
    ];
  }
  complete(_ctx: CompletionContext) {
    return null;
  }
}
