/**
 * Running from the code: "Run" and "Debug" above every test class, test and
 * main method, an icon beside it that also says how it ended last, breakpoints,
 * the line a stopped program stands at and the values it has there.
 */
import {
  type EditorState,
  type Extension,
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
  lineNumberMarkers,
  ViewPlugin,
  WidgetType,
} from "@codemirror/view";
import { createEffect, createRoot, on } from "solid-js";
import { openView } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import {
  alive,
  configFor,
  configsOf,
  editConfigs,
  message,
  preparing,
  runningOf,
  runs,
  setShownRun,
  start,
  startCovered,
  stop,
  testRun,
} from "../core/running";
import { iconElement } from "../kit/icons";
import { Authors, authorRows, runRows } from "./annotate";
import { type Lens, projectOf } from "./codeTools";
import { runCovered } from "./coverage";
import {
  type Breakpoint,
  breakpoints,
  evaluate,
  harmless,
  muted,
  nameHere,
  runToLine,
  sayValue,
  session,
  sessions,
  setBreakEdit,
  setFileBreakpoints,
  setPeek,
  standsAt,
  stopTick,
  toggleBreakpoint,
} from "./debug";
import { gutterIcons } from "./iconGutter";
import {
  isRunning,
  lastSaid,
  onSave,
  runTests,
  setOnSave,
  setShownTest,
  stopTests,
  verdicts,
} from "./testing";

const isMain = (l: Lens) => l.kind === "main";

