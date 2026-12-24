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
  gutter,
  ViewPlugin,
  WidgetType,
} from "@codemirror/view";
import { createEffect, createRoot, on } from "solid-js";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { configFor, editConfigs, message, start } from "../core/running";
import { iconElement } from "../kit/icons";
import { type Lens, projectOf } from "./codeTools";
import {
  type Breakpoint,
  breakpoints,
  changeBreakpoint,
  evaluate,
  muted,
  runToLine,
  session,
  sessions,
  setFileBreakpoints,
  standsAt,
  stopTick,
  toggleBreakpoint,
} from "./debug";
import { runTests, verdicts } from "./testing";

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

const verdictOf = (l: Lens) => {
  const t = l.target;
  return t?.class ? verdicts().get(t.method ? `${t.class}#${t.method}` : t.class) : undefined;
};
const titleOf = (l: Lens) => l.title.replace(/^Run (tests in )?/, "");

function lensMenu(e: MouseEvent, l: Lens, root: string) {
  openContextMenu(e.clientX, e.clientY, [
    { label: `Run ${titleOf(l)}`, run: () => void runLens(l, root, false) },
    { label: `Debug ${titleOf(l)}`, run: () => void runLens(l, root, true) },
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

class RunMarker extends GutterMarker {
  readonly verdict: string | undefined;
  constructor(
    readonly lens: Lens,
    readonly root: string,
  ) {
    super();
    this.verdict = verdictOf(lens);
  }
  override eq(o: RunMarker) {
    return o.lens.title === this.lens.title && o.verdict === this.verdict;
  }
  override toDOM() {
    const el = document.createElement("span");
    const bad = this.verdict === "failed" || this.verdict === "error";
    el.className = `cm-run-mark${bad ? " bad" : this.verdict === "passed" ? " good" : ""}`;
    el.append(iconElement(bad ? "error" : this.verdict === "passed" ? "check" : "play", 13));
    el.title = `${this.lens.title}${this.verdict ? ` (${this.verdict} last time)` : ""}`;
    return el;
  }
}

class Buttons extends WidgetType {
  readonly verdict: string | undefined;
  constructor(
    readonly lens: Lens,
    readonly root: string,
    readonly indent: number,
  ) {
    super();
    this.verdict = verdictOf(lens);
  }
  override eq(o: Buttons) {
    return (
      o.lens.title === this.lens.title && o.indent === this.indent && o.verdict === this.verdict
    );
  }
  override get estimatedHeight() {
    return 22;
  }
  toDOM() {
    const el = document.createElement("div");
    el.className = "cm-run-line";
    el.style.paddingLeft = `calc(${this.indent}ch + 6px)`;
    const button = (icon: "play" | "bug", text: string, debug: boolean) => {
      const b = document.createElement("button");
      b.type = "button";
      b.tabIndex = -1;
      b.className = icon;
      b.append(iconElement(icon, 13), text);
      b.title = `${text} ${titleOf(this.lens)}`;
      b.addEventListener("mousedown", (e) => {
        e.preventDefault();
        if (e.button === 0) void runLens(this.lens, this.root, debug);
      });
      el.append(b);
    };
    const what =
      this.lens.kind === "test_class" ? " all tests" : this.lens.kind === "main" ? "" : " test";
    button("play", `Run${what}`, false);
    button("bug", "Debug", true);
    el.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      e.stopPropagation();
      lensMenu(e, this.lens, this.root);
    });
    if (this.verdict) {
      const v = document.createElement("span");
      v.className = this.verdict === "passed" ? "good" : this.verdict === "skipped" ? "" : "bad";
      v.textContent =
        this.verdict === "passed" ? "Passed" : this.verdict === "skipped" ? "Skipped" : "Failed";
      el.append(v);
    }
    return el;
  }
  override ignoreEvent() {
    return true;
  }
}

interface Marks {
  lenses: Lenses | null;
  gutter: RangeSet<GutterMarker>;
  above: DecorationSet;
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
  };
}

const lensField = StateField.define<Marks>({
  create: () => ({ lenses: null, gutter: RangeSet.empty, above: Decoration.none }),
  update(m, tr) {
    for (const e of tr.effects) if (e.is(setLenses)) return draw(tr.state, e.value);
    let now = m;
    if (tr.docChanged)
      now = {
        lenses: m.lenses,
        gutter: m.gutter.map(tr.changes),
        above: m.above.map(tr.changes),
      };
    if (m.lenses && tr.effects.some((e) => e.is(redraw))) {
      // Where each one is now, in the order they were given.
      const at: number[] = [];
      const known = new Map<string, number>();
      now.gutter.between(0, tr.state.doc.length, (from, _t, mark) => {
        known.set((mark as RunMarker).lens.title, from);
      });
      for (const l of m.lenses.list) at.push(known.get(l.title) ?? -1);
      return draw(tr.state, m.lenses, at);
    }
    return now;
  },
  provide: (f) => EditorView.decorations.from(f, (m) => m.above),
});

