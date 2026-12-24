/** What a recording says, and the ways of looking at it. */
import { createSignal } from "solid-js";
import { notify } from "./notify";
import { call } from "./rpc";
import { message } from "./running";

/** What the JDK is asked now, in words; one thing at a time. */
export const [busy, setBusy] = createSignal("");
export async function ask<T>(what: string, f: () => Promise<T>): Promise<T | null> {
  if (busy()) return null;
  setBusy(what);
  try {
    return await f();
  } catch (e) {
    notify({ kind: "error", text: message(e) });
    return null;
  } finally {
    setBusy("");
  }
}

export interface Spot {
  class: string;
  method: string;
  line: number;
  source?: string;
}
export interface Hot extends Spot {
  own: number;
  total: number;
}
export interface Call extends Hot {
  calls: Call[];
}
export interface Wait {
  kind: "network" | "file" | "lock" | "queue" | "sleep";
  what: string;
  count: number;
  ms: number;
  longest_ms: number;
  by?: Hot | null;
  through?: string | null;
}
export interface HotLine {
  line: number;
  samples: number;
  wait_ms: number;
}
export interface Facts {
  seconds: number;
  cpu?: number | null;
  cpu_most?: number | null;
  collections: number;
  pauses_ms: number;
  longest_pause_ms: number;
  heap_most: number;
  exceptions: number;
}
export interface Profile {
  samples: number;
  facts: Facts;
  hot: Hot[];
  calls: Call[];
  waits: Wait[];
  lines: Record<string, HotLine[]>;
  allocated: { class: string; bytes: number; by?: Hot | null }[];
  threads: Record<string, number>;
}
export interface Thread {
  name: string;
  state: string;
  daemon: boolean;
  cpu_ms: number;
  frames: (Spot & { file: string })[];
  blocked_by?: string | null;
}
export interface Kept {
  file: string;
  name: string;
  at_ms: number;
  bytes: number;
  heap: boolean;
}

// ------------------------------------------------------------ what is shown

/** The recording that is looked at; it outlives the window. */
export interface Shown {
  name: string;
  file: string;
  root: string;
  profile: Profile;
  /** Only this thread or pool; empty for all. */
  thread: string;
}
export const [shown, setShown] = createSignal<Shown | null>(null);
/** Whether its numbers stand in the code, too. */
export const [inCode, setInCode] = createSignal(true);

export async function openKept(
  k: { file: string; name: string },
  root: string,
  thread = "",
): Promise<Shown> {
  const { profile } = await call<{ profile: Profile }>(
    "run.record.open",
    { file: k.file, root, ...(thread ? { thread } : {}) },
    300_000,
  );
  const s = { name: k.name, file: k.file, root, profile, thread };
  setShown(s);
  return s;
}

// --------------------------------------------------------------------- names

/** Names the compilers make, as the person wrote them. */
export function nameOf(s: Pick<Spot, "class" | "method" | "source">): {
  at: string;
  method: string;
} {
  let name = s.class.split(".").pop() ?? s.class;
  // `Loop$$Lambda/0x…` and what Spring puts around a bean.
  const made = name.search(/\$\$(SpringCGLIB|Lambda|FastClass|Enhancer)/);
  const around = made > 0 && !name.startsWith("Lambda", made + 2);
  if (made > 0) name = name.slice(0, made);
  let method = s.method;
  let extra = around ? "proxy" : "";
  // Java: `lambda$price$3`; Kotlin: `price$lambda$3`, `price$1.invoke`.
  const java = /^lambda\$(.+?)\$\d+$/.exec(method);
  const kotlin = /^(.+?)\$lambda(?:[$-]\d+)*$/.exec(method);
  const lambda = java ?? kotlin;
  if (lambda) {
    method = lambda[1] as string;
    extra = "lambda";
  } else if (method.endsWith("$default")) {
    method = method.slice(0, -8);
  } else if (method.endsWith("$suspendImpl")) {
    method = method.slice(0, -12);
  } else if (method.startsWith("access$")) {
    method = method.slice(7);
  }
  const parts = name.split("$").filter(Boolean);
  const isKotlinBody = /^(invoke|invokeSuspend|emit|run|call|apply)$/.test(method);
  if (isKotlinBody && parts.length > 2 && /^\d+$/.test(parts.at(-1) ?? "")) {
    // `Orders$load$2.invokeSuspend` is the body of a block in `Orders.load`.
    parts.pop();
    extra = method === "invokeSuspend" ? "coroutine" : "lambda";
    method = parts.pop() ?? method;
  }
  let at = parts.join(".");
  if (method === "<init>") {
    method = `new ${parts.at(-1) ?? at}`;
    at = parts.slice(0, -1).join(".");
  } else if (method === "<clinit>") method = "static start";
  // Functions of a Kotlin file.
  if (s.source?.endsWith(".kt") && /Kt$/.test(at)) at = `${at.slice(0, -2)}.kt`;
  return { at, method: extra ? `${method} (${extra})` : method };
}
export const sayName = (s: Spot) => {
  const n = nameOf(s);
  return n.at ? `${n.at}.${n.method}` : n.method;
};