/** What a click on "Run" or "Debug" starts. */
export async function runLens(lens: Lens, root: string, debug: boolean) {
  const t = lens.target;
  if (!t) return;
  if (!isMain(lens))
    return runTests(root, [{ module: t.module, class: t.class, method: t.method }], debug);
  try {
    await start(await configFor(root, t.main_class ?? ""), debug);
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

async function recordLens(l: Lens, root: string) {
  try {
    const c = await configFor(root, l.target?.main_class ?? "");
    await (await import("../views/performance")).startRecorded(c);
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

async function coverLens(l: Lens, root: string) {
  const t = l.target;
  if (isMain(l))
    return configFor(root, t?.main_class ?? "")
      .then(startCovered)
      .catch((e) => notify({ kind: "error", text: message(e) }));
  if (t) void runCovered(root, [{ module: t.module, class: t.class, method: t.method }]);
}

const titleOf = (l: Lens) => l.title.replace(/^Run (tests in )?/, "");
const FAILED = /^(failed|error)$/;

/** How the thing a button starts stands now. */
interface Look {
  state: "" | "running" | "passed" | "failed" | "skipped";
  /** Beside the buttons: a time, a port, what a failure said. */
  note: string;
}
function lookOf(l: Lens, root: string): Look {
  const t = l.target;
  if (isMain(l)) {
    const c = configsOf(root).find((x) => x.main === t?.main_class);
    const r = c && runningOf(c);
    if (c && preparing()[c.run]) return { state: "running", note: `${preparing()[c.run]}…` };
    if (!r || !alive(r)) return { state: "", note: "" };
    const port = Object.values(r.ports)[0];
    return { state: "running", note: port ? `Running on port ${port}` : "Running" };
  }
  if (!t?.class) return { state: "", note: "" };
  if (isRunning(root, t.class, t.method)) return { state: "running", note: "Running" };
  const key = t.method ? `${t.class}#${t.method}` : t.class;
  const v = verdicts().get(key);
  const said = lastSaid().get(key);
  if (!v || !said) return { state: "", note: "" };
  if (FAILED.test(v)) {
    const words = (said.message ?? "").split("\n")[0]?.trim() ?? "";
    return {
      state: "failed",
      // The line that failed says why; without one it is said here.
      note: t.method
        ? said.line || !words
          ? "Failed"
          : words
        : `${said.failed} of ${said.failed + said.passed} failed`,
    };
  }
  if (v === "skipped") return { state: "skipped", note: "Skipped" };
  const time = said.ms >= 1000 ? `${(said.ms / 1000).toFixed(1)} s` : `${Math.round(said.ms)} ms`;
  return { state: "passed", note: t.method ? time : `${said.passed} passed, ${time}` };
}

async function stopLens(l: Lens, root: string) {
  if (!isMain(l)) return stopTests();
  const c = configsOf(root).find((x) => x.main === l.target?.main_class);
  if (c) await stop(c);
}
/** Shows what a test said, or the output of an application. */
function showLens(l: Lens, root: string) {
  const t = l.target;
  if (isMain(l)) {
    const c = configsOf(root).find((x) => x.main === t?.main_class);
    if (c) setShownRun(c.run);
    openView("run", { singleton: true, where: "bottom" });
    return;
  }
  openView("tests", { singleton: true, where: "bottom" });
  setShownTest(t?.method ? `${t.class}#${t.method}` : (t?.class ?? ""));
}

function lensMenu(x: number, y: number, l: Lens, root: string) {
  const look = lookOf(l, root);
  openContextMenu(x, y, [
    {
      label: `${look.state === "running" && isMain(l) ? "Restart" : "Run"} ${titleOf(l)}`,
      run: () => void runLens(l, root, false),
    },
    { label: `Debug ${titleOf(l)}`, run: () => void runLens(l, root, true) },
    { label: `Run ${titleOf(l)} with coverage`, run: () => void coverLens(l, root) },
    ...(isMain(l)
      ? [{ label: `Run ${titleOf(l)} and record`, run: () => void recordLens(l, root) }]
      : []),
    {
      label: "Stop",
      disabled: look.state !== "running",
      run: () => void stopLens(l, root),
    },
    "-",
    {
      label: isMain(l) ? "Show its output" : "Show its result",
      disabled: !look.state,
      run: () => showLens(l, root),
    },
    ...(isMain(l)
      ? []
      : [
          {
            label: "Run again after each save",
            checked: onSave(),
            run: () => {
              setOnSave(!onSave());
              if (onSave()) void runLens(l, root, false);
            },
          },
        ]),
    "-",
    {
      label: "Edit run settings…",
      run: async () => {
        const c = isMain(l)
          ? await configFor(root, l.target?.main_class ?? "").catch(() => null)
          : null;
        editConfigs(root, c?.run ?? "");
      },
    },
  ]);
}

// ----------------------------------------------------------------- run marks

interface Lenses {
  root: string;
  list: Lens[];
}
const setLenses = StateEffect.define<Lenses>();
const redraw = StateEffect.define<null>();

const SVG = "http://www.w3.org/2000/svg";
/** A triangle to run it, with how it ended in its corner. */
function runGlyph(state: Look["state"]): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  for (const [k, v] of Object.entries({ width: 17, height: 17, viewBox: "0 0 24 24" }))
    svg.setAttribute(k, String(v));
  svg.setAttribute("aria-hidden", "true");
  const path = (d: string, cls: string) => {
    const p = document.createElementNS(SVG, "path");
    p.setAttribute("d", d);
    p.setAttribute("class", cls);
    svg.append(p);
  };
  if (state === "running") path("M6 6h12v12H6z", "stop");
  else {
    path("M6 3.5l14 8.5-14 8.5z", "go");
    const sign =
      state === "passed" ? "M12 18l3 3 6-7" : state === "failed" ? "M14 14l7 7M21 14l-7 7" : "";
    if (sign) {
      path(sign, "edge");
      path(sign, `sign ${state}`);
    }
  }
  return svg;
}

class RunMarker extends GutterMarker {
  readonly look: Look;
  constructor(
    readonly lens: Lens,
    readonly root: string,
  ) {
    super();
    this.look = lookOf(lens, root);
  }
  override eq(o: RunMarker) {
    return (
      o.lens.title === this.lens.title &&
      o.look.state === this.look.state &&
      o.look.note === this.look.note
    );
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = "cm-run-mark";
    el.append(runGlyph(this.look.state));
    el.title =
      this.look.state === "running"
        ? `Stop ${titleOf(this.lens)}`
        : [
            this.lens.title,
            this.look.state &&
              `${this.look.state} last time${this.look.note ? `: ${this.look.note}` : ""}`,
          ]
            .filter(Boolean)
            .join(", ");
    return el;
  }
}

class Buttons extends WidgetType {
  readonly look: Look;
  constructor(
    readonly lens: Lens,
    readonly root: string,
    readonly indent: number,
    /** Who wrote it, which shares the row. */
    readonly authors: Authors | null = null,
  ) {
    super();
    this.look = lookOf(lens, root);
  }
  override eq(o: Buttons) {
    return (
      o.lens.title === this.lens.title &&
      o.indent === this.indent &&
      o.look.state === this.look.state &&
      o.look.note === this.look.note &&
      (o.authors === this.authors || (!!o.authors && !!this.authors && o.authors.eq(this.authors)))
    );
  }
  override get estimatedHeight() {
    return 26;
  }
  toDOM(view: EditorView) {
    const { lens, root, look } = this;
    const el = document.createElement("div");
    el.className = "cm-run-line";
    el.style.paddingLeft = `calc(${this.indent}ch + 6px)`;
    const group = document.createElement("span");
    group.className = "cm-run-group";
    const button = (
      cls: string,
      icon: SVGSVGElement,
      text: string,
      title: string,
      act: (e: MouseEvent) => void,
    ) => {
      const b = document.createElement("button");
      b.type = "button";
      b.tabIndex = -1;
      b.className = cls;
      b.append(icon, text);
      b.title = title;
      if (!text) b.setAttribute("aria-label", title);
      b.addEventListener("mousedown", (e) => {
        e.preventDefault();
        if (e.button === 0) act(e);
      });
      group.append(b);
    };
    const what = lens.kind === "test_class" ? " all tests" : lens.kind === "main" ? "" : " test";
    if (look.state === "running")
      button(
        "stop",
        iconElement("stop", 12),
        "Stop",
        `Stop ${titleOf(lens)}`,
        () => void stopLens(lens, root),
      );
    else {
      button(
        "run",
        iconElement("play", 12),
        `Run${what}`,
        `Run ${titleOf(lens)}`,
        () => void runLens(lens, root, false),
      );
      button(
        "bug",
        iconElement("bug", 13),
        "Debug",
        `Debug ${titleOf(lens)}`,
        () => void runLens(lens, root, true),
      );
    }
    button("more", iconElement("chevron", 11), "", "More", (e) => {
      const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
      lensMenu(r.left, r.bottom + 3, lens, root);
    });
    el.append(group);
    el.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      e.stopPropagation();
      lensMenu(e.clientX, e.clientY, lens, root);
    });
    if (look.note) {
      const v = document.createElement("button");
      v.type = "button";
      v.tabIndex = -1;
      v.className = `cm-run-said ${look.state}`;
      const icon =
        look.state === "passed" ? "check" : look.state === "failed" ? "error" : undefined;
      if (icon) v.append(iconElement(icon, 13));
      const words = document.createElement("span");
      words.textContent = look.note;
      v.append(words);
      v.title = look.note;
      v.addEventListener("mousedown", (e) => {
        e.preventDefault();
        if (e.button === 0) showLens(lens, root);
      });
      el.append(v);
    }
    if (this.authors) {
      const who = this.authors.toDOM(view);
      who.style.paddingLeft = "0";
      el.append(who);
    }
    return el;
  }
  override ignoreEvent() {
    return true;
  }
}

/** What a failed test said, at the end of the line that said it. */
class FailNote extends WidgetType {
  constructor(
    readonly text: string,
    readonly key: string,
  ) {
    super();
  }
  override eq(o: FailNote) {
    return o.text === this.text && o.key === this.key;
  }
  toDOM() {
    const b = document.createElement("button");
    b.type = "button";
    b.tabIndex = -1;
    b.className = "cm-fail-note";
    b.dataset.text = this.text;
    b.title = "Show the result";
    b.addEventListener("mousedown", (e) => {
      e.preventDefault();
      openView("tests", { singleton: true, where: "bottom" });
      setShownTest(this.key);
    });
    return b;
  }
  override ignoreEvent() {
    return true;
  }
}

interface Marks {
  lenses: Lenses | null;
  gutter: RangeSet<GutterMarker>;
  above: DecorationSet;
  fails: DecorationSet;
}
/** Lines of this file on which a test failed last, unless it runs again now. */
function failsIn(state: EditorState, lenses: Lenses): DecorationSet {
  const out: Range<Decoration>[] = [];
  const taken = new Set<number>();
  for (const l of lenses.list) {
    const t = l.target;
    if (!t?.class || !t.method || isRunning(lenses.root, t.class, t.method)) continue;
    const key = `${t.class}#${t.method}`;
    const said = lastSaid().get(key);
    if (!said?.failed || !said.line || said.line > state.doc.lines || taken.has(said.line))
      continue;
    taken.add(said.line);
    const line = state.doc.line(said.line);
    // The words of an assertion, without the class in front of them.
    const text =
      (said.message ?? "Failed")
        .split("\n")
        .find((x) => x.trim())
        ?.trim() ?? "Failed";
    out.push(Decoration.line({ class: "cm-fail-line" }).range(line.from));
    out.push(
      Decoration.widget({
        side: 3,
        widget: new FailNote(text.length > 140 ? `${text.slice(0, 140)}…` : text, key),
      }).range(line.to),
    );
  }
  return Decoration.set(out, true);
}
function draw(state: EditorState, lenses: Lenses | null, at?: number[]): Marks {
  const { doc } = state;
  const marks: Range<GutterMarker>[] = [];
  const above: Range<Decoration>[] = [];
  const seen = new Set<number>();
  for (const [i, l] of (lenses?.list ?? []).entries()) {
    const from = at?.[i] ?? (l.line < doc.lines ? doc.line(l.line + 1).from : -1);
    if (from < 0 || seen.has(from) || !lenses) continue;
    seen.add(from);
    const line = doc.lineAt(from);
    const tab = " ".repeat(state.tabSize);
    marks.push(new RunMarker(l, lenses.root).range(line.from));
    above.push(
      Decoration.widget({
        block: true,
        side: -2,
        widget: new Buttons(
          l,
          lenses.root,
          /^[\t ]*/.exec(line.text)?.[0].replaceAll("\t", tab).length ?? 0,
        ),
      }).range(line.from),
    );
  }
  return {
    lenses,
    gutter: RangeSet.of(marks, true),
    above: Decoration.set(above, true),
    fails: Decoration.none,
  };
}

const lensField = StateField.define<Marks>({
  create: () => ({
    lenses: null,
    gutter: RangeSet.empty,
    above: Decoration.none,
    fails: Decoration.none,
  }),
  update(m, tr) {
    for (const e of tr.effects)
      if (e.is(setLenses)) return { ...draw(tr.state, e.value), fails: m.fails.map(tr.changes) };
    let now = m;
    if (tr.docChanged)
      now = {
        lenses: m.lenses,
        gutter: m.gutter.map(tr.changes),
        above: m.above.map(tr.changes),
        fails: m.fails.map(tr.changes),
      };
    if (m.lenses && tr.effects.some((e) => e.is(redraw))) {
      // Where each one is now, in the order they were given.
      const at: number[] = [];
      const known = new Map<string, number>();
      now.gutter.between(0, tr.state.doc.length, (from, _t, mark) => {
        known.set((mark as RunMarker).lens.title, from);
      });
      for (const l of m.lenses.list) at.push(known.get(l.title) ?? -1);
      return { ...draw(tr.state, m.lenses, at), fails: failsIn(tr.state, m.lenses) };
    }
    return now;
  },
  provide: (f) => [
    runRows.from(f, (m) => m.gutter),
    EditorView.decorations.from(f, (m) => m.fails),
    // One row for both: the buttons, then who wrote it.
    EditorView.decorations.compute([f, authorRows], (state) => {
      const { above } = state.field(f);
      const rows = state.facet(authorRows);
      if (!above.size || !rows.length) return above;
      const out: Range<Decoration>[] = [];
      above.between(0, state.doc.length, (from, _to, deco) => {
        const w = deco.spec.widget as Buttons;
        let who: Authors | null = null;
        for (const r of rows)
          r.between(from, from, (_f, _t, d) => {
            if (d.spec.widget instanceof Authors) who = d.spec.widget;
          });
        out.push(
          who
            ? Decoration.widget({
                block: true,
                side: -2,
                widget: new Buttons(w.lens, w.root, w.indent, who),
              }).range(from)
            : deco.range(from),
        );
      });
      return Decoration.set(out, true);
    }),
  ],
});

export const runGutter: Extension = [
  lensField,
  gutterIcons.of({
    icon: ".cm-run-mark",
    markers: (v) => v.state.field(lensField).gutter,
    mousedown(view, line, event) {
      const m = markAt(view, line.from);
      if (!m) return false;
      const e = event as MouseEvent;
      e.preventDefault();
      if (e.button !== 0) return true;
      if (m.look.state === "running") void stopLens(m.lens, m.root);
      else void runLens(m.lens, m.root, e.altKey);
      return true;
    },
    contextmenu(view, line, event) {
      const m = markAt(view, line.from);
      if (!m) return false;
      event.preventDefault();
      const e = event as MouseEvent;
      lensMenu(e.clientX, e.clientY, m.lens, m.root);
      return true;
    },
  }),
];
function markAt(view: EditorView, from: number): RunMarker | null {
  let hit: RunMarker | null = null;
  view.state.field(lensField).gutter.between(from, from, (_f, _t, m) => {
    hit = m as RunMarker;
  });
  return hit;
}

/** Fetches what can be run in a file (quietly nothing when its build is unknown). */
export async function refreshRunLenses(view: EditorView, file: string) {
  try {
    const project = await projectOf(file);
    if (!project) return;
    const r = await call<{ lenses: Lens[] }>("test.lenses", { path: project, file });
    const list = (r.lenses ?? []).filter((l) => l.target && !l.disabled);
    view.dispatch({ effects: setLenses.of({ root: project, list }) });
  } catch {
    // Not a test project, or the build is unknown: no icons.
  }
}

// --------------------------------------------------------------- breakpoints

const setBreaks = StateEffect.define<{
  list: Breakpoint[];
  held: number[] | null;
  muted: boolean;
}>();

class BreakMarker extends GutterMarker {
  constructor(
    readonly b: Breakpoint,
    readonly look: string,
  ) {
    super();
  }
  override eq(o: BreakMarker) {
    return o.look === this.look && o.b === this.b;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = `cm-break ${this.look}`;
    el.title =
      [
        this.b.on ? "Breakpoint" : "Breakpoint, switched off",
        this.b.condition && `when ${this.b.condition}`,
        this.b.hits && `from hit ${this.b.hits}`,
        this.b.after && "only after another one",
        this.b.once && "removed once it stopped",
        this.b.log && `says “${this.b.log}”`,
        this.look.includes("loose") && "not loaded yet, or no code on this line",
      ]
        .filter(Boolean)
        .join(", ") || "Breakpoint";
    return el;
  }
}

const breakField = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) {
      if (!e.is(setBreaks)) continue;
      const { doc } = tr.state;
      const { held } = e.value;
      return RangeSet.of(
        e.value.list
          .filter((b) => b.line <= doc.lines)
          .map((b) => {
            const look = [
              !b.on || e.value.muted ? "off" : "",
              b.condition || b.hits || b.after ? "asks" : "",
              b.log ? "logs" : "",
              held && b.on && !held.includes(b.line) ? "loose" : "",
            ]
              .filter(Boolean)
              .join(" ");
            return new BreakMarker(b, look).range(doc.line(b.line).from);
          }),
        true,
      );
    }
    return set.map(tr.changes);
  },
});

