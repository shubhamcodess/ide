/** Test coverage: running with it, and its marks on the numbers of the lines. */
import {
  type Extension,
  type Range,
  RangeSet,
  type RangeSet as Set_,
  StateEffect,
  StateField,
  type Text,
} from "@codemirror/state";
import { type EditorView, GutterMarker, lineNumberMarkers, ViewPlugin } from "@codemirror/view";
import { createEffect, createRoot, createSignal, on } from "solid-js";
import { openView } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call, type DaemonEvent } from "../core/rpc";
import { message, type Pick, type Profile } from "../core/running";
import { projectOf } from "./codeTools";
import { withWork } from "./state";

/** Covered, and all. */
export type Count = [number, number];
export interface CoverClass {
  name: string;
  file: string;
  line: number;
  lines: Count;
  branches: Count;
}
export interface CoverPackage {
  name: string;
  module: string | null;
  lines: Count;
  branches: Count;
  classes: CoverClass[];
}
export interface Coverage {
  root: string;
  at_ms: number;
  tests: Pick[];
  /** The application it is of, in place of tests. */
  app?: string | null;
  lines: Count;
  branches: Count;
  packages: CoverPackage[];
  notes: string[];
}
export interface CoverLine {
  line: number;
  missed: number;
  ran: number;
  branches_missed: number;
  branches: number;
}
export interface CoverMethod {
  name: string;
  line: number;
  lines: Count;
  branches: Count;
}
export interface CoverFile {
  changed: boolean;
  lines: CoverLine[];
  classes: { name: string; methods: CoverMethod[] }[];
}

/** The coverage shown now, of one repository. */
export const [coverage, setCoverage] = createSignal<Coverage | null>(null);
/** Counts up when there is another one, so that open files ask again. */
const [tick, setTick] = createSignal(0);
export const [marksOn, setMarksOn] = createSignal(true);

export async function loadCoverage(root: string): Promise<Coverage | null> {
  const c = await call<Coverage | null>("test.coverage", { path: root }, 30_000);
  setCoverage(c);
  setTick((n) => n + 1);
  return c;
}
export async function clearCoverage() {
  const c = coverage();
  if (!c) return;
  await call("test.coverage.clear", { path: c.root });
  setCoverage(null);
  setTick((n) => n + 1);
}
export const coverFile = (root: string, file: string) =>
  call<CoverFile | null>("test.coverage.file", { path: root, file }, 30_000);

const size = (bytes: number) => `${(bytes / 1_000_000).toFixed(1)} MB`;

/** Whether the coverage tool is here; asks before it is downloaded. */
async function ready(then: () => void): Promise<boolean> {
  const t = await call<{ ready: boolean; bytes: number; from: string; version: string }>(
    "test.coverage.tool",
    {},
  );
  if (t.ready) return true;
  notify({
    kind: "info",
    text: `Coverage needs the tool JaCoCo ${t.version}, once: ${size(t.bytes)} from ${t.from}.`,
    actions: [
      {
        label: "Download and run",
        run: () =>
          void withWork("Getting JaCoCo…", call("test.coverage.install", {}, 180_000))
            .then((r) => r && then())
            .catch((e) =>
              notify({ kind: "error", text: `JaCoCo could not be downloaded: ${message(e)}` }),
            ),
      },
    ],
  });
  return false;
}

