/**
 * The debugger: breakpoints, sessions and what a stopped thread shows. Several
 * sessions can run at once (services that call each other); the Debugger window
 * shows one. A session is followed by one waiting request, not by a clock.
 */
import { createSignal } from "solid-js";
import { createStore, produce } from "solid-js/store";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { alive, message, type TestRun } from "../core/running";
import { goTo } from "./goto";
import { relative } from "./navigate";
import { savedAt } from "./state";

export interface Breakpoint {
  /** 1-based. */
  line: number;
  on: boolean;
  condition?: string;
  /** Says this and goes on; `{expression}` is filled in. */
  log?: string;
  /** Stops from this hit on. */
  hits?: string;
  /** Taken away once it stopped. */
  once?: boolean;
}
export interface Frame {
  id: number;
  name: string;
  line: number;
  path?: string | null;
  source?: string | null;
  hint?: string | null;
}
export interface Variable {
  name: string;
  value: string;
  type?: string | null;
  reference: number;
  named?: number | null;
  indexed?: number | null;
  expression?: string | null;
}
export interface Thread {
  id: number;
  name: string;
}
export interface Session {
  id: string;
  name: string;
  root: string;
  language: string;
  port: number;
  run?: string;
  test?: number;
  state: "running" | "stopped" | "ended";
  thread?: number;
  reason?: string;
  /** What was thrown, when it stopped for that. */
  thrown?: string;
  threads: Thread[];
  frames: Frame[];
  frame: number;
  scopes: { name: string; reference: number }[];
  variables: Variable[];
  output: { n: number; text: string; kind: string }[];
  /** Lines the JVM holds a breakpoint at, by file. */
  held: Record<string, number[]>;
  /** When it was attached. */
  since: number;
}

const BREAKPOINTS = "debug.breakpoints";
const EXCEPTIONS = "debug.exceptions";
const WATCHES = "debug.watches";
const OUTPUT_KEPT = 2000;

function kept<T>(key: string, none: T): T {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "null") as T) ?? none;
  } catch {
    return none;
  }
}

export const [breakpoints, setBreakpointStore] = createStore<Record<string, Breakpoint[]>>(
  kept(BREAKPOINTS, {}),
);
export const [muted, setMutedSignal] = createSignal(false);
export interface Exceptions {
  caught: boolean;
  uncaught: boolean;
  /** Only these; every one when empty. */
  classes: string[];
}
export const [exceptions, setExceptionsSignal] = createSignal<Exceptions>(
  kept(EXCEPTIONS, { caught: false, uncaught: false, classes: [] }),
);
export const [watches, setWatchesSignal] = createSignal<string[]>(kept(WATCHES, []));
export const [sessions, setSessions] = createStore<Record<string, Session>>({});
export const [shown, setShown] = createSignal("");
/** Goes up when the stopped place or a value changed: values are read again. */
export const [stopTick, setStopTick] = createSignal(0);

export const session = (): Session | undefined => sessions[shown()];
export const frameHere = (): Frame | undefined => session()?.frames[session()?.frame ?? 0];
/** The line execution stands at in a file, 1-based, of the session that is shown. */
export function standsAt(file: string): { line: number; top: boolean } | null {
  const s = session();
  const f = frameHere();
  return s?.state === "stopped" && f?.path === file ? { line: f.line, top: s.frame === 0 } : null;
}

const edit = (id: string, change: (s: Session) => void) =>
  setSessions(
    produce((all) => {
      const s = all[id];
      if (s) change(s);
    }),
  );
const living = () => Object.values(sessions).filter((s) => s.state !== "ended");

// --------------------------------------------------------------- breakpoints

const toSend = (list: Breakpoint[]) =>
  muted()
    ? []
    : list
        .filter((b) => b.on)
        .map((b) => ({
          line: b.line,
          condition: b.condition || undefined,
          log_message: b.log || undefined,
          hit_condition: b.hits || undefined,
        }));