/** A breakpoint's own form; on a line without one, what can be put there. */
function breakMenu(e: MouseEvent, file: string, line: number) {
  const at = { file, line, x: e.clientX + 12, y: e.clientY + 8 };
  if (breakpoints[file]?.some((x) => x.line === line)) return setBreakEdit(at);
  openContextMenu(e.clientX, e.clientY, [
    { label: "Add breakpoint", run: () => toggleBreakpoint(file, line) },
    {
      label: "Add breakpoint with a condition…",
      run: () => {
        toggleBreakpoint(file, line);
        setBreakEdit(at);
      },
    },
    {
      label: "Run to this line",
      disabled: session()?.state !== "stopped",
      run: () => void runToLine(file, line),
    },
  ]);
}

// --------------------------------------------------- the line it stands at

const setPlace = StateEffect.define<{ line: number; top: boolean } | null>();

interface Beside {
  name: string;
  text: string;
  changed: boolean;
}
class Values extends WidgetType {
  constructor(readonly list: Beside[]) {
    super();
  }
  override eq(o: Values) {
    return (
      o.list.length === this.list.length &&
      o.list.every((x, i) => x.text === this.list[i]?.text && x.changed === this.list[i]?.changed)
    );
  }
  toDOM() {
    const el = document.createElement("span");
    el.className = "cm-values";
    for (const x of this.list) {
      const one = document.createElement("span");
      one.textContent = x.text;
      if (x.changed) one.className = "changed";
      one.setAttribute("role", "button");
      one.title = "Open, copy, change";
      const at = () => {
        const r = one.getBoundingClientRect();
        return { text: x.name, x: r.left, y: r.bottom + 4 };
      };
      one.onmousedown = (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (e.button === 0 && !e.ctrlKey) setPeek(at());
      };
      one.oncontextmenu = (e) => {
        e.preventDefault();
        e.stopPropagation();
        const here = nameHere(x.name);
        if (!here) return;
        void import("../views/debugValues").then(({ valueMenu }) =>
          openContextMenu(e.clientX, e.clientY, [
            { label: "Open", run: () => setPeek(at()) },
            ...valueMenu(here.v, here.parent, () => setPeek({ ...at(), edit: true })),
          ]),
        );
      };
      el.append(one);
    }
    return el;
  }
  override ignoreEvent() {
    return true;
  }
}

