/**
 * The debugger: breakpoints, sessions and what a stopped thread shows. Several
 * sessions can run at once (services that call each other); the Debugger window
 * shows one. A session is followed by one waiting request, not by a clock.
 */
import { createSignal } from "solid-js";
import { createStore, produce, reconcile } from "solid-js/store";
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
  /** Named only when another one waits for it. */
  id?: string;
  /** Holds only after the breakpoint of this id stopped. */
  after?: string;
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
  hint?: { lazy?: boolean; attributes?: string[] } | null;
  /** Not what it was at the last stop. */
  changed?: boolean;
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
  /** Told to go on; what it showed stays until it stops again or time passes. */
  going?: boolean;
  /** How often it stopped. */
  stops: number;
  thread?: number;
  reason?: string;
  /** What was thrown, when it stopped for that. */
  thrown?: string;
  threads: Thread[];
  frames: Frame[];
  frame: number;
  scopes: { name: string; reference: number }[];
  variables: Variable[];
  /** Fields of the object it stands in, for the code only. */
  fields: Variable[];
  output: { text: string; kind: string }[];
  /** Lines the JVM holds a breakpoint at, by file. */
  held: Record<string, number[]>;
  /** The debugger's numbers of breakpoints, to know which one it stopped at. */
  ids: Record<number, { file: string; line: number }>;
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

/** A value or an expression that is open over the code, and where. */
export interface Peek {
  text: string;
  x: number;
  y: number;
  /** Evaluate it at once, also when it calls something. */
  run?: boolean;
  /** Ready to type an expression. */
  ask?: boolean;
  /** Ready to type a new value. */
  edit?: boolean;
}
export const [peek, setPeek] = createSignal<Peek | null>(null);

/** The breakpoint whose form is open over the code, and where. */
export const [breakEdit, setBreakEdit] = createSignal<{
  file: string;
  line: number;
  x: number;
  y: number;
} | null>(null);

export const session = (): Session | undefined => sessions[shown()];
export const frameHere = (): Frame | undefined => session()?.frames[session()?.frame ?? 0];
/** The line execution stands at in a file, 1-based, of the session that is shown. */
export function standsAt(file: string): { line: number; top: boolean } | null {
  const s = session();
  const f = frameHere();
  return s?.state === "stopped" && f?.path === file ? { line: f.line, top: s.frame === 0 } : null;
}

const NAMED = /^([\w$.<>[\]]+)@([0-9a-f]+)(?:\s+([\s\S]+))?$/;
/** `size=2` of a list or a map in words. */
const many = (t: string) =>
  t.replace(/^\s*size\s*=\s*(\d+)\s*$/, (_, n) => `${n} ${n === "1" ? "element" : "elements"}`);