/** The lines a debugger is told for a file: the person's, and one to run to. */
let runTo: { file: string; line: number } | null = null;
const linesOf = (file: string) => {
  const own = toSend(breakpoints[file] ?? []);
  return runTo?.file === file && !own.some((b) => b.line === runTo?.line)
    ? [...own, { line: runTo.line }]
    : own;
};

async function tell(file: string) {
  await Promise.all(
    living().map(async (s) => {
      try {
        const r = await call<{ breakpoints: { line?: number; verified: boolean }[] }>(
          "debug.breakpoints",
          { session: s.id, path: file, breakpoints: linesOf(file) },
        );
        edit(s.id, (x) => {
          x.held[file] = r.breakpoints.filter((b) => b.verified).map((b) => b.line ?? 0);
        });
      } catch {
        // The session is ending, or the file belongs to another application.
      }
    }),
  );
}

export function setFileBreakpoints(file: string, list: Breakpoint[], quiet = false) {
  setBreakpointStore(
    produce((all) => {
      if (list.length) all[file] = [...list].sort((a, b) => a.line - b.line);
      else delete all[file];
    }),
  );
  localStorage.setItem(BREAKPOINTS, JSON.stringify(breakpoints));
  if (!quiet) void tell(file);
}
export function toggleBreakpoint(file: string, line: number) {
  const list = breakpoints[file] ?? [];
  setFileBreakpoints(
    file,
    list.some((b) => b.line === line)
      ? list.filter((b) => b.line !== line)
      : [...list, { line, on: true }],
  );
}
export function changeBreakpoint(file: string, line: number, change: Partial<Breakpoint>) {
  const list = breakpoints[file] ?? [];
  const known = list.find((b) => b.line === line) ?? { line, on: true };
  setFileBreakpoints(file, [...list.filter((b) => b.line !== line), { ...known, ...change }]);
}
export function removeAllBreakpoints() {
  for (const file of Object.keys(breakpoints)) setFileBreakpoints(file, []);
}
export function setMuted(on: boolean) {
  setMutedSignal(on);
  for (const file of Object.keys(breakpoints)) void tell(file);
}

const filtersOf = (e: Exceptions) =>
  (["caught", "uncaught"] as const).filter((k) => e[k]) as string[];
async function tellExceptions(s: Session) {
  const e = exceptions();
  await call("debug.exception_breakpoints", {
    session: s.id,
    filters: muted() ? [] : filtersOf(e),
    ...(s.language === "java" ? { classes: e.classes } : {}),
  });
}
export async function setExceptions(e: Exceptions) {
  setExceptionsSignal(e);
  localStorage.setItem(EXCEPTIONS, JSON.stringify(e));
  await Promise.all(
    living().map((s) =>
      tellExceptions(s).catch((x) => notify({ kind: "error", text: message(x) })),
    ),
  );
}
export function setWatches(list: string[]) {
  setWatchesSignal(list);
  localStorage.setItem(WATCHES, JSON.stringify(list));
}

// ------------------------------------------------------------------ sessions

export interface Attach {
  name: string;
  root: string;
  port: number;
  run?: string;
  test?: number;
}
const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

/**
 * Attaches once the JVM waits for it. The service looks whether something waits
 * at the port; knocking there would use up the one connection the JVM takes.
 */
export async function attachWhenReady(a: Attach): Promise<void> {
  for (;;) {
    const { listening } = await call<{ listening: boolean }>("debug.listening", { port: a.port });
    if (listening) break;
    if (a.run) {
      const r = await call<{ status: string }>("run.logs", { run: a.run, limit: 1 });
      if (!alive(r)) throw new Error("it ended before that");
    } else {
      const r = await call<TestRun>("test.status", { id: a.test });
      // Why nothing ran is told by the Tests window.
      if (r.state !== "running") return;
    }
    await pause(300);
  }
  await attach(a);
}

interface Attached {
  session: string;
  root: string;
  language: string;
  breakpoints: { path: string; breakpoints: { line?: number; verified: boolean }[] }[];
}