const SYNC: [RegExp, string][] = [
  [/ConditionObject$/, "a queue or a condition"],
  [/(CompletableFuture|FutureTask|ForkJoinTask)/, "the result of other work"],
  [/BlockingCoroutine/, "coroutines (runBlocking)"],
  [/ReentrantReadWriteLock/, "a read-write lock"],
  [/ReentrantLock/, "a lock"],
  [/Semaphore/, "a semaphore"],
  [/CountDownLatch/, "a countdown"],
];
/** What a thread stood still for, in words. */
export function sayWait(w: Wait): string {
  const short = w.what.split(".").pop() ?? w.what;
  if (w.kind === "sleep") return "asleep on purpose";
  if (w.kind === "lock") return `lock on ${short}`;
  if (w.kind === "queue") return SYNC.find(([r]) => r.test(w.what))?.[1] ?? short;
  if (w.kind === "network") return `answer from ${w.what || "an address not known"}`;
  return w.what || "a file not known";
}
export function sayMs(ms: number): string {
  if (ms >= 60_000) return `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`;
  if (ms >= 1000) return `${(ms / 1000).toFixed(ms >= 10_000 ? 0 : 1)} s`;
  return `${ms >= 10 || ms === 0 ? Math.round(ms) : ms.toFixed(1)} ms`;
}
/** The recording in one line. */
export function sayFacts(f: Facts, size: (n: number) => string): string {
  const out = [sayMs(f.seconds * 1000)];
  if (f.cpu != null)
    out.push(`processor ${Math.round(f.cpu)}%, at most ${Math.round(f.cpu_most ?? f.cpu)}%`);
  if (f.collections)
    out.push(
      `${f.collections} garbage ${f.collections === 1 ? "collection" : "collections"}, still for ${sayMs(f.pauses_ms)}, longest ${sayMs(f.longest_pause_ms)}`,
    );
  if (f.heap_most) out.push(`heap up to ${size(f.heap_most)}`);
  if (f.exceptions)
    out.push(`${f.exceptions} ${f.exceptions === 1 ? "exception" : "exceptions"} thrown`);
  return out.join(" · ");
}

// ----------------------------------------------------------------- the calls

const id = (c: Spot) => `${c.class}.${c.method}`;

function merge(calls: Call[]): Call[] {
  const by = new Map<string, Call>();
  for (const c of calls) {
    const was = by.get(id(c));
    if (!was) by.set(id(c), c);
    else
      by.set(id(c), {
        ...was,
        own: was.own + c.own,
        total: was.total + c.total,
        calls: merge([...was.calls, ...c.calls]),
      });
  }
  return [...by.values()].sort((a, b) => b.total - a.total);
}

/**
 * The tree without the frameworks between one's own methods. What one's own
 * method calls in a library stays, as one step and without what is below it.
 */
export function ownCalls(calls: Call[], under = false): Call[] {
  const out: Call[] = [];
  for (const c of calls) {
    if (c.source) {
      out.push({ ...c, calls: ownCalls(c.calls, true) });
      continue;
    }
    const own = ownCalls(c.calls);
    out.push(...own);
    const rest = c.total - own.reduce((n, o) => n + o.total, 0);
    if (under && rest > 0) out.push({ ...c, total: rest, own: rest, calls: [] });
  }
  return merge(out);
}

/** Who calls a method, and what it calls, over all places it is in. */
export function around(calls: Call[], of: Spot): { callers: Call[]; callees: Call[] } {
  const callers: Call[] = [];
  const callees: Call[] = [];
  const walk = (list: Call[], by: Call | null) => {
    for (const c of list) {
      if (id(c) === id(of)) {
        // One that calls itself: neither is worth a row.
        if (by && id(by) !== id(of)) callers.push({ ...by, own: 0, total: c.total, calls: [] });
        callees.push(...c.calls.filter((x) => id(x) !== id(of)).map((x) => ({ ...x, calls: [] })));
      }
      walk(c.calls, c);
    }
  };
  walk(calls, null);
  return { callers: merge(callers), callees: merge(callees) };
}

export interface CallRow {
  key: string;
  depth: number;
  call: Call;
  open: boolean;
}
/** The tree as rows; `flipped` are the ones the person opened or closed. */
export function callRows(calls: Call[], all: number, flipped: ReadonlySet<string>): CallRow[] {
  const out: CallRow[] = [];
  const walk = (list: Call[], depth: number, at: string) => {
    for (const c of list) {
      const key = `${at}/${id(c)}`;
      // The way to where the time goes is open at the start.
      const wide = c.total >= all * 0.2 && c.calls.length > 0;
      const isOpen = flipped.has(key) ? !wide : wide;
      out.push({ key, depth, call: c, open: isOpen });
      if (isOpen) walk(c.calls, depth + 1, key);
    }
  };
  walk(calls, 0, "");
  return out;
}

