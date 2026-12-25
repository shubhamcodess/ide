/**
 * The Spring side of an open file (ADR-0064), as its own chunk: icons beside
 * beans, what is injected, endpoints and topics, with where they lead; what is
 * wrong; and what can be typed. The daemon reads the sources and the libraries'
 * metadata when it is asked; no server and no application runs for it. A file
 * outside a Spring build is asked about once.
 */
import type { CompletionContext, CompletionResult } from "@codemirror/autocomplete";
import { type Extension, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type EditorView, GutterMarker } from "@codemirror/view";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { type IconName, iconElement } from "../kit/icons";
import { isSpringConfig } from "./buildFile";
import type { Issue } from "./doc";
import { copyText } from "./fileActions";
import { gutterIcons } from "./iconGutter";
import { copyCurl, type Meeting, openPlace, type Place, rows, showElsewhere } from "./springPlaces";
import { activeFile } from "./state";

export interface Mark {
  line: number;
  kind:
    | "bean"
    | "inject"
    | "endpoint"
    | "call"
    | "listener"
    | "producer"
    | "schedule"
    | "entity"
    | "query";
  title: string;
  places: Place[];
  endpoint?: Meeting | null;
}
interface Found {
  from: number;
  to: number;
  message: string;
  severity: "error" | "warning";
  fix?: { title: string; insert: string } | null;
}
interface Choice {
  label: string;
  insert: string;
  detail: string;
  kind: string;
  doc: string;
  edits: { from: number; to: number; insert: string }[];
}