export async function attach(a: Attach): Promise<string> {
  const files = Object.keys(breakpoints).filter((f) => linesOf(f).length);
  const e = exceptions();
  const r = await call<Attached>(
    "debug.attach",
    {
      root: a.root,
      port: a.port,
      breakpoints: files.map((path) => ({ path, breakpoints: linesOf(path) })),
      // With names of classes they are told just after, in one request.
      exceptions: muted() || e.classes.length ? [] : filtersOf(e),
    },
    180_000,
  );
  setSessions(r.session, {
    id: r.session,
    name: a.name,
    root: a.root,
    language: r.language,
    port: a.port,
    run: a.run,
    test: a.test,
    state: "running",
    threads: [],
    frames: [],
    frame: 0,
    scopes: [],
    variables: [],
    output: [],
    since: Date.now(),
    held: Object.fromEntries(
      r.breakpoints.map((f) => [
        f.path,
        f.breakpoints.filter((b) => b.verified).map((b) => b.line ?? 0),
      ]),
    ),
  });
  setShown(r.session);
  openView("debugger", { singleton: true, where: "bottom" });
  void listen(r.session);
  const s = sessions[r.session];
  if (s && e.classes.length) await tellExceptions(s).catch(() => undefined);
  return r.session;
}

interface Event {
  n: number;
  event: string;
  body: Record<string, unknown> & {
    threadId?: number;
    reason?: string;
    text?: string;
    output?: string;
    category?: string;
    changeType?: string;
    message?: string;
    allThreadsContinued?: boolean;
  };
}

async function listen(id: string) {
  let after = 0;
  for (;;) {
    let r: { events: Event[]; last: number; ended: boolean };
    try {
      r = await call("debug.events", { session: id, after, wait_ms: 25_000 }, 40_000);
    } catch {
      end(id);
      return;
    }
    for (const e of r.events) {
      after = e.n;
      hear(id, e);
    }
    if (r.ended || r.events.some((e) => e.event === "terminated" || e.event === "exited")) {
      end(id);
      return;
    }
  }
}

function hear(id: string, e: Event) {
  if (e.event === "stopped") void stopped(id, e);
  else if (e.event === "continued") {
    const s = sessions[id];
    if (s && (e.body.allThreadsContinued || e.body.threadId === s.thread)) goes(id);
  } else if (e.event === "output" && e.body.output) {
    const text = e.body.output;
    edit(id, (s) => {
      s.output.push({ n: e.n, text, kind: e.body.category ?? "console" });
      if (s.output.length > OUTPUT_KEPT) s.output.splice(0, s.output.length - OUTPUT_KEPT);
    });
  } else if (e.event === "breakpoint") {
    // A class was loaded: its breakpoints hold now.
    const b = e.body.breakpoint as
      | { line?: number; verified?: boolean; source?: { path?: string } }
      | undefined;
    const path = b?.source?.path;
    const line = b?.line;
    if (path && line && b?.verified)
      edit(id, (s) => {
        s.held[path] = [...new Set([...(s.held[path] ?? []), line])];
      });
  } else if (e.event === "hotcodereplace") {
    if (e.body.changeType === "BUILD_COMPLETE")
      void swapCode(id, false, savedAt() > (sessions[id]?.since ?? 0));
    else if (e.body.changeType === "ERROR" && e.body.message)
      notify({ kind: "error", text: `The change is not in the running code: ${e.body.message}` });
  }
}

const goes = (id: string) => {
  edit(id, (s) => {
    s.state = "running";
    s.thread = undefined;
    s.reason = undefined;
    s.thrown = undefined;
    s.frames = [];
    s.variables = [];
    s.scopes = [];
    s.frame = 0;
  });
  setStopTick((n) => n + 1);
};

function end(id: string) {
  void call("debug.disconnect", { session: id }).catch(() => undefined);
  edit(id, (s) => {
    s.state = "ended";
    s.frames = [];
    s.variables = [];
    s.scopes = [];
  });
  setStopTick((n) => n + 1);
  // One that goes on is shown; the ended one stays to be read until then.
  const next = living()[0];
  if (shown() === id && next) setShown(next.id);
}