const VALUES_ABOVE = 60;
const ONE_VALUE = 60;
/**
 * The values of names beside the code, from where the method starts down to the
 * line it stands at (the last one): where a name comes first, where it is given
 * a value, and at the line it stands at. Saying it at every use would hide the code.
 */
export function valuesBeside(
  lines: string[],
  names: { name: string; value: string; type?: string | null; changed?: boolean }[],
): Map<number, Beside[]> {
  const out = new Map<number, Beside[]>();
  const known = new Map(names.map((v) => [v.name, v]));
  const told = new Set<string>();
  for (const [i, text] of lines.entries()) {
    const code = text.replace(/\/\/.*$/, "").replace(/"(?:[^"\\]|\\.)*"/g, '""');
    const here = new Map<string, Beside>();
    for (const m of code.matchAll(/(?<![\w.$]|(?<!\bthis)\.)[A-Za-z_$][\w$]*(?!\s*\()/g)) {
      const name = m[0];
      const v = known.get(name);
      const given = /^\s*(?:[-+*/%&|^]|<<|>>>?)?=(?!=)/.test(code.slice(m.index + name.length));
      if (!v || name === "this" || here.has(name)) continue;
      if (told.has(name) && !given && i < lines.length - 1) continue;
      told.add(name);
      const said = sayValue(v);
      // An object that says nothing of itself: what it is, to be opened.
      const words = (said.text || said.type.replace(/@.*$/, "")).replace(/\s+/g, " ");
      if (!words) continue;
      const short = words.length > ONE_VALUE ? `${words.slice(0, ONE_VALUE)}…` : words;
      here.set(name, { name, text: `${name} = ${short}`, changed: !!v.changed });
    }
    if (here.size) out.set(i, [...here.values()].slice(0, 4));
  }
  return out;
}

