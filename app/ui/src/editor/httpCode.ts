/**
 * A `.http` file in the editor, as its own chunk (ADR-0087): a triangle beside
 * each request, how it went at the end of its line, names that have no value,
 * and words to choose from. The answer comes in the window for HTTP requests.
 */
import type { Completion, CompletionContext, CompletionResult } from "@codemirror/autocomplete";
import {
  type Extension,
  Prec,
  type Range,
  RangeSet,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  GutterMarker,
  keymap,
  WidgetType,
} from "@codemirror/view";
import { createEffect, createRoot, on } from "solid-js";
import {
  type Answer,
  copyCurl,
  envNow,
  type FromFile,
  failedOf,
  front,
  lists,
  openFromFile,
  refreshRequests,
  runOf,
  send,
} from "../core/http";
import {
  answersFor,
  envsOf,
  type FileAt,
  fileEnv,
  folderOf,
  keepAnswer,
  keepGlobal,
  loadEnvs,
  MADE,
  missing,
  varsOf,
  wholeOf,
} from "../core/httpEnv";
import {
  type FileRequest,
  type HttpFile,
  namesOf,
  readHttp,
  requestAt,
  taken,
  toHttp,
} from "../core/httpFile";
import { fromCurl } from "../core/httpText";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { iconElement } from "../kit/icons";
import type { Issue } from "./doc";
import { gutterIcons } from "./iconGutter";

const REST = 180;
interface Went {
  answer?: Answer;
  failed?: string;
}

class Play extends GutterMarker {
  constructor(readonly title: string) {
    super();
  }
  override eq(o: Play) {
    return o.title === this.title;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = "cm-mark cm-send";
    el.title = `Send ${this.title}`;
    el.setAttribute("aria-label", el.title);
    el.append(iconElement("play", 14));
    return el;
  }
}
/** How it went, at the end of the line; a click opens the answer. */
class Chip extends WidgetType {
  constructor(
    readonly went: Went | "waits",
    readonly open: () => void,
  ) {
    super();
  }
  override eq(o: Chip) {
    return o.went === this.went;
  }
  override toDOM() {
    const el = document.createElement("button");
    el.type = "button";
    const w = this.went;
    const a = w === "waits" ? undefined : w.answer;
    el.className = `cm-http-went ${w === "waits" ? "" : a && a.status < 400 ? "ok" : "bad"}`;
    el.textContent = w === "waits" ? "…" : a ? `${a.status}  ${a.ms} ms` : "no answer";
    el.title = w === "waits" ? "On its way" : (w.failed ?? "Open the answer");
    el.addEventListener("mousedown", (e) => {
      e.preventDefault();
      this.open();
    });
    return el;
  }
  override ignoreEvent() {
    return true;
  }
}