async function stopped(id: string, e: Event) {
  const thread = e.body.threadId;
  try {
    const st = await call<{ thread: number; frames: Frame[] }>("debug.stack", {
      session: id,
      thread,
    });
    let thrown: string | undefined;
    if (e.body.reason === "exception") {
      const x = await call<{ exceptionId?: string; description?: string }>("debug.request", {
        session: id,
        request: "exceptionInfo",
        arguments: { threadId: st.thread },
      }).catch(() => null);
      // The description is the exception as text, in quotes.
      thrown = (x?.description ?? x?.exceptionId ?? e.body.text)?.replace(/^"(.*)"$/s, "$1");
    }
    // The first frame of the person's own code is where they want to look.
    const own = st.frames.findIndex((f) => relative(f.path ?? null));
    const at = e.body.reason === "exception" ? Math.max(0, own) : 0;
    edit(id, (s) => {
      s.state = "stopped";
      s.thread = st.thread;
      s.reason = e.body.reason;
      s.thrown = thrown;
      s.frames = st.frames;
      s.frame = at;
    });
    setShown(id);
    openView("debugger", { singleton: true, where: "bottom" });
    const f = st.frames[at];
    const target = runTo;
    if (target) {
      runTo = null;
      void tell(target.file);
    }
    if (f?.path) {
      const once = (breakpoints[f.path] ?? []).find((b) => b.once && b.line === f.line);
      if (once)
        setFileBreakpoints(
          f.path,
          (breakpoints[f.path] ?? []).filter((b) => b !== once),
        );
    }
    await showFrame(id, at);
    const t = await call<{ threads: Thread[] }>("debug.threads", { session: id });
    edit(id, (s) => {
      s.threads = t.threads;
    });
  } catch {
    // It went on before it could be read.
  }
}

/** Reads a frame's values and opens its line. */
export async function showFrame(id: string, index: number) {
  const f = sessions[id]?.frames[index];
  if (!f) return;
  edit(id, (s) => {
    s.frame = index;
  });
  const at = relative(f.path ?? null);
  if (at) goTo(at.root, at.path, f.line);
  await readValues(id);
}

async function readValues(id: string) {
  const s = sessions[id];
  const f = s?.frames[s.frame];
  if (!f) return;
  const { scopes } = await call<{ scopes: { name: string; reference: number }[] }>("debug.scopes", {
    session: id,
    frame: f.id,
  });
  const first = scopes[0];
  const variables = first ? await children(id, first.reference) : [];
  if (sessions[id]?.frames[sessions[id]?.frame ?? 0]?.id !== f.id) return;
  edit(id, (x) => {
    x.scopes = scopes;
    x.variables = variables;
  });
  setStopTick((n) => n + 1);
}

export const PAGE = 100;
export const children = async (id: string, reference: number, start?: number) =>
  (
    await call<{ variables: Variable[] }>("debug.variables", {
      session: id,
      reference,
      ...(start === undefined ? {} : { start, count: PAGE }),
    })
  ).variables;

export async function showThread(id: string, thread: number) {
  try {
    const st = await call<{ frames: Frame[] }>("debug.stack", { session: id, thread });
    edit(id, (s) => {
      s.thread = thread;
      s.frames = st.frames;
      s.frame = 0;
    });
    await showFrame(id, 0);
  } catch {
    notify({ kind: "info", text: "This thread is running: pause it to see where it is." });
  }
}