const placeField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(set, tr) {
    for (const e of tr.effects) {
      if (!e.is(setPlace)) continue;
      const { doc } = tr.state;
      const at = e.value;
      if (!at || at.line > doc.lines) return Decoration.none;
      const out: Range<Decoration>[] = [
        Decoration.line({ class: at.top ? "cm-stopped" : "cm-stopped-below" }).range(
          doc.line(at.line).from,
        ),
      ];
      const s = session();
      if (s?.variables.length) {
        // The frame's own range is not told: a line at the margin of the method ends it.
        let first = at.line;
        const depth = /^\s*/.exec(doc.line(at.line).text)?.[0].length ?? 0;
        while (first > 1 && at.line - first < VALUES_ABOVE) {
          const text = doc.line(first).text;
          const indent = /^\s*/.exec(text)?.[0].length ?? 0;
          if (
            text.trim() &&
            indent < depth &&
            /[)\w]\s*\{\s*$/.test(text) &&
            !/^\s*(?:if|for|while|else|try|catch|switch|when|do|\})/.test(text)
          )
            break;
          first--;
        }
        // Names of the method hide fields of the same name.
        const names = [...s.fields, ...s.variables];
        const lines: string[] = [];
        for (let n = first; n <= at.line; n++) lines.push(doc.line(n).text);
        for (const [i, text] of valuesBeside(lines, names))
          out.push(
            Decoration.widget({ widget: new Values(text), side: 2 }).range(doc.line(first + i).to),
          );
      }
      return Decoration.set(out, true);
    }
    return set.map(tr.changes);
  },
  provide: (f) => EditorView.decorations.from(f),
});