/** Classes without their packages, in what an object says of itself. */
const brief = (t: string) => t.replace(/(?<![\w."/:-])(?:[a-z_]\w*\.)+(?=[A-Z])/g, "");
/** What Spring, Hibernate and Mockito put before a class at run time. */
const PROXY =
  /\$+(?:\w*SpringCGLIB|\w*ByCGLIB|HibernateProxy|ByteBuddy|MockitoMock)(?:\$[^@]*)?(?=@|$)/;
/** A value as it is shown: what it is, quietly, then what it says. */
export function sayValue(v: { value: string; type?: string | null }): {
  type: string;
  text: string;
  kind: "" | "string" | "number" | "word";
} {
  const plain = (t: string) => {
    const real = t.replace(PROXY, "");
    return real.replace(/^.*[.$](?=[^@])/, "").replace(/(?=@|$)/, real === t ? "" : " proxy");
  };
  const m = NAMED.exec(v.value);
  if (m) {
    const words = m[3] ?? "";
    // An entry of a map comes as "key":"value".
    const text = many(words.includes('":"') ? words : words.replace(/^"([\s\S]*)"$/, "$1"));
    // Without words of its own it says only its class and a number once more.
    const own = NAMED.exec(text);
    return {
      type: `${plain(m[1] ?? "")}@${m[2]}`,
      text: own && !own[3] ? "" : brief(text),
      kind: "",
    };
  }
  // The Kotlin debugger puts what an object says in quotes, as if it were text.
  const quoted = /^"([\s\S]*)"$/.exec(v.value);
  if (quoted && v.type && !/^(?:java\.lang\.)?String\b/.test(v.type))
    return /^[\w$.]+@[0-9a-f]+$/.test(quoted[1] ?? "")
      ? { type: plain(quoted[1] ?? ""), text: "", kind: "" }
      : { type: "", text: brief(quoted[1] ?? ""), kind: "" };
  // An entry of a map in Kotlin: `"tea" -> {Integer@883} 5`.
  if (!v.type && /^\S.* -> /.test(v.value) && !/^"(?:[^"\\]|\\.)* -> /.test(v.value))
    return { type: "", text: brief(v.value.replace(/\{[\w$.]+@\d+\} /g, "")), kind: "" };
  const kind = /^["']/.test(v.value)
    ? "string"
    : /^-?[\d.]+(?:E-?\d+)?[LlFfDd]?$/.test(v.value)
      ? "number"
      : /^(?:true|false|null)$/.test(v.value)
        ? "word"
        : /^(?:java\.lang\.)?String\b/.test(v.type ?? "")
          ? "string"
          : "";
  return {
    type: "",
    text: kind ? v.value : brief(many(v.value)),
    kind,
  };
}

const FRAME = /^(?:at )?(?:(.*)\.)?([^.()]+)\((.*)\)$/;
/** `Till.add(Till$Item)` and `at com.corp.Till.add(Till.kt:14)` in two parts. */
export function frameName(name: string): { method: string; owner: string } {
  const m = FRAME.exec(name.replace(/:\d+$/, ""));
  return m
    ? { method: m[2] ?? name, owner: (m[1] ?? "").replace(/^.*\.(?=[^.]+$)/, "") }
    : { method: name, owner: "" };
}
/** A frame that is the same one at the next stop, however far it got. */
const frameKey = (s: Session, i: number) => {
  const f = s.frames[i];
  const n = frameName(f?.name ?? "");
  return `${s.frames.length - i} ${f?.path ?? ""} ${n.owner}.${n.method}`;
};
/** Where a value is found again at the next stop. */
export const placeOf = (id: string) => {
  const s = sessions[id];
  return s ? frameKey(s, s.frame) : "";
};
/** Values as last seen, by session and place. */
const seen = new Map<string, Map<string, { stop: number; value: string; changed: boolean }>>();
/** Whether a value differs from the one at the stop before; and remembers it. */
export function differs(
  known: Map<string, { stop: number; value: string; changed: boolean }>,
  place: string,
  stop: number,
  value: string,
): boolean {
  const old = known.get(place);
  const changed = !!old && (old.value !== value || (old.stop === stop && old.changed));
  known.set(place, { stop, value, changed });
  return changed;
}
export function mark(id: string, place: string, value: string): boolean {
  const known = seen.get(id) ?? new Map();
  seen.set(id, known);
  return differs(known, place, sessions[id]?.stops ?? 0, value);
}

const edit = (id: string, change: (s: Session) => void) =>
  setSessions(
    produce((all) => {
      const s = all[id];
      if (s) change(s);
    }),
  );
const living = () => Object.values(sessions).filter((s) => s.state !== "ended");

/** A program is debugged: whoever talks to it may have to wait for a person. */
export const debugging = () => living().length > 0;
/** Where one of them stands now, if it does. */
export function standing(): { id: string; at: string } | null {
  const s = living().find((x) => x.state === "stopped");
  const f = s?.frames[s.frame];
  if (!s) return null;
  return {
    id: s.id,
    at: f?.path ? `${f.path.replace(/^.*[\\/]/, "")}:${f.line}` : (f?.name ?? ""),
  };
}

// --------------------------------------------------------------- breakpoints

/** Those that stopped, of the ones others wait for. */
const reached = new Set<string>();
const byId = (id: string) =>
  Object.values(breakpoints)
    .flat()
    .some((b) => b.id === id);
/** Waits for another breakpoint; not when that one is gone. */
const waits = (b: Breakpoint) => !!b.after && !reached.has(b.after) && byId(b.after);
/** Lets a breakpoint hold only after another one stopped. */
export function setAfter(file: string, line: number, other?: { file: string; line: number }) {
  if (!other) return changeBreakpoint(file, line, { after: undefined });
  const known = breakpoints[other.file]?.find((b) => b.line === other.line);
  const id = known?.id ?? `${Date.now().toString(36)}${other.line}`;
  if (!known?.id) changeBreakpoint(other.file, other.line, { id });
  changeBreakpoint(file, line, { after: id });
}

const toSend = (list: Breakpoint[]) =>
  muted()
    ? []
    : list
        .filter((b) => b.on && !waits(b))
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

interface Told {
  id?: number | null;
  line?: number;
  verified: boolean;
}
/** Takes in what the debugger said of the breakpoints of a file, in our order. */
function took(s: Session, file: string, sent: { line: number }[], got: Told[]) {
  s.held[file] = got.filter((b) => b.verified).map((b) => b.line ?? 0);
  for (const [i, b] of got.entries()) {
    const line = sent[i]?.line;
    if (b.id && line) s.ids[b.id] = { file, line };
  }
}
/** Breakpoints on their way to a debugger: a step waits for them. */
let telling: Promise<unknown> = Promise.resolve();
const tell = (file: string) => {
  telling = Promise.all([telling, tellNow(file)]);
  return telling;
};
async function tellNow(file: string) {
  await Promise.all(living().map((s) => tellOne(s.id, file)));
}
async function tellOne(session: string, file: string, beside?: "added") {
  try {
    const sent = linesOf(file);
    const r = await call<{ breakpoints: Told[] }>("debug.breakpoints", {
      session,
      path: file,
      breakpoints: sent,
      beside,
    });
    edit(session, (x) => took(x, file, sent, r.breakpoints));
  } catch {
    // The session is ending, or the file belongs to another application.
  }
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
  /** How long the port may take to answer. */
  timeout?: number;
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
  breakpoints: { path: string; breakpoints: Told[] }[];
}

/** Ports that are being attached to right now. */
const attaching = new Set<number>();

/** Shows sessions that somebody else began: an agent with the debugger's tools. */
export async function adopt(runs: { run: string; name: string; debug_port?: number | null }[]) {
  const r = await call<{ sessions: (Attached & { port: number; state: string })[] }>(
    "debug.sessions",
    {},
  );
  for (const d of r.sessions) {
    if (d.state !== "attached" || sessions[d.session] || attaching.has(d.port)) continue;
    const run = runs.find((x) => x.debug_port === d.port);
    if (!run) continue;
    enter(d, { name: run.name, root: d.root, port: d.port, run: run.run });
    // The breakpoints of the person count there too, beside those it has.
    for (const f of Object.keys(breakpoints).filter((f) => linesOf(f).length))
      void tellOne(d.session, f, "added");
  }
}

export async function attach(a: Attach): Promise<string> {
  attaching.add(a.port);
  try {
    return await attachTo(a);
  } finally {
    attaching.delete(a.port);
  }
}

function enter(r: Pick<Attached, "session" | "language">, a: Attach) {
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
    fields: [],
    stops: 0,
    output: [],
    since: Date.now(),
    held: {},
    ids: {},
  });
  setShown(r.session);
  openView("debugger", { singleton: true, where: "bottom" });
  void listen(r.session);
}

