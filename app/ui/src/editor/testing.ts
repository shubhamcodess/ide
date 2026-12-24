/** Running and debugging tests: one run at a time in a repository, results as they come. */
import { createSignal } from "solid-js";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import {
  message,
  type Pick,
  type Profile,
  refreshRuns,
  repoName,
  setTestRun,
  type TestResult,
  type TestRun,
  testRun,
} from "../core/running";
import { showBuild } from "./buildErrors";

/** How each test ended last, by `class#method`, for the marks beside the code. */
export const [verdicts, setVerdicts] = createSignal<ReadonlyMap<string, TestResult["outcome"]>>(
  new Map(),
);
/** The worst result wins, for a method that ran several times and for its class. */
export function verdictsOf(
  results: TestResult[],
  before: ReadonlyMap<string, TestResult["outcome"]> = new Map(),
): Map<string, TestResult["outcome"]> {
  const rank = { skipped: 0, passed: 1, error: 2, failed: 3 } as const;
  const now = new Map<string, TestResult["outcome"]>();
  for (const r of results)
    for (const key of [r.class, `${r.class}#${r.method}`]) {
      const was = now.get(key);
      if (!was || rank[r.outcome] > rank[was]) now.set(key, r.outcome);
    }
  return new Map([...before, ...now]);
}

export const failed = (r: TestResult) => r.outcome === "failed" || r.outcome === "error";

interface Last {
  root: string;
  tests: Pick[];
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
  debug = false,
  options?: Partial<Profile>,
): Promise<void> {
  const o = options ?? (await common(root));
  last = { root, tests, options: o };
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
      { path: root, tests: picks, debug, vm_args: o?.vm_args ?? [], env: o?.env ?? {} },
      60_000,
    );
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
  } catch (e) {
    notify({ kind: "error", text: `The tests of ${repoName(root)} did not run: ${message(e)}` });
  }
}

async function follow(id: number) {
  for (;;) {
    const r = await call<TestRun>("test.status", { id, wait_ms: 900 }, 20_000);
    if (testRun()?.id !== id) return;
    setTestRun(r);
    if (r.results?.length) setVerdicts((v) => verdictsOf(r.results ?? [], v));
    if (r.state === "running") continue;
    if (r.state === "build_failed") showBuild(r.output ?? []);
    else if (r.state === "passed" || r.state === "failed") showBuild([]);
    return;
  }
}

export function rerun(debug = false) {
  if (last) void runTests(last.root, last.tests, debug, last.options);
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