const setPlays = StateEffect.define<RangeSet<GutterMarker>>();
const plays = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    let next = tr.docChanged ? set.map(tr.changes) : set;
    for (const e of tr.effects) if (e.is(setPlays)) next = e.value;
    return next;
  },
});
const setChips = StateEffect.define<DecorationSet>();
const chips = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(set, tr) {
    let next = tr.docChanged ? set.map(tr.changes) : set;
    for (const e of tr.effects) if (e.is(setChips)) next = e.value;
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

const VERBS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const HEADERS = [
  "Accept",
  "Accept-Language",
  "Authorization",
  "Cache-Control",
  "Content-Type",
  "Cookie",
  "If-Match",
  "If-None-Match",
  "Origin",
  "Referer",
  "User-Agent",
  "X-Correlation-Id",
  "X-Request-Id",
];
const TYPES = [
  "application/json",
  "application/xml",
  "application/x-www-form-urlencoded",
  "multipart/form-data; boundary=part",
  "text/plain",
];

export class HttpCode {
  readonly extension: Extension;
  private file: HttpFile = { vars: [], requests: [], wrong: [] };
  private readonly went = new Map<string, Went | "waits">();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private gone = false;
  private readonly stop: () => void;

  constructor(
    private readonly view: EditorView,
    private readonly f: FileAt,
    private readonly show: (list: Issue[]) => void,
  ) {
    this.extension = [
      plays,
      chips,
      gutterIcons.of({
        icon: ".cm-send",
        markers: (v) => v.state.field(plays, false) ?? RangeSet.empty,
        mousedown: (v, line, e) => {
          if ((e as MouseEvent).button !== 0) return false;
          const r = this.at(v.state.doc.lineAt(line.from).number);
          if (r) void this.send(r);
          return true;
        },
        contextmenu: (v, line, e) => {
          const { clientX, clientY } = e as MouseEvent;
          e.preventDefault();
          openContextMenu(clientX, clientY, this.menu(line.from));
          return !!v;
        },
      }),
      Prec.highest(
        keymap.of([
          {
            key: "Mod-Enter",
            run: (v) => {
              const r = this.at(v.state.doc.lineAt(v.state.selection.main.head).number);
              if (r) void this.send(r);
              return true;
            },
          },
        ]),
      ),
      EditorView.domEventHandlers({
        paste: (e, v) => {
          const r = fromCurl(e.clipboardData?.getData("text") ?? "");
          if (!r) return false;
          v.dispatch(v.state.replaceSelection(toHttp(r)), { userEvent: "input.paste" });
          return true;
        },
      }),
    ];
    this.stop = createRoot((dispose) => {
      createEffect(
        on([() => envNow()?.id, () => fileEnv(f), () => envsOf(f)], () =>
          queueMicrotask(() => this.check()),
        ),
      );
      return dispose;
    });
    void Promise.all([
      loadEnvs(f),
      // The environments of the window count here too.
      lists.place ? undefined : refreshRequests().catch(() => undefined),
    ]);
  }

  start() {
    this.read();
  }
  soon() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.read(), REST);
  }
  destroy() {
    this.gone = true;
    clearTimeout(this.timer);
    this.stop();
  }

  private now(): HttpFile {
    const dir = folderOf(wholeOf(this.f));
    this.file = readHttp(this.view.state.doc.toString(), dir);
    return this.file;
  }
  private at = (line: number) => requestAt(this.now(), line);
  /** A request keeps its answer while its name or address stays. */
  private keyOf = (r: FileRequest) => `f:${wholeOf(this.f)}\n${r.title}`;

  private read() {
    if (this.gone) return;
    const { doc } = this.view.state;
    const f = this.now();
    const marks = f.requests.map((r) => new Play(r.title).range(doc.line(r.line).from));
    this.view.dispatch({
      effects: [setPlays.of(RangeSet.of(marks, true) as RangeSet<GutterMarker>), this.chipsNow()],
    });
    this.check();
  }
  private chipsNow() {
    const { doc } = this.view.state;
    const out: Range<Decoration>[] = [];
    for (const r of this.file.requests) {
      const went = this.went.get(this.keyOf(r));
      if (!went || r.line > doc.lines) continue;
      const open = () => {
        const came = went === "waits" ? {} : went;
        void this.open(r, { answer: came.answer, failed: came.failed }).then(front);
      };
      out.push(
        Decoration.widget({ widget: new Chip(went, open), side: 1 }).range(doc.line(r.line).to),
      );
    }
    return setChips.of(Decoration.set(out, true));
  }

  private check() {
    if (this.gone) return;
    const { doc } = this.view.state;
    const list: Issue[] = this.file.wrong
      .filter((w) => w.line <= doc.lines)
      .map((w) => ({
        range: {
          start: { line: w.line - 1, col: 0 },
          end: { line: w.line - 1, col: doc.line(w.line).length },
        },
        message: w.message,
        severity: "warning",
        source: "HTTP",
      }));
    for (let n = 1; n <= doc.lines; n++) {
      const { text } = doc.line(n);
      if (!text.includes("{{") || /^\s*(#|\/\/)/.test(text)) continue;
      for (const v of namesOf(text)) {
        const message = missing(v.name, this.f, this.file);
        if (message)
          list.push({
            range: { start: { line: n - 1, col: v.from }, end: { line: n - 1, col: v.to } },
            message,
            severity: "warning",
            source: "HTTP",
          });
      }
    }
    this.show(list);
  }

  /** Opens it in the window, with all it needs from the file. */
  private async open(r: FileRequest, came?: { answer?: Answer; failed?: string }) {
    await loadEnvs(this.f);
    const { vars, env } = varsOf(this.f, this.file);
    const { vars: more, need } = answersFor(this.f, this.file, r.req);
    const file: FromFile = {
      ...this.f,
      line: r.line,
      title: r.title,
      vars: [...vars, ...more],
      ...(env ? { env } : {}),
    };
    const req = { ...r.req };
    // Without a server it goes to the application of this folder.
    if (req.url.startsWith("/")) req.run = runOf(wholeOf(this.f))?.run ?? "";
    const lost = req.url.startsWith("/") && !req.run;
    const why = lost
      ? "No application of this folder runs. Start it, or write the whole address."
      : need;
    openFromFile(this.keyOf(r), req, file, { failed: why || undefined, ...came });
    return why;
  }

  async send(r: FileRequest): Promise<boolean> {
    const key = this.keyOf(r);
    if (this.went.get(key) === "waits") return false;
    const before = this.went.get(key);
    let went: Went = {};
    this.set(key, "waits");
    try {
      const why = await this.open(r);
      front();
      if (why) went = { failed: why };
      else {
        const answer = await send(key);
        went = answer ? { answer } : { failed: failedOf(key) ?? "No answer." };
        if (answer) {
          if (r.name) keepAnswer(this.f, r.name, answer);
          for (const t of r.takes) {
            const v = taken(t, answer);
            if (v !== undefined) keepGlobal(t.name, v);
          }
        }
      }
    } catch {
      went = typeof before === "object" ? before : {};
    }
    this.set(key, went);
    return !!went.answer && went.answer.status < 400;
  }
  /** One after the other, as they may need each other's answers; it stops at the first that fails. */
  private async sendAll() {
    for (const r of this.now().requests) if (!(await this.send(r)) || this.gone) return;
  }
  private set(key: string, w: Went | "waits") {
    this.went.set(key, w);
    if (!this.gone) this.view.dispatch({ effects: this.chipsNow() });
  }

  /** What can be done at this place of the file. */
  menu(pos: number): MenuEntry[] {
    const r = this.at(this.view.state.doc.lineAt(pos).number);
    const many = this.file.requests.length;
    return [
      ...(r
        ? ([
            {
              label: `Send ${r.title.length > 40 ? r.req.method : r.title}`,
              run: () => void this.send(r),
            },
            { label: "Open in the HTTP window", run: () => void this.open(r).then(front) },
            {
              label: "Copy as curl",
              run: () => {
                const v = varsOf(this.f, this.file);
                copyCurl(r.req, { ...this.f, line: r.line, title: r.title, ...v });
              },
            },
          ] as MenuEntry[])
        : []),
      ...(many > 1
        ? [{ label: `Send all ${many}, one by one`, run: () => void this.sendAll() }]
        : []),
      "-",
    ];
  }

  complete(ctx: CompletionContext): CompletionResult | null {
    const line = ctx.state.doc.lineAt(ctx.pos);
    const before = line.text.slice(0, ctx.pos - line.from);
    const open = /\{\{\s*([\w.$-]*)$/.exec(before);
    const f = this.now();
    if (open) {
      const { vars, env } = varsOf(this.f, f);
      const of = (label: string, detail: string): Completion => ({
        label,
        detail,
        type: "variable",
        boost: detail === "made up" ? -10 : 0,
        apply: (v, _c, from, to) => {
          const closed = v.state.sliceDoc(to, to + 2) === "}}";
          v.dispatch({
            changes: { from, to, insert: label + (closed ? "" : "}}") },
            selection: { anchor: from + label.length + 2 },
          });
        },
      });
      const secret = (n: string, v: string) =>
        env?.secret.includes(n) ? env.name : v.slice(0, 40);
      const all = [
        ...f.requests.flatMap((r) => r.takes.map((t) => of(t.name, `from ${r.title}`))),
        ...vars.map(([n, v]) => of(n, v.slice(0, 40))),
        ...(env?.vars ?? []).map(([n, v]) => of(n, secret(n, v))),
        ...(envNow()?.vars ?? []).map((v) => of(v.name, envNow()?.name ?? "")),
        ...f.requests
          .filter((r) => r.name && /^[\w-]+$/.test(r.name))
          .map((r) => of(`${r.name}.response.body.$.`, "answer before")),
        ...MADE.map((n) => of(n, "made up")),
      ];
      const once = [...new Map(all.map((c) => [c.label, c])).values()];
      return { from: ctx.pos - (open[1]?.length ?? 0), options: once, validFor: /^[\w.$-]*$/ };
    }
    const r = f.requests.find((x) => line.number > x.line && line.number <= x.to + 1);
    const words = (list: string[], type: string, after = "") =>
      list.map((label): Completion => ({ label, type, apply: label + after }));
    if (r) {
      // Only above the empty line that begins the body.
      for (let n = r.line + 1; n < line.number; n++)
        if (!ctx.state.doc.line(n).text.trim()) return null;
      const value = /^(content-type|accept):\s*(\S*)$/i.exec(before);
      if (value) return { from: ctx.pos - (value[2]?.length ?? 0), options: words(TYPES, "value") };
      const auth = /^authorization:\s*(\w*)$/i.exec(before);
      if (auth)
        return {
          from: ctx.pos - (auth[1]?.length ?? 0),
          options: [
            { label: "Bearer {{token}}", type: "value" },
            { label: "Basic {{user}} {{password}}", type: "value" },
          ],
        };
      const name = /^[A-Za-z-]+$/.exec(before);
      return name || (ctx.explicit && !before)
        ? { from: line.from, options: words(HEADERS, "header", ": "), validFor: /^[\w-]*$/ }
        : null;
    }
    return /^[A-Za-z]+$/.test(before) || (ctx.explicit && !before)
      ? { from: line.from, options: words(VERBS, "method", " "), validFor: /^\w*$/ }
      : null;
  }
}