const ICON: Record<Mark["kind"], IconName> = {
  bean: "bean",
  inject: "inject",
  endpoint: "endpoint",
  call: "send",
  listener: "listener",
  producer: "send",
  schedule: "clock",
  entity: "database",
  query: "play",
};
/** What the list of places is headed with. */
const HEAD: Record<Mark["kind"], string> = {
  bean: "Goes to",
  inject: "Beans that fit",
  endpoint: "Called from",
  call: "Answered by",
  listener: "Sent from",
  producer: "Read by",
  schedule: "",
  entity: "",
  query: "",
};
const plain = (s: string) => s.replace(/`/g, "");

const setMarks = StateEffect.define<{ marks: Mark[]; port: number }>();

class Icons extends GutterMarker {
  constructor(
    readonly marks: Mark[],
    readonly port: number,
  ) {
    super();
  }
  private get title() {
    const says = this.marks.map((m) => plain(m.title)).join("\n");
    if (servedBy(this.marks)) return `${says}\nClick to send a request, right-click for more`;
    const kind = dataOf(this.marks)?.kind;
    if (kind === "entity") return `${says}\nClick to see its rows`;
    return kind ? `${says}\nClick to run it on the database` : says;
  }
  override eq(o: Icons) {
    return o.title === this.title && JSON.stringify(o.marks) === JSON.stringify(this.marks);
  }
  override toDOM() {
    const first = this.marks[0];
    const el = document.createElement("span");
    el.className = `cm-mark cm-spring ${first?.kind ?? ""}`;
    el.title = this.title;
    el.setAttribute("aria-label", this.title);
    if (first) el.append(iconElement(ICON[first.kind], 14));
    return el;
  }
}

const field = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) {
      if (!e.is(setMarks)) continue;
      const { doc } = tr.state;
      const by = new Map<number, Mark[]>();
      for (const m of e.value.marks)
        if (m.line < doc.lines) by.set(m.line, [...(by.get(m.line) ?? []), m]);
      return RangeSet.of(
        [...by].map(([line, marks]) =>
          new Icons(marks, e.value.port).range(doc.line(line + 1).from),
        ),
        true,
      );
    }
    return tr.docChanged ? set.map(tr.changes) : set;
  },
});

/** The endpoint a click sends a request to: the first of the line that answers here. */
export const servedBy = (marks: Mark[]): Meeting | undefined =>
  marks.find((m) => m.endpoint?.kind === "server")?.endpoint ?? undefined;

/** What the database is asked for from this line: rows of an entity, or a method's query. */
const dataOf = (marks: Mark[]) => marks.find((m) => m.kind === "entity" || m.kind === "query");

function fromDatabase(m: Mark, view: EditorView, against = false) {
  const f = activeFile();
  if (!f) return;
  const at = { root: f.root, path: f.path, line: m.line };
  const text = view.state.doc.toString();
  void import("../core/dbEntity").then((d) =>
    m.kind === "entity" ? d.showRows(at, {}, text, against) : d.runMethod(at, text),
  );
}
const dataEntries = (m: Mark, view: EditorView): MenuEntry[] => [
  {
    label: m.kind === "entity" ? "Show its rows" : "Run it on the database",
    run: () => fromDatabase(m, view),
  },
  ...(m.kind === "entity"
    ? [{ label: "Compare with its table", run: () => fromDatabase(m, view, true) }]
    : []),
];

function ask(e: Meeting, port: number) {
  const f = activeFile();
  void import("../core/http").then((r) => r.askEndpoint(e, f ? `${f.root}/${f.path}` : "", port));
}

/** What a click on an icon offers; `one` is where it goes at once. */
export function menuOf(
  marks: Mark[],
  port: number,
  at: { x: number; y: number },
): { one?: Place; look?: Meeting; menu: MenuEntry[] } {
  const all = marks.flatMap((m) => m.places);
  const meets = marks.flatMap((m) =>
    m.endpoint && m.endpoint.kind !== "schedule" && m.endpoint.kind !== "event" ? [m.endpoint] : [],
  );
  const first = all[0];
  if (!meets.length && all.length === 1 && first) return { one: first, menu: [] };
  const menu: MenuEntry[] = [];
  for (const m of marks) {
    menu.push("-", { heading: true, label: plain(m.title) });
    if (m.places.length) {
      if (m.endpoint) menu.push({ heading: true, label: HEAD[m.kind] });
      menu.push(...rows(m.places));
    }
    const e = m.endpoint;
    if (!e || !meets.includes(e)) continue;
    menu.push({
      label:
        e.kind === "server" ? "Find callers in other repositories" : "Find in other repositories",
      run: () => void showElsewhere(e, m.places, at),
    });
    if (e.kind === "server")
      menu.push({
        label: "Send a request…",
        run: () => ask(e, port),
      });
    if (e.kind === "server" || e.kind === "client" || e.kind === "call")
      menu.push(
        { label: "Copy as curl", run: () => void copyCurl(e, port) },
        { label: "Copy path", run: () => void copyText(e.path, "Path copied") },
      );
  }
  return { menu };
}

function springGutter(activate: () => void): Extension {
  /** The left button does what is wanted most; the right one lists everything. */
  const open = (list: boolean) => (view: EditorView, line: { from: number }, event: Event) => {
    let hit: Icons | null = null;
    view.state.field(field).between(line.from, line.from, (_f, _t, m) => {
      if (m instanceof Icons) hit = m;
    });
    const m = hit as Icons | null;
    const mouse = event as MouseEvent;
    if (!m || (!list && mouse.button !== 0)) return false;
    event.preventDefault();
    activate();
    const served = servedBy(m.marks);
    if (served && !list) {
      ask(served, m.port);
      return true;
    }
    const data = dataOf(m.marks);
    const mark = data && { ...data, line: view.state.doc.lineAt(line.from).number - 1 };
    if (mark && !list) {
      fromDatabase(mark, view);
      return true;
    }
    const icon = event.target instanceof Element ? event.target.closest(".cm-spring") : null;
    const box = icon?.getBoundingClientRect();
    const at = { x: box?.left ?? mouse.clientX, y: (box?.bottom ?? mouse.clientY) + 4 };
    const { one, menu } = menuOf(
      m.marks.filter((x) => x !== data),
      m.port,
      at,
    );
    if (mark) {
      const rest = one ? rows([one]) : menu.slice(1);
      openContextMenu(at.x, at.y, [
        ...dataEntries(mark, view),
        ...(rest.length ? ["-" as const, ...rest] : []),
      ]);
      return true;
    }
    if (one) openPlace(one);
    else if (m.marks.some((x) => x.places.length || x.endpoint)) openContextMenu(at.x, at.y, menu);
    else notify({ kind: "info", text: `${plain(m.marks[0]?.title ?? "")}.` });
    return true;
  };
  return [
    field,
    gutterIcons.of({
      icon: ".cm-spring",
      markers: (v) => v.state.field(field),
      mousedown: open(false),
      contextmenu: open(true),
    }),
  ];
}

const REST = 450;
/** A file looked at again after this long is asked about anew: others may have changed. */
const OLD = 4000;

export class Spring {
  /** Whether the file is in a Spring build; null while nobody has said. */
  on: boolean | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private turn = 0;
  private last = 0;
  private readonly config: boolean;
  private readonly focus = () => {
    if (Date.now() - this.last > OLD) this.soon(0);
  };

  constructor(
    private readonly view: EditorView,
    private readonly f: { root: string; path: string },
    private readonly show: (list: Issue[]) => void,
    private readonly attach: (e: Extension) => void,
    private readonly activate: () => void,
  ) {
    this.config = isSpringConfig(f.path);
    view.dom.addEventListener("focusin", this.focus);
    this.soon(0);
  }

  soon(ms = REST) {
    if (this.on === false) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.read(), ms);
  }

  private async read() {
    const mine = ++this.turn;
    const { doc } = this.view.state;
    const ask = { ...this.f, text: doc.toString() };
    this.last = Date.now();
    const gone = () => mine !== this.turn || !this.view.state.doc.eq(doc);
    try {
      if (!this.config) {
        const r = await call<{ spring: boolean; marks: Mark[]; port?: number }>(
          "spring.marks",
          ask,
          60_000,
        );
        if (gone()) return;
        if (!r.spring) {
          this.on = false;
          return;
        }
        if (!this.on) this.attach(springGutter(this.activate));
        this.on = true;
        this.view.dispatch({ effects: setMarks.of({ marks: r.marks, port: r.port ?? 8080 }) });
      }
      const r = await call<{ spring: boolean; problems: Found[] }>("spring.check", ask, 60_000);
      if (gone()) return;
      this.on = r.spring;
      const at = (offset: number) => {
        const line = doc.lineAt(Math.min(offset, doc.length));
        return { line: line.number - 1, col: Math.min(offset, doc.length) - line.from };
      };
      this.show(
        r.problems.map((p) => ({
          range: { start: at(p.from), end: at(p.to) },
          message: plain(p.message),
          severity: p.severity,
          source: "Spring",
          fix: p.fix ? { ...p.fix, title: plain(p.fix.title) } : undefined,
        })),
      );
    } catch {
      // Help beside the code; the code is still checked by its own server.
    }
  }

  /** What the database can be asked for from the code at `at`, for the right-click menu. */
  data(at: number): MenuEntry[] {
    const { state } = this.view;
    const set = state.field(field, false);
    if (!set) return [];
    const line = state.doc.lineAt(at);
    let best: Mark | null = null;
    // The class around it, or the method whose name stands on this line.
    set.between(0, line.from, (from, _to, m) => {
      const d = m instanceof Icons ? dataOf(m.marks) : undefined;
      if (d && (d.kind === "entity" || from === line.from))
        best = { ...d, line: state.doc.lineAt(from).number - 1 };
    });
    return best ? dataEntries(best, this.view) : [];
  }

  private place(at: number) {
    return { ...this.f, text: this.view.state.doc.toString(), at };
  }

  /** What a key is, for the hover card. */
  async about(at: number): Promise<string | null> {
    if (!this.on || !this.asks(at)) return null;
    const r = await call<{ markdown: string | null }>("spring.about", this.place(at)).catch(
      () => null,
    );
    return r?.markdown ?? null;
  }

  /** Only texts and settings are Spring's; the names of the code are its server's. */
  asks(at: number): boolean {
    if (this.config) return true;
    if (!this.on) return false;
    const line = this.view.state.doc.lineAt(at);
    return (line.text.slice(0, at - line.from).match(/(?<!\\)"/g)?.length ?? 0) % 2 === 1;
  }

  /** Goes where a key or a bean's name leads; false when it leads nowhere. */
  async go(at: number, point: { x: number; y: number } | null): Promise<boolean> {
    const r = await call<{ places: Place[] }>("spring.target", this.place(at)).catch(() => null);
    const list = r?.places ?? [];
    const first = list[0];
    if (!first) return false;
    if (list.length === 1 || !point) openPlace(first);
    else openContextMenu(point.x, point.y, rows(list));
    return true;
  }

  /** The completion source: before the language server's list, and only what fits what is typed. */
  readonly complete = async (ctx: CompletionContext): Promise<CompletionResult | null> => {
    if (this.on === false) return null;
    const word = ctx.matchBefore(/[\w.$-]*/);
    const inText = this.asks(ctx.pos);
    if (!ctx.explicit && !this.config && !inText && (word?.text.length ?? 0) < 2) return null;
    // On an empty line of settings it would only be in the way.
    if (!ctx.explicit && this.config && !word?.text && !/[:={]\s*$/.test(before(ctx))) return null;
    const r = await call<{ from: number; to: number; choices: Choice[] }>("spring.complete", {
      ...this.f,
      text: ctx.state.doc.toString(),
      at: ctx.pos,
    }).catch(() => null);
    if (ctx.aborted || !r?.choices.length) return null;
    return {
      from: r.from,
      to: r.to,
      filter: false,
      options: r.choices.map((c) => ({
        label: c.label,
        detail: c.detail || undefined,
        info: c.doc || undefined,
        type: c.kind.replace(/\s/g, "-"),
        apply: (view: EditorView, _c: unknown, from: number, to: number) =>
          insert(view, c, from, to),
      })),
    };
  };

  destroy() {
    this.turn++;
    clearTimeout(this.timer);
    this.view.dom.removeEventListener("focusin", this.focus);
  }
}

const before = (ctx: CompletionContext) => {
  const line = ctx.state.doc.lineAt(ctx.pos);
  return line.text.slice(0, ctx.pos - line.from);
};

/** The choice and what else it needs (a field, a constructor's parameter, an import), as one undo. */
function insert(view: EditorView, c: Choice, from: number, to: number) {
  const cursor = c.insert.indexOf("|");
  const text = c.insert.replace("|", "");
  const set = view.state.changes([
    ...c.edits.filter((e) => e.to <= from || e.from >= to),
    { from, to, insert: text },
  ]);
  const start = set.mapPos(from, -1);
  // Its own text begins after whatever was put right before it.
  const lead = set.apply(view.state.doc).sliceString(start).indexOf(text);
  view.dispatch({
    changes: set,
    selection: { anchor: start + Math.max(0, lead) + (cursor < 0 ? text.length : cursor) },
    userEvent: "input.complete",
    scrollIntoView: true,
  });
}
