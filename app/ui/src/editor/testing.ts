/** Running and debugging tests: one run at a time in a repository, results as they come. */
import { createEffect, createRoot, createSignal, on } from "solid-js";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import {
  message,
  type Pick,
  type Profile,
  refreshRuns,
  rememberTests,
  repoName,
  setTestRun,
  type TestResult,
  type TestRun,
  testRun,
} from "../core/running";
import type { OutLine } from "../kit/Output";
import { showBuild } from "./buildErrors";
import { savedAt } from "./state";

/** How each test ended last, by `class#method`, for the marks beside the code. */
export const [verdicts, setVerdicts] = createSignal<ReadonlyMap<string, TestResult["outcome"]>>(
  new Map(),
);
/** What a result counts for: its method, its class, and the classes around a nested one. */
const keysOf = (r: TestResult) => {
  const parts = r.class.split("$");
  return [`${r.class}#${r.method}`, ...parts.map((_, i) => parts.slice(0, i + 1).join("$"))];
};
/** The worst result wins, for a method that ran several times and for its class. */
export function verdictsOf(
  results: TestResult[],
  before: ReadonlyMap<string, TestResult["outcome"]> = new Map(),
): Map<string, TestResult["outcome"]> {
  const rank = { skipped: 0, passed: 1, error: 2, failed: 3 } as const;
  const now = new Map<string, TestResult["outcome"]>();
  for (const r of results)
    for (const key of keysOf(r)) {
      const was = now.get(key);
      if (!was || rank[r.outcome] > rank[was]) now.set(key, r.outcome);
    }
  return new Map([...before, ...now]);
}

/** What the code shows beside a test: how long it took, or what it said. */
export interface Said {
  ms: number;
  message?: string;
  /** Where in its own class it failed. */
  file?: string;
  line?: number;
  passed: number;
  failed: number;
}
export const [lastSaid, setLastSaid] = createSignal<ReadonlyMap<string, Said>>(new Map());
export function saidOf(
  results: TestResult[],
  before: ReadonlyMap<string, Said> = new Map(),
): Map<string, Said> {
  const now = new Map<string, Said>();
  for (const r of results)
    for (const key of keysOf(r)) {
      const s = now.get(key) ?? { ms: 0, passed: 0, failed: 0 };
      s.ms += r.time_ms;
      if (r.outcome === "passed") s.passed++;
      if (failed(r)) {
        s.failed++;
        s.message ??= (r.message ?? r.exception ?? "Failed").trim();
        s.file ??= r.location?.file_name;
        s.line ??= r.location?.line;
      }
      now.set(key, s);
    }
  return new Map([...before, ...now]);
}

/** Every line the shown run printed so far. */
export const [testOutput, setTestOutput] = createSignal<OutLine[]>([]);
/** The result to show, by its key in the Tests window. */
export const [shownTest, setShownTest] = createSignal("");

/** Whether a test, or a class of them, is in the run that goes on now. */
export function isRunning(root: string, cls: string, method?: string): boolean {
  const t = testRun();
  if (t?.state !== "running" || t.root !== root) return false;
  return (
    !t.tests.length ||
    t.tests.some(
      (p) => !p.class || (p.class === cls && (!p.method || !method || p.method === method)),
    )
  );
}

export const failed = (r: TestResult) => r.outcome === "failed" || r.outcome === "error";

/** `cover`: see which lines they run. */
type Way = boolean | "cover";
interface Last {
  root: string;
  tests: Pick[];
  cover: boolean;
  options?: Partial<Profile>;
}
let last: Last | null = null;

/** Settings for all tests of a repository: the setting without a class. */
async function common(root: string): Promise<Partial<Profile> | undefined> {
  const { configsOf, profileOf } = await import("../core/running");
  await refreshRuns().catch(() => undefined);
  const c = configsOf(root).find((x) => x.kind === "tests" && !x.main && !x.module);
  return c ? profileOf(c).catch(() => undefined) : undefined;
}