async function attachTo(a: Attach): Promise<string> {
  const files = Object.keys(breakpoints).filter((f) => linesOf(f).length);
  const sent = files.map((path) => ({ path, breakpoints: linesOf(path) }));
  const e = exceptions();
  const r = await call<Attached>(
    "debug.attach",
    {
      root: a.root,
      port: a.port,
      timeout_ms: a.timeout,
      breakpoints: sent,
      // With names of classes they are told just after, in one request.
      exceptions: muted() || e.classes.length ? [] : filtersOf(e),
    },
    180_000,
  );
  enter(r, a);
  edit(r.session, (s) => {
    for (const [i, f] of r.breakpoints.entries())
      took(s, sent[i]?.path ?? f.path, sent[i]?.breakpoints ?? [], f.breakpoints);
  });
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
    hitBreakpointIds?: number[];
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
    if (/^Connected to the target VM/.test(e.body.output)) return;
    const text = e.body.output;
    edit(id, (s) => {
      s.output.push({ text, kind: e.body.category ?? "console" });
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

const RESTS_MS = 250;
const rests = new Map<string, ReturnType<typeof setTimeout>>();
/**
 * It goes on. A step stops again in a moment: until then everything stays as
 * it is, so that nothing flickers.
 */
const goes = (id: string) => {
  if (sessions[id]?.state !== "stopped" || sessions[id]?.going) return;
  edit(id, (s) => {
    s.going = true;
  });
  rests.set(
    id,
    setTimeout(() => {
      edit(id, (s) => {
        s.state = "running";
        s.going = false;
        empty(s);
      });
      setStopTick((n) => n + 1);
    }, RESTS_MS),
  );
};
const stays = (id: string) => {
  clearTimeout(rests.get(id));
  rests.delete(id);
};
function empty(s: Session) {
  s.thread = undefined;
  s.reason = undefined;
  s.thrown = undefined;
  s.frames = [];
  s.variables = [];
  s.fields = [];
  s.scopes = [];
  s.frame = 0;
}

function end(id: string) {
  void call("debug.disconnect", { session: id }).catch(() => undefined);
  stays(id);
  seen.delete(id);
  edit(id, (s) => {
    s.state = "ended";
    s.going = false;
    empty(s);
  });
  setStopTick((n) => n + 1);
  if (!living().length) reached.clear();
  // One that goes on is shown; the ended one stays to be read until then.
  const next = living()[0];
  if (shown() === id && next) setShown(next.id);
}

/** The Kotlin debugger stops at every exception: the others go on by themselves. */
export function meant(classes: string[], thrown: string): boolean {
  const name = thrown.split(/[:\s]/)[0] ?? "";
  return !classes.length || classes.some((c) => c === name || c === name.replace(/^.*[.$]/, ""));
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
      thrown = (x?.description || x?.exceptionId || e.body.text)?.replace(/^"(.*)"$/s, "$1");
    }
    if (
      e.body.reason === "exception" &&
      sessions[id]?.language !== "java" &&
      thrown &&
      !meant(exceptions().classes, thrown)
    ) {
      await call("debug.continue", { session: id, thread: st.thread });
      return;
    }
    stays(id);
    // The first frame of the person's own code is where they want to look.
    const own = st.frames.findIndex((f) => relative(f.path ?? null));
    const at = e.body.reason === "exception" ? Math.max(0, own) : 0;
    edit(id, (s) => {
      s.state = "stopped";
      s.going = false;
      s.stops++;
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
    const told = e.body.hitBreakpointIds?.map((n) => sessions[id]?.ids[n]).find(Boolean);
    const place = told ?? (f?.path ? { file: f.path, line: f.line } : null);
    if (place) {
      const list = breakpoints[place.file] ?? [];
      const hit = list.find((b) => b.line === place.line);
      if (hit?.id && !reached.has(hit.id)) {
        const { id: name } = hit;
        reached.add(name);
        for (const [file, list] of Object.entries(breakpoints))
          if (list.some((b) => b.after === name)) void tell(file);
      }
      if (hit?.once)
        setFileBreakpoints(
          place.file,
          list.filter((b) => b !== hit),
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
  const place = placeOf(id);
  const same = () => {
    const now = sessions[id];
    return now?.frames[now.frame]?.id === f.id;
  };
  const show = (list: Variable[]) => {
    if (!same()) return;
    setSessions(id, "scopes", reconcile(scopes, { key: "name" }));
    setSessions(id, "variables", reconcile(list, { key: "name" }));
    setStopTick((n) => n + 1);
  };
  if (!first) return show([]);
  await readChildren(id, first.reference, place, show);
  const own = sessions[id]?.variables.find((v) => v.name === "this");
  if (own?.reference && same())
    await readChildren(id, own.reference, `${place}/this`, (list) => {
      if (!same()) return;
      setSessions(id, "fields", list);
      setStopTick((n) => n + 1);
    }).catch(() => undefined);
}

/** What the compiler added to a line returned something: nobody asked for that. */
const BOXES = /^(?:Integer|Long|Double|Float|Boolean|Short|Byte|Character)\.\w+\(/;
const FULL_WITHIN_MS = 120;
/**
 * What is inside a value. Java works out the words of an object only when
 * asked: the names are shown at once and the words when they are there.
 */
export async function readChildren(
  id: string,
  reference: number,
  place: string,
  show: (list: Variable[]) => void,
  start?: number,
) {
  const list = (await children(id, reference, start)).filter((v) => !BOXES.test(v.name));
  const lazy = (v: Variable) => !!v.hint?.lazy && v.reference > 0;
  const full = Promise.all(
    list.map(async (v) => {
      if (!lazy(v)) return v;
      const [own] = await children(id, v.reference).catch(() => []);
      return own ? { ...v, ...own, name: v.name, expression: v.expression } : v;
    }),
  );
  const done = () =>
    full.then((l) => l.map((v) => said(v, mark(id, `${place}/${v.name}`, v.value))));
  if (!list.some(lazy)) return show(await done());
  const soon = await Promise.race([done(), pause(FULL_WITHIN_MS)]);
  if (Array.isArray(soon)) return show(soon);
  show(list);
  show(await done());
}
const said = (v: Variable, changed: boolean): Variable => ({ ...v, changed });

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
  await telling;
  // Keys can come faster than it stops: each waits for the one before.
  while (session()?.going) await pause(10);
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
/** The Kotlin debugger gives what is wrong as if it were the value. */
const PLAIN =
  /^(?:-?\d[\d_.]*(?:[eE][+-]?\d+)?[LlFfDdUu]*|-?Infinity|NaN|true|false|null|'[\s\S]*'|"[\s\S]*"|)$/;
export async function evaluate(expression: string, context = "repl"): Promise<Value> {
  const s = session();
  const f = frameHere();
  if (!s || !f) return Promise.reject(new Error("nothing is stopped"));
  const v = await call<Value>(
    "debug.evaluate",
    { session: s.id, expression, frame: f.id, context },
    60_000,
  );
  if (s.language === "java" || v.reference || v.type) return v;
  if (v.result === "undefined") return { ...v, result: "Unit" };
  if (!PLAIN.test(v.result)) throw new Error(v.result);
  return v;
}
/** Asked for by the person: it may have changed something, so values are read again. */
export async function evaluated(expression: string): Promise<Value> {
  const { id } = session() ?? {};
  const v = await evaluate(expression);
  if (id && !harmless(expression)) await readValues(id);
  return v;
}
/** Reads only: names, fields, places in a list. Nothing is called or changed. */
export const harmless = (text: string) => /^[\w$.?![\]\s]+$/.test(text) && !/\bnew\b/.test(text);

/** A name of the frame that is shown, with what it is in: that can be set. */
export function nameHere(name: string): { v: Variable; parent: number } | null {
  const s = session();
  if (s?.state !== "stopped") return null;
  const short = name.replace(/^this\./, "");
  const own = short === name ? s.variables.find((v) => v.name === name) : undefined;
  if (own) return { v: own, parent: s.scopes[0]?.reference ?? 0 };
  const field = s.fields.find((v) => v.name === short);
  const parent = s.variables.find((v) => v.name === "this")?.reference;
  return field && parent ? { v: field, parent } : null;
}

/** Why an expression has no value, without what is said each time. */
export const whyNot = (e: unknown) =>
  message(e)
    .replace(/^evaluate: /, "")
    .replace(/^Cannot evaluate because of compilation error\(s\): /, "");

/** Works something out in the console: what was asked and what came of it. */
export async function ask(expression: string) {
  const { id } = session() ?? {};
  if (!id) return;
  const say = (text: string, kind: string) =>
    edit(id, (s) => {
      s.output.push({ text, kind });
    });
  say(expression, "asked");
  try {
    say((await evaluated(expression)).result, "answer");
  } catch (e) {
    say(whyNot(e), "stderr");
  }
}

interface Item {
  label: string;
  text?: string;
  type?: string;
  start?: number;
}
export interface Suggestion {
  label: string;
  /** Put in place of the word that is being typed. */
  text: string;
  icon: "method" | "variable" | "field" | "class";
}
const SUGGESTED = 40;
/** What can follow at the end of an expression, where the program stands. */
export async function suggest(typed: string): Promise<Suggestion[]> {
  const s = session();
  const f = frameHere();
  const word = /[\w$]*$/.exec(typed)?.[0] ?? "";
  const dotted = typed.slice(0, typed.length - word.length).endsWith(".");
  if (s?.state !== "stopped" || !f || (!word && !dotted)) return [];
  const got = await call<{ targets?: Item[] }>("debug.request", {
    session: s.id,
    request: "completions",
    arguments: { frameId: f.id, text: typed, column: typed.length + 1, line: 1 },
  }).catch(() => null);
  const low = word.toLowerCase();
  const fits = (n: string) => n.toLowerCase().startsWith(low) && n !== word;
  const own = dotted
    ? []
    : [...s.variables, ...s.fields].map(
        (v): Suggestion => ({ label: v.name, text: v.name, icon: "variable" }),
      );
  const asked = (got?.targets ?? []).map((t): Suggestion => {
    const text = (t.text ?? t.label).replace(/^.*\.(?=[\w$]+(?:\(|$))/, "");
    const icon = /method|function|constructor/.test(t.type ?? "")
      ? "method"
      : /field|property/.test(t.type ?? "")
        ? "field"
        : /class|interface|enum|module/.test(t.type ?? "")
          ? "class"
          : "variable";
    return { label: t.label, text, icon };
  });
  // A class is meant when it is typed as one.
  const lower = /^[a-z]/.test(word);
  const names = new Set(own.map((x) => x.label));
  return [...own, ...asked.filter((x) => !(lower && x.icon === "class") && !names.has(x.text))]
    .filter((x, i, l) => fits(x.text) && l.findIndex((y) => y.label === x.label) === i)
    .slice(0, SUGGESTED);
}

/** A text as the language writes it, to be changed. */
export const written = (v: { value: string; type?: string | null }) =>
  sayValue(v).kind === "string" && v.value.startsWith('"')
    ? JSON.stringify(v.value.slice(1, -1)).replace(
        /\$/g,
        session()?.language === "java" ? "$" : "\\$",
      )
    : v.value;

/**
 * Gives a value. A plain one goes to its place; a text or an expression is
 * evaluated as the program would, so `new Order()` works too.
 */
export async function setValue(v: Variable, parent: number, value: string) {
  const s = session();
  if (!s) return;
  const place = v.expression || (parent ? "" : v.name);
  const put = () =>
    call("debug.request", {
      session: s.id,
      request: "setVariable",
      arguments: { variablesReference: parent, name: v.name, value },
    });
  const give = () => evaluate(`${place} = ${value}`);
  if (!place) await put();
  else if (!parent) await give();
  else {
    const [first, second] = /^(?:-?[\d.]+[LlFfDd]?|true|false|null)$/.test(value)
      ? [put, give]
      : [give, put];
    try {
      await first();
    } catch (e) {
      await second().catch(() => {
        throw new Error(whyNot(e));
      });
    }
  }
  await readValues(s.id);
}

/** What is inside a value, all of it, each with its words. */
const insideOf = async (id: string, reference: number): Promise<Variable[]> =>
  Promise.all(
    (await children(id, reference))
      .filter((v) => !BOXES.test(v.name))
      .map(async (v) => {
        if (!v.hint?.lazy || !v.reference) return v;
        const [own] = await children(id, v.reference).catch(() => []);
        return own ? { ...v, ...own, name: v.name, type: own.type || v.type } : v;
      }),
  );
/** A value as JSON, and how much of it had to be left out. */
export async function asJson(v: Variable): Promise<{ text: string; left: number }> {
  const { id } = session() ?? {};
  if (!id) throw new Error("nothing is stopped");
  const [{ toJson }, { pretty }] = await Promise.all([
    import("./debugJson"),
    import("../core/httpText"),
  ]);
  const r = await toJson(v, (x) => insideOf(id, x.reference));
  return { ...r, text: pretty(r.text) };
}

/** Stops when a field is written, or read too. It lives as long as the session. */
export async function watchField(reference: number, name: string, read = false) {
  const s = session();
  if (!s) return;
  if (s.language !== "java") {
    notify({
      kind: "info",
      text: `Kotlin's debugger cannot watch ${name} yet. A breakpoint where it is set does the same.`,
    });
    return;
  }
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
    const all = [
      ...(fields.get(s.id) ?? []),
      { dataId: info.dataId, accessType: read ? "readWrite" : "write" },
    ];
    fields.set(s.id, all);
    await call("debug.request", {
      session: s.id,
      request: "setDataBreakpoints",
      arguments: { breakpoints: all },
    });
    notify({
      kind: "success",
      text: `Stops when ${name} is ${read ? "read or written" : "written"}, until this session ends.`,
    });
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