/** Does something that needs the coverage tool, once it is here. */
export async function withJacoco(then: () => Promise<void>) {
  try {
    if (await ready(() => void withJacoco(then))) await then();
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

/** An application that ran with coverage ended. */
export function appCovered(e: DaemonEvent) {
  type Data = { root?: string; reason?: string | null };
  const p = e.payload as ({ data?: Data } & Data) | undefined;
  const { root, reason } = p?.data ?? p ?? {};
  if (reason) return notify({ kind: "error", text: `The coverage could not be read: ${reason}` });
  if (root) void covered(root, true);
}

export async function runCovered(root: string, tests: Pick[], options?: Partial<Profile>) {
  try {
    if (!(await ready(() => void runCovered(root, tests, options)))) return;
    await (await import("./testing")).runTests(root, tests, "cover", options);
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

/** After a run with coverage: its numbers, in front unless a test failed. */
export async function covered(root: string, passed: boolean) {
  await loadCoverage(root).catch((e) =>
    notify({ kind: "error", text: `The coverage could not be read: ${message(e)}` }),
  );
  if (passed && coverage()) openView("coverage", { singleton: true, where: "bottom" });
}

// ------------------------------------------------------------------- marks

export type Kind = "none" | "part" | "full";
/** A line counts as run in part when something on it, or a branch, did not. */
export const kindOf = (l: CoverLine): Kind =>
  !l.ran ? "none" : l.missed || l.branches_missed ? "part" : "full";

export function wordsOf(l: CoverLine): string {
  const kind = kindOf(l);
  if (kind === "none") return "No test runs this line";
  if (l.branches_missed)
    return `Tests take ${l.branches - l.branches_missed} of ${l.branches} branches here`;
  return kind === "part" ? "Tests run a part of this line" : "Tests run this line";
}

class CoverMarker extends GutterMarker {
  override elementClass: string;
  // It stays with its line when others are put before it.
  override startSide = 1;
  override endSide = 1;
  constructor(readonly at: CoverLine) {
    super();
    this.elementClass = `cm-cover ${kindOf(at)}`;
  }
  override eq(o: CoverMarker) {
    return kindOf(o.at) === kindOf(this.at) && wordsOf(o.at) === wordsOf(this.at);
  }
}

export function marksOf(doc: Text, lines: CoverLine[]): Set_<GutterMarker> {
  const out: Range<GutterMarker>[] = [];
  for (const l of lines)
    if (l.line >= 1 && l.line <= doc.lines)
      out.push(new CoverMarker(l).range(doc.line(l.line).from));
  return RangeSet.of(out, true);
}

const setLines = StateEffect.define<CoverLine[]>();
export const coverField = StateField.define<Set_<GutterMarker>>({
  create: () => RangeSet.empty,
  update(set, tr) {
    for (const e of tr.effects) if (e.is(setLines)) return marksOf(tr.state.doc, e.value);
    if (!tr.docChanged || !set.size) return set;
    // What is typed now was not run: a line that changes loses its mark.
    let next = set.map(tr.changes);
    const { doc } = tr.state;
    const old = tr.startState.doc;
    tr.changes.iterChangedRanges((a, b, from, to) => {
      const first = doc.lineAt(from);
      const last = doc.lineAt(to);
      // Whole lines put before or after a line leave that line as it was.
      const kept = new Set<number>();
      if (from === first.to && from > first.from && old.lineAt(a).to === a) kept.add(first.from);
      if (to === last.from && old.lineAt(b).from === b) kept.add(last.from);
      next = next.update({
        filterFrom: first.from,
        filterTo: last.to,
        filter: (at) => kept.has(at),
      });
    });
    return next;
  },
  provide: (f) => lineNumberMarkers.from(f),
});
export { setLines as setCoverLines };

/** The mark of the line that begins at `from`. */
function at(view: EditorView, from: number): CoverLine | null {
  let hit: CoverLine | null = null;
  view.state.field(coverField, false)?.between(from, from, (_f, _t, m) => {
    hit = (m as CoverMarker).at;
  });
  return hit;
}

/** Marks of a file, and again whenever other tests ran. */
export function coverMarks(file: string): Extension {
  return [
    coverField,
    ViewPlugin.define((view) => {
      let gone = false;
      const load = async () => {
        const root = coverage()?.root;
        const inside = root && file.startsWith(`${root}/`);
        const f = marksOn() && inside ? await coverFile(root, file).catch(() => null) : null;
        if (gone) return;
        const had = view.state.field(coverField).size;
        if (f?.lines.length || had) view.dispatch({ effects: setLines.of(f?.lines ?? []) });
      };
      const dispose = createRoot((d) => {
        createEffect(on([tick, marksOn], () => void setTimeout(load, 0)));
        return d;
      });
      // The last coverage of the project is there after a restart, too.
      if (!coverage())
        void projectOf(file)
          .then((root) => {
            if (!root || asked.has(root) || coverage()) return;
            asked.add(root);
            return loadCoverage(root);
          })
          .catch(() => undefined);
      return {
        destroy() {
          gone = true;
          dispose();
        },
      };
    }),
  ];
}
/** Projects that were asked for a coverage of before. */
const asked = new Set<string>();

/** Says what a line's colour means while the pointer is on its number. */
export function coverHover(view: EditorView, from: number, e: Event) {
  const el = (e.target as HTMLElement).closest<HTMLElement>(".cm-gutterElement");
  if (!el) return;
  const l = at(view, from);
  if (l) el.title = `${wordsOf(l)}. Click to see which.`;
  else el.removeAttribute("title");
}

interface Who {
  tests: { class: string; method: string }[];
  outside: boolean;
  together: boolean;
  known: boolean;
}
const short = (c: string) => c.split(".").pop()?.replaceAll("$", " › ") ?? c;

/** A click on the number of a marked line: which tests run it. */
export function coverMenu(view: EditorView, from: number, file: string, e: MouseEvent): boolean {
  const l = at(view, from);
  const root = coverage()?.root;
  if (!l || !root) return false;
  const { clientX, clientY } = e;
  const line = view.state.doc.lineAt(from).number;
  void showWho(root, file, line, l, clientX, clientY);
  return true;
}
async function showWho(
  root: string,
  file: string,
  line: number,
  l: CoverLine,
  x: number,
  y: number,
) {
  let who: Who | null = null;
  if (l.ran)
    who = await withWork(
      "Looking for the tests of this line…",
      call<Who | null>("test.coverage.tests", { path: root, file, line }, 60_000),
    ).catch((e) => {
      notify({ kind: "error", text: message(e) });
      return null;
    });
  const tests = who?.tests ?? [];
  const run = (list: Who["tests"], cover: boolean) =>
    cover
      ? runCovered(root, picks(list))
      : import("./testing").then((t) => t.runTests(root, picks(list)));
  const rows: MenuEntry[] = tests.slice(0, 12).map((t) => ({
    label: t.method || short(t.class),
    meta: t.method ? short(t.class) : undefined,
    run: () => void run([t], false),
  }));
  if (tests.length > 12)
    rows.push({ label: `and ${tests.length - 12} more`, disabled: true, run: () => {} });
  if (l.ran && !tests.length)
    rows.push({
      label: who?.outside
        ? "It ran outside of a test, in setup"
        : who?.together
          ? "Tests that ran at the same time cannot be told apart"
          : who?.known
            ? "The file changed since the tests ran"
            : "Which test runs it is known with JUnit 5 only",
      disabled: true,
      run: () => {},
    });
  openContextMenu(x, y, [
    { label: wordsOf(l), heading: true },
    ...rows,
    "-",
    ...(tests.length > 1
      ? [{ label: `Run these ${tests.length} tests`, run: () => void run(tests, false) }]
      : []),
    {
      label: "Show the coverage",
      run: () => openView("coverage", { singleton: true, where: "bottom" }),
    },
    { label: "Hide the colours", run: () => setMarksOn(false) },
  ]);
}

/** A name made for people cannot be looked up: the whole class runs then. */
export function picks(tests: { class: string; method: string }[]): Pick[] {
  const seen = new Set<string>();
  const out: Pick[] = [];
  for (const t of tests) {
    const method = /^[\w$ -]+$/.test(t.method) ? t.method : null;
    const key = `${t.class}#${method}`;
    if (!t.class || seen.has(key)) continue;
    seen.add(key);
    out.push({ class: t.class, method });
  }
  return out;
}

/** Not quite all is never "100 %", and something never "0 %". */
export function percent([some, all]: Count): string {
  if (!all) return "";
  const p = (some / all) * 100;
  if (some && p < 1) return "< 1 %";
  if (some < all && p > 99) return "99 %";
  return `${Math.round(p)} %`;
}
/** `4, 5, 6, 9` as `4–6, 9`. */
export function spans(lines: number[]): string {
  const out: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const from = lines[i] as number;
    while (lines[i + 1] === (lines[i] as number) + 1) i++;
    out.push(lines[i] === from ? `${from}` : `${from}–${lines[i]}`);
  }
  return out.join(", ");
}