export type Step = "continue" | "next" | "step_in" | "step_out" | "pause";
export async function step(kind: Step, target?: number) {
  const s = session();
  if (!s || s.state === "ended" || (kind === "pause") !== (s.state === "running")) return;
  const { thread } = s;
  if (kind !== "pause") goes(s.id);
  try {
    await call(`debug.${kind}`, { session: s.id, thread, ...(target ? { target } : {}) });
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

export async function runToLine(file: string, line: number) {
  runTo = { file, line };
  await tell(file);
  await step("continue");
}

export interface Target {
  id: number;
  label: string;
}
export async function stepTargets(): Promise<Target[]> {
  const s = session();
  const f = frameHere();
  if (!s || !f) return [];
  const r = await call<{ targets?: Target[] }>("debug.request", {
    session: s.id,
    request: "stepInTargets",
    arguments: { frameId: f.id },
  });
  return r.targets ?? [];
}

export async function dropFrame(frame: number) {
  const s = session();
  if (!s) return;
  try {
    await call("debug.request", {
      session: s.id,
      request: "restartFrame",
      arguments: { frameId: frame },
    });
  } catch (e) {
    notify({ kind: "error", text: `The frame cannot be left: ${message(e)}` });
  }
}

export interface Value {
  result: string;
  type?: string | null;
  reference: number;
}
export function evaluate(expression: string, context = "repl"): Promise<Value> {
  const s = session();
  const f = frameHere();
  if (!s || !f) return Promise.reject(new Error("nothing is stopped"));
  return call<Value>("debug.evaluate", { session: s.id, expression, frame: f.id, context }, 60_000);
}

export async function setValue(reference: number, name: string, value: string) {
  const s = session();
  if (!s) return;
  await call("debug.request", {
    session: s.id,
    request: "setVariable",
    arguments: { variablesReference: reference, name, value },
  });
  await readValues(s.id);
}

/** Stops when a field is written. It lives as long as the session. */
export async function watchField(reference: number, name: string) {
  const s = session();
  if (!s) return;
  try {
    const info = await call<{ dataId?: string | null; description?: string }>("debug.request", {
      session: s.id,
      request: "dataBreakpointInfo",
      arguments: { variablesReference: reference, name },
    });
    if (!info.dataId) {
      notify({ kind: "info", text: `${name} is not a field, so it cannot be watched.` });
      return;
    }
    const all = [...(fields.get(s.id) ?? []), { dataId: info.dataId, accessType: "write" }];
    fields.set(s.id, all);
    await call("debug.request", {
      session: s.id,
      request: "setDataBreakpoints",
      arguments: { breakpoints: all },
    });
    notify({ kind: "success", text: `Stops when ${name} is written, until this session ends.` });
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}
const fields = new Map<string, { dataId: string; accessType: string }[]>();

/** Puts saved method bodies into the running JVM; says what it cannot take. */
export async function swapCode(id = shown(), asked = false, tell = true) {
  const s = sessions[id];
  if (!s || s.state === "ended" || s.language !== "java") return;
  try {
    const r = await call<{ changedClasses?: string[]; errorMessage?: string | null }>(
      "debug.request",
      { session: id, request: "redefineClasses", arguments: {} },
      60_000,
    );
    const n = r.changedClasses?.length ?? 0;
    // The build's first look at the project replaces classes with the same code.
    if (!tell) return;
    if (r.errorMessage)
      notify({
        kind: "error",
        text: `The change is not in the running code: ${r.errorMessage}. Start it again to have it.`,
      });
    else if (n)
      notify({
        kind: "success",
        text: `${s.name} runs the new code of ${n} ${n === 1 ? "class" : "classes"}.`,
      });
    else if (asked) notify({ kind: "info", text: "Nothing changed since the last time." });
  } catch (e) {
    if (asked) notify({ kind: "error", text: message(e) });
  }
}

/** Ends debugging. What we started is stopped with it; what was attached to goes on. */
export async function finish(id = shown()) {
  const s = sessions[id];
  if (!s) return;
  if (s.state !== "ended") {
    await call("debug.disconnect", { session: id, terminate: false }).catch(() => undefined);
    if (s.run) await call("run.stop", { run: s.run }, 40_000).catch(() => undefined);
    if (s.test) await call("test.stop", { id: s.test }).catch(() => undefined);
  }
  end(id);
}
export const forget = (id: string) =>
  setSessions(
    produce((all) => {
      delete all[id];
    }),
  );