/**
 * The expression at a place: what is selected, else a name with what stands
 * before it, `order.lines` in `order.lines.size()`. With `calls` also the call.
 */
export function expressionAt(state: EditorState, at: number, calls = false): string {
  const { from, to } = state.selection.main;
  if (from < to && at >= from && at <= to) return state.sliceDoc(from, to).trim();
  const line = state.doc.lineAt(at);
  const here = at - line.from;
  for (const m of line.text.matchAll(/[A-Za-z_$][\w$]*(?:\??\.[A-Za-z_$][\w$]*)*/g)) {
    if (here < m.index || here > m.index + m[0].length) continue;
    const rest = m[0].slice(here - m.index).search(/\??\./);
    let end = rest < 0 ? m.index + m[0].length : here + rest;
    if (/^\s*\(/.test(line.text.slice(end))) {
      if (!calls) return "";
      let deep = 0;
      let i = end;
      for (; i < line.text.length; i++) {
        if (line.text[i] === "(") deep++;
        else if (line.text[i] === ")" && --deep === 0) break;
      }
      if (deep) return "";
      end = i + 1;
    }
    return line.text.slice(m.index, end);
  }
  return "";
}
const WORD =
  /^(?:if|else|for|while|do|switch|when|case|return|new|val|var|fun|class|void|int|long|boolean|public|private|protected|static|final|import|package|try|catch|finally|throw|in|is|as)$/;
/**
 * The value under the pointer while this file is stopped in, as a tree in the
 * card. Calls are left out: evaluating one could change something.
 */
export async function valueAt(state: EditorState, file: string, at: number) {
  if (!standsAt(file)) return null;
  const text = expressionAt(state, at);
  if (!text || !harmless(text) || WORD.test(text)) return null;
  const v = nameHere(text) ? null : await evaluate(text, "hover").catch(() => null);
  if (!v && !nameHere(text)) return null;
  const { showHeld } = await import("../views/valuePanel");
  return { show: (dom: HTMLElement) => showHeld(dom, text, v) };
}
/** ⌥ and a click: the value of what is there, calls too. */
export function peekAt(view: EditorView, file: string, e: MouseEvent): boolean {
  if (!standsAt(file)) return false;
  const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
  const text = pos === null ? "" : expressionAt(view.state, pos, true);
  if (!text) return false;
  setPeek({ text, x: e.clientX, y: e.clientY + 12, run: true });
  return true;
}

/** The number under the dot a click would put, while the pointer is beside it. */
function askBreak(view: EditorView, beside: HTMLElement | null) {
  const numbers = view.dom.querySelector(".cm-lineNumbers");
  if (!numbers) return;
  numbers.querySelector(".ask")?.classList.remove("ask");
  if (!beside || beside.childElementCount) return;
  const { top } = beside.getBoundingClientRect();
  for (const el of numbers.children)
    if (Math.abs(el.getBoundingClientRect().top - top) < 1) return el.classList.add("ask");
}

/** The number of a line and the strip beside it both put a breakpoint. */
export const breakClicks = (file: string) => ({
  mousedown(view: EditorView, line: { from: number }, event: Event) {
    const e = event as MouseEvent;
    // Ctrl-click asks for the menu on a Mac.
    if (e.button !== 0 || e.ctrlKey) return false;
    e.preventDefault();
    toggleBreakpoint(file, view.state.doc.lineAt(line.from).number);
    return true;
  },
  contextmenu(view: EditorView, line: { from: number }, event: Event) {
    event.preventDefault();
    breakMenu(event as MouseEvent, file, view.state.doc.lineAt(line.from).number);
    return true;
  },
  mousemove(view: EditorView, _line: unknown, event: Event) {
    askBreak(view, (event.target as HTMLElement).closest<HTMLElement>(".cm-gutterElement"));
    return false;
  },
  mouseleave(view: EditorView) {
    askBreak(view, null);
    return false;
  },
});

/** Breakpoints, the stopped line and fresh marks for one file. */
export const debugMarks = (file: string): Extension => [
  breakField,
  placeField,
  // On the number of its line, as in IntelliJ.
  lineNumberMarkers.compute([breakField], (s) => s.field(breakField)),
  ViewPlugin.define((view) => {
    let gone = false;
    // A state cannot change while it is being drawn: these come just after.
    const later = (f: () => void) => queueMicrotask(() => !gone && f());
    const dispose = createRoot((off) => {
      createEffect(() => {
        const list = (breakpoints[file] ?? []).map((b) => ({ ...b }));
        const live = Object.values(sessions).filter((s) => s.state !== "ended");
        const held = live.length ? live.flatMap((s) => s.held[file] ?? []) : null;
        const off = muted();
        later(() => view.dispatch({ effects: setBreaks.of({ list, held, muted: off }) }));
      });
      let stood = false;
      createEffect(() => {
        stopTick();
        const at = standsAt(file);
        if (!at && !stood) return;
        stood = !!at;
        later(() => view.dispatch({ effects: setPlace.of(at) }));
      });
      createEffect(
        on(
          [verdicts, () => testRun()?.state, () => testRun()?.id, runs, preparing],
          () => later(() => view.dispatch({ effects: redraw.of(null) })),
          { defer: true },
        ),
      );
      return off;
    });
    return {
      update(u) {
        if (!u.docChanged || !breakpoints[file]?.length) return;
        // They move with their lines; one whose line was deleted joins the next.
        const lines: number[] = [];
        u.state.field(breakField).between(0, u.state.doc.length, (from) => {
          lines.push(u.state.doc.lineAt(from).number);
        });
        const list = breakpoints[file] ?? [];
        if (lines.length === list.length && lines.some((n, i) => n !== list[i]?.line)) {
          const seen = new Set<number>();
          const next = list.flatMap((b, i) => {
            const line = lines[i] ?? b.line;
            if (seen.has(line)) return [];
            seen.add(line);
            return [{ ...b, line }];
          });
          later(() => setFileBreakpoints(file, next, true));
        }
      },
      destroy() {
        gone = true;
        dispose();
      },
    };
  }),
];