export interface Block {
  key: string;
  call: Call;
  depth: number;
  /** Parts of the whole width, 0 to 1. */
  from: number;
  wide: number;
  /** One of the callers of what fills the width now. */
  above: boolean;
}
/** The flame graph as blocks; `zoom` is the key of the block that fills the width. */
export function flame(calls: Call[], zoom: string, least = 0.0015): Block[] {
  const out: Block[] = [];
  const path: { c: Call; key: string }[] = [];
  let list = calls;
  let base = "";
  while (zoom && base !== zoom) {
    const next = list
      .map((c) => ({ c, key: `${base}/${id(c)}` }))
      .find((x) => zoom === x.key || zoom.startsWith(`${x.key}/`));
    if (!next) break;
    path.push(next);
    base = next.key;
    list = next.c.calls;
  }
  path.forEach((p, i) => {
    out.push({
      key: p.key,
      call: p.c,
      depth: i,
      from: 0,
      wide: 1,
      above: i < path.length - 1,
    });
  });
  const all = path.at(-1)?.c.total ?? calls.reduce((n, c) => n + c.total, 0);
  if (!all) return out;
  const walk = (xs: Call[], depth: number, at: string, from: number) => {
    let x = from;
    for (const c of xs) {
      const wide = c.total / all;
      const key = `${at}/${id(c)}`;
      if (wide >= least) {
        out.push({ key, call: c, depth, from: x, wide, above: false });
        walk(c.calls, depth + 1, key, x);
      }
      x += wide;
    }
  };
  walk(list, path.length, base, 0);
  return out;
}

// --------------------------------------------------------- threads and memory

export interface Group {
  key: string;
  /** `http-nio-exec`, or the one thread's own name. */
  name: string;
  threads: Thread[];
}
/** Threads of one pool that stand at the same place are one row. */
export function groupThreads(all: Thread[]): Group[] {
  const by = new Map<string, Group>();
  for (const t of all) {
    const pool = t.name.replace(/[-#_ ]*\d+$/, "") || t.name;
    const place = t.frames.map((f) => `${id(f)}:${f.line}`).join("|");
    // Who waits for a lock of whom is said of each.
    const key = t.blocked_by ? t.name : `${pool}/${t.state}/${place}`;
    const g = by.get(key);
    if (g) g.threads.push(t);
    else by.set(key, { key, name: pool, threads: [t] });
  }
  for (const g of by.values()) if (g.threads.length === 1) g.name = g.threads[0]?.name ?? g.name;
  return [...by.values()];
}
/** The threads as a text to send to someone. */
export const threadText = (all: Thread[]) =>
  all
    .map((t) =>
      [
        `"${t.name}" ${t.state}${t.blocked_by ? `, waits for a lock of "${t.blocked_by}"` : ""}`,
        ...t.frames.map(
          (f) => `    at ${f.class}.${f.method}(${f.file}${f.line ? `:${f.line}` : ""})`,
        ),
      ].join("\n"),
    )
    .join("\n\n");

export interface Heap {
  classes: { class: string; count: number; bytes: number }[];
  count: number;
  bytes: number;
}
export interface HeapRow {
  class: string;
  count: number;
  bytes: number;
  /** Since the count it is compared with. */
  more: number;
  moreCount: number;
}
export function compareHeaps(now: Heap, before: Heap | null): HeapRow[] {
  const was = new Map(before?.classes.map((c) => [c.class, c]));
  return now.classes.map((c) => {
    const w = was.get(c.class);
    return {
      ...c,
      more: before ? c.bytes - (w?.bytes ?? 0) : 0,
      moreCount: before ? c.count - (w?.count ?? 0) : 0,
    };
  });
}

/** Percent of the whole computer between two answers of `run.usage`. */
export interface Spent {
  at_ms: number;
  cpu_ms: number;
  rss_mb: number;
  cores: number;
}
export const load = (a: Spent, b: Spent) =>
  b.at_ms > a.at_ms && b.cpu_ms >= a.cpu_ms
    ? Math.min(100, ((b.cpu_ms - a.cpu_ms) / (b.at_ms - a.at_ms) / b.cores) * 100)
    : 0;

/** What stands behind a line of code. */
export function lineNote(l: HotLine, samples: number): string {
  const part = samples ? l.samples / samples : 0;
  const out: string[] = [];
  if (part >= 0.01) out.push(`${Math.round(part * 100)}%`);
  if (l.wait_ms >= 100) out.push(`waited ${sayMs(l.wait_ms)}`);
  return out.join(" · ");
}