export const runGutter: Extension = [
  lensField,
  gutter({
    class: "cm-run-gutter",
    markers: (v) => v.state.field(lensField).gutter,
    initialSpacer: () => new RunMarker({ line: 0, kind: "", title: "" }, ""),
    domEventHandlers: {
      mousedown(view, line, event) {
        const m = markAt(view, line.from);
        if (!m) return false;
        const e = event as MouseEvent;
        e.preventDefault();
        if (e.button === 0) void runLens(m.lens, m.root, e.altKey);
        return true;
      },
      contextmenu(view, line, event) {
        const m = markAt(view, line.from);
        if (!m) return false;
        event.preventDefault();
        lensMenu(event as MouseEvent, m.lens, m.root);
        return true;
      },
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
              b.condition || b.hits ? "asks" : "",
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

function breakMenu(e: MouseEvent, file: string, line: number) {
  const b = (breakpoints[file] ?? []).find((x) => x.line === line);
  const ask = async (key: "condition" | "log" | "hits", title: string, placeholder: string) => {
    const { openPicker } = await import("../core/palette");
    openPicker({
      title,
      placeholder,
      asTyped: true,
      initial: b?.[key] ?? "",
      items: (q) => [
        {
          id: "ok",
          label: q.trim() ? q.trim() : "Nothing: always",
          run: () => changeBreakpoint(file, line, { [key]: q.trim() || undefined }),
        },
      ],
    });
  };
  openContextMenu(e.clientX, e.clientY, [
    b
      ? { label: "Remove breakpoint", run: () => toggleBreakpoint(file, line) }
      : { label: "Add breakpoint", run: () => toggleBreakpoint(file, line) },
    ...(b
      ? [
          {
            label: b.on ? "Switch off" : "Switch on",
            run: () => changeBreakpoint(file, line, { on: !b.on }),
          },
        ]
      : []),
    "-" as const,
    {
      label: "Stop only when…",
      meta: b?.condition,
      run: () => void ask("condition", "Stop only when", "order.total() > 100"),
    },
    {
      label: "Stop from hit…",
      meta: b?.hits,
      run: () => void ask("hits", "Stop from this hit on", "10"),
    },
    {
      label: "Say something, do not stop…",
      meta: b?.log,
      run: () => void ask("log", "Write to the debug console", "total is {order.total()}"),
    },
    {
      label: b?.once ? "Keep after it stopped" : "Remove once it stopped",
      run: () => changeBreakpoint(file, line, { once: !b?.once }),
    },
    ...(session()?.state === "stopped"
      ? (["-", { label: "Run to this line", run: () => void runToLine(file, line) }] as const)
      : []),
  ]);
}

// --------------------------------------------------- the line it stands at

const setPlace = StateEffect.define<{ line: number; top: boolean } | null>();

class Values extends WidgetType {
  constructor(readonly text: string) {
    super();
  }
  override eq(o: Values) {
    return o.text === this.text;
  }
  toDOM() {
    const el = document.createElement("span");
    el.className = "cm-values";
    el.textContent = this.text;
    return el;
  }
}

const VALUES_ABOVE = 60;
const ONE_VALUE = 60;
/**
 * The values of names beside the lines that use them, from the stopped line up
 * to where its method starts: each name once a line, nearest lines first.
 */
export function valuesBeside(
  lines: string[],
  names: { name: string; value: string }[],
): Map<number, string> {
  const out = new Map<number, string>();
  const known = new Map(names.map((v) => [v.name, v.value]));
  for (const [i, text] of lines.entries()) {
    const code = text.replace(/\/\/.*$/, "").replace(/"(?:[^"\\]|\\.)*"/g, '""');
    const said: string[] = [];
    for (const m of code.matchAll(/(?<![\w.$])[A-Za-z_$][\w$]*(?!\s*\()/g)) {
      const value = known.get(m[0]);
      if (value === undefined || said.some((s) => s.startsWith(`${m[0]} = `))) continue;
      const short = value.length > ONE_VALUE ? `${value.slice(0, ONE_VALUE)}…` : value;
      said.push(`${m[0]} = ${short}`);
    }
    if (said.length) out.set(i, said.slice(0, 4).join("   "));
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
            !/^\s*(?:if|for|while|else|try|catch|switch|do|\})/.test(text)
          )
            break;
          first--;
        }
        const lines: string[] = [];
        for (let n = first; n <= at.line; n++) lines.push(doc.line(n).text);
        for (const [i, text] of valuesBeside(lines, s.variables))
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
 * The value of the name under the pointer while this file is stopped in. Calls
 * are left out: working one out could change something.
 */
export async function valueAt(state: EditorState, file: string, at: number) {
  if (!standsAt(file)) return null;
  const line = state.doc.lineAt(at);
  for (const m of line.text.matchAll(/[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)*/g)) {
    const from = line.from + m.index;
    if (at < from || at > from + m[0].length) continue;
    // Up to the name that is pointed at: `order.lines` in `order.lines.size()`.
    const rest = m[0].slice(at - from).search(/\./);
    const text = rest < 0 ? m[0] : m[0].slice(0, at - from + rest);
    if (/^\s*\(/.test(line.text.slice(m.index + text.length))) return null;
    const v = await evaluate(text, "hover").catch(() => null);
    return v && `\`\`\`java\n${text} = ${v.result}\n\`\`\`${v.type ? `\n${v.type}` : ""}`;
  }
  return null;
}

/** Breakpoints, the stopped line and fresh marks for one file. */
export const debugMarks = (file: string): Extension => [
  breakField,
  placeField,
  gutter({
    class: "cm-break-gutter",
    markers: (v) => v.state.field(breakField),
    domEventHandlers: {
      mousedown(view, line, event) {
        const e = event as MouseEvent;
        if (e.button !== 0) return false;
        e.preventDefault();
        toggleBreakpoint(file, view.state.doc.lineAt(line.from).number);
        return true;
      },
      contextmenu(view, line, event) {
        event.preventDefault();
        breakMenu(event as MouseEvent, file, view.state.doc.lineAt(line.from).number);
        return true;
      },
    },
  }),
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
        on(verdicts, () => later(() => view.dispatch({ effects: redraw.of(null) })), {
          defer: true,
        }),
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