export async function runTests(
  root: string,
  tests: Pick[],
  way: Way = false,
  options?: Partial<Profile>,
): Promise<void> {
  const debug = way === true;
  const cover = way === "cover";
  if (!options) rememberTests(root, tests);
  const o = options ?? (await common(root));
  last = { root, tests, options: o, cover };
  const picks = tests.filter((t) => t.module || t.class);
  openView("tests", { singleton: true, where: "bottom" });
  try {
    const now = testRun();
    if (now?.state === "running" && now.root === root) {
      await call("test.stop", { id: now.id });
      await call("test.status", { id: now.id, wait_ms: 20_000 }, 30_000);
    }
    const started = await call<TestRun>(
      "test.run",
      {
        path: root,
        tests: picks,
        debug,
        coverage: cover,
        cover: cover ? (o?.cover ?? []) : [],
        vm_args: o?.vm_args ?? [],
        env: o?.env ?? {},
      },
      60_000,
    );
    setTestOutput([]);
    setShownTest("");
    setTestRun(started);
    if (debug && started.debug_port) {
      const { attachWhenReady } = await import("./debug");
      void attachWhenReady({
        name: tests[0]?.method ?? tests[0]?.class?.split(".").pop() ?? "tests",
        root,
        port: started.debug_port,
        test: started.id,
      }).catch((e) =>
        notify({ kind: "error", text: `The debugger could not attach: ${message(e)}` }),
      );
    }
    await follow(started.id);
    const t = testRun();
    if (cover && t?.id === started.id && t.coverage === "ready")
      await (await import("./coverage")).covered(root, t.state === "passed");
  } catch (e) {
    notify({ kind: "error", text: `The tests of ${repoName(root)} did not run: ${message(e)}` });
  }
}

async function follow(id: number) {
  let after = 0;
  for (;;) {
    const r = await call<TestRun>("test.status", { id, wait_ms: 350, after }, 20_000);
    if (testRun()?.id !== id) return;
    const from = r.output_from ?? 0;
    if (r.output?.length || from < after) {
      const more = (r.output ?? []).map((text, i) => ({ n: from + i, text }));
      setTestOutput((l) => [...l.filter((x) => x.n < from), ...more]);
      after = from + more.length;
    }
    setTestRun(r);
    if (r.results?.length) {
      setLastSaid((s) => saidOf(r.results ?? [], s));
      setVerdicts((v) => verdictsOf(r.results ?? [], v));
    }
    if (r.state === "running") continue;
    if (r.state === "build_failed") showBuild(testOutput().map((l) => l.text));
    else if (r.state === "passed" || r.state === "failed") showBuild([]);
    return;
  }
}

export const rerun = (debug = false) => again(debug || (last?.cover ?? false));
/** The last tests once more, now with coverage. */
export const rerunCovered = () => again("cover");
function again(way: Way) {
  if (!last) return;
  if (way !== "cover") return void runTests(last.root, last.tests, way, last.options);
  const { root, tests, options } = last;
  // It may have to ask for the tool first.
  void import("./coverage").then((c) => c.runCovered(root, tests, options));
}

export function rerunFailed(debug = false) {
  const t = testRun();
  if (!t) return;
  const seen = new Set<string>();
  const tests: Pick[] = [];
  for (const r of (t.results ?? []).filter(failed)) {
    const { method } = r;
    const key = `${r.class}#${method}`;
    if (seen.has(key)) continue;
    seen.add(key);
    // A name made for people cannot be looked up: the whole class runs then.
    tests.push({ class: r.class, method: /^[\w$ -]+$/.test(method) ? method : null });
  }
  if (tests.length) void runTests(t.root, tests, debug, last?.options);
}

export async function stopTests() {
  const t = testRun();
  if (t?.state === "running") await call("test.stop", { id: t.id }).catch(() => undefined);
}

/** The last tests again after each save, until it is switched off. */
export const [onSave, setOnSave] = createSignal(false);
createRoot(() => {
  let wait = 0;
  createEffect(
    on(
      savedAt,
      () => {
        if (!onSave() || !last) return;
        clearTimeout(wait);
        // Several files saved at once start them once.
        wait = window.setTimeout(() => onSave() && rerun(), 400);
      },
      { defer: true },
    ),
  );
});
