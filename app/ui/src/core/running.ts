/**
 * What can be run and what is running, by repository: the run settings kept by
 * the service, the processes started from them and the test runs. Read when a
 * window needs it and after each start or stop; never on a clock while nothing
 * runs.
 */
import { createSignal } from "solid-js";
import { openView } from "./layout";
import { notify } from "./notify";
import { call, subscribe } from "./rpc";

export interface PortSpec {
  name: string;
  property?: string | null;
  env?: string | null;
  fixed?: number | null;
  own?: boolean;
}
export type Kind = "main" | "spring_boot" | "kafka_streams" | "tests";
/** Everything a run setting holds (`run.profile.get`). */
export interface Profile {
  name: string;
  ws?: string | null;
  root: string;
  module?: string | null;
  kind: Kind;
  main?: string | null;
  method?: string | null;
  launch: "direct" | "build_tool";
  args: string[];
  vm_args: string[];
  env: Record<string, string>;
  props: Record<string, string>;
  secret_env: Record<string, string>;
  secret_props: Record<string, string>;
  heap_mb?: number | null;
  dev_profile: boolean;
  framework_tuning: boolean;
  runtime?: string | null;
  ports: PortSpec[];
  depends_on: string[];
  compile: boolean;
  cwd?: string | null;
  group?: string | null;
  [other: string]: unknown;
}
export interface Config {
  run: string;
  ws: string;
  name: string;
  root: string;
  kind: Kind;
  main?: string | null;
  method?: string | null;
  module?: string | null;
  group?: string | null;
}
export interface Running {
  run: string;
  name: string;
  status: string;
  pid?: number | null;
  uptime_ms?: number | null;
  ports: Record<string, number>;
  debug_port?: number | null;
  rss_mb?: number | null;
  cpu?: number | null;
  java?: string;
  command?: string[];
}
export interface Counts {
  total: number;
  passed: number;
  failed: number;
  errors: number;
  skipped: number;
}
export interface Pick {
  module?: string | null;
  class?: string | null;
  method?: string | null;
}
export interface TestResult {
  class: string;
  /** The method, without what a report adds. */
  method: string;
  name: string;
  outcome: "passed" | "failed" | "error" | "skipped";
  time_ms: number;
  message?: string;
  exception?: string;
  trace?: string;
  /** What the test itself wrote, when its report keeps it. */
  output?: string;
  location?: { file_name: string; line: number };
}
export interface TestRun {
  id: number;
  root: string;
  tests: Pick[];
  state: string;
  /** With coverage: `running`, then `ready` or `missing`. */
  coverage?: string;
  elapsed_ms?: number | null;
  counts: Counts;
  results?: TestResult[];
  output?: string[];
  output_from?: number;
  problems?: string[];
  notes?: string[];
  debug_port?: number | null;
}

export const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const alive = (r: { status: string } | undefined) =>
  !!r && ["starting", "running", "stopping", "freezing"].includes(r.status);
export const repoName = (root: string) => root.split(/[\\/]/).filter(Boolean).pop() ?? root;

export const [configs, setConfigs] = createSignal<Config[]>([]);
export const [runs, setRuns] = createSignal<Running[]>([]);
/** The test run shown last, and how it stands. */
export const [testRun, setTestRun] = createSignal<TestRun | null>(null);
/** The one the Run window shows. */
export const [shownRun, setShownRun] = createSignal("");
/** Repository of the file being worked on, for the top bar. */
export const [repoHere, setRepoHere] = createSignal<{ root: string; build: boolean } | null>(null);
/** Runs being compiled or stopped: what the person sees before a process exists. */
export const [preparing, setPreparing] = createSignal<Record<string, string>>({});

const PICKED = "run.picked";
const readPicked = (): Record<string, string> => {
  try {
    return JSON.parse(localStorage.getItem(PICKED) ?? "{}");
  } catch {
    return {};
  }
};
const [picked, setPicked] = createSignal(readPicked());

export const configsOf = (root: string) => configs().filter((c) => c.root === root);
export const runningOf = (c: Config | undefined) => runs().find((r) => r.run === c?.run);
/** The setting the top bar starts for a repository: the one used last, else the first. */
export function pickedFor(root: string): Config | undefined {
  const all = configsOf(root);
  return all.find((c) => c.run === picked()[root]) ?? all.find((c) => c.kind !== "tests") ?? all[0];
}
export function pick(c: Config) {
  const next = { ...picked(), [c.root]: c.run };
  setPicked(next);
  localStorage.setItem(PICKED, JSON.stringify(next));
}

let hearing = false;
export async function refreshRuns() {
  if (!hearing) {
    hearing = true;
    void subscribe(["run."], () => void refreshRuns()).catch(() => {
      hearing = false;
    });
  }
  const [p, r] = await Promise.all([
    call<{ profiles: Config[] }>("run.profile.list", {}),
    call<{ runs: Running[] }>("run.list", {}),
  ]);
  setConfigs(p.profiles);
  setRuns(r.runs);
}

export const profileOf = async (c: { run: string }) =>
  (await call<{ profile: Profile }>("run.profile.get", { run: c.run })).profile;

export interface Candidate {
  main: string;
  kind: Kind;
  module?: string | null;
  file: string;
  line: number;
  suggested_name: string;
}
export const candidates = async (root: string) =>
  (await call<{ candidates: Candidate[] }>("run.detect", { root }, 60_000)).candidates;

/** Letters, digits, dots, dashes; and no other setting may have the name. */
export function freeName(want: string, except = ""): string {
  const base =
    want
      .replace(/[^A-Za-z0-9._-]+/g, "-")
      .replace(/^[-.]+|[-.]+$/g, "")
      .slice(0, 58) || "run";
  const taken = new Set(configs().map((c) => c.name));
  taken.delete(except);
  let name = base;
  for (let n = 2; taken.has(name); n++) name = `${base}-${n}`;
  return name;
}

export function profileFor(root: string, c: Candidate): Profile {
  return {
    name: freeName(c.suggested_name || c.main.split(/[.$]/).pop() || "run"),
    root,
    module: c.module ?? null,
    kind: c.kind,
    main: c.main,
    launch: "direct",
    args: [],
    vm_args: [],
    env: {},
    props: {},
    secret_env: {},
    secret_props: {},
    dev_profile: true,
    framework_tuning: false,
    // The Java the repository is built for, as in production.
    runtime: "repo",
    // The application's own port, as its settings say.
    ports: c.kind === "spring_boot" ? [{ name: "http", own: true }] : [],
    depends_on: [],
    compile: true,
  };
}

export async function saveProfile(profile: Profile): Promise<Config> {
  const r = await call<{ run: string }>("run.profile.save", { profile });
  await refreshRuns();
  const c = configs().find((x) => x.run === r.run);
  if (!c) throw new Error("The run setting was not saved.");
  return c;
}

/** The setting that starts this class; made when there is none. */
export async function configFor(root: string, main: string): Promise<Config> {
  await refreshRuns();
  const known = configsOf(root).find((c) => c.main === main && c.kind !== "tests");
  if (known) return known;
  const c = (await candidates(root)).find((x) => x.main === main);
  if (!c) throw new Error(`${main} was not found in ${repoName(root)}.`);
  return saveProfile(profileFor(root, c));
}

export const editConfigs = (root: string, run = "") =>
  openView("runconfigs", { singleton: true, props: { root, run } });

/** What a failed start asks to be done first (the service names the command). */
export function fixOf(e: unknown): { command: string; params: Record<string, unknown> } | null {
  const m = /\{.*"fix".*\}/s.exec(message(e));
  if (!m) return null;
  try {
    return JSON.parse(m[0]).fix ?? null;
  } catch {
    return null;
  }
}

/** Does what an error says would help; when that fails too, its reason is the one to show. */
export async function repair(fix: { command: string; params: Record<string, unknown> }) {
  const r = await call<{ status?: string; reason?: string; output?: string[] } | null>(
    fix.command,
    fix.params,
    900_000,
  );
  if (r?.status !== "failed") return;
  const said = (r.output ?? []).filter((l) => /\bERROR\b|FAILURE|What went wrong/.test(l));
  throw new Error(
    [
      `The build tool could not tell the libraries: ${r.reason ?? "it failed"}`,
      ...said.slice(0, 20),
    ]
      .join("\n")
      .trim(),
  );
}

const say = (key: string, text: string) =>
  setPreparing((p) => {
    const next = { ...p };
    if (text) next[key] = text;
    else delete next[key];
    return next;
  });

interface Started {
  run: string;
  admission?: string;
  message?: string;
  budget_mb?: number;
  already_running?: boolean;
  debug_port?: number | null;
}

/** Runs the tests of a setting and shows which lines they reach. */
export async function startCovered(c: Config) {
  const p = await profileOf(c);
  const { runCovered } = await import("../editor/coverage");
  return runCovered(c.root, [{ module: p.module, class: p.main, method: p.method }], p);
}

/** Compiles and starts it; one that runs is stopped first, as "Rerun" does. */
export async function start(
  c: Config,
  debug = false,
  force = false,
  /** Properties for this start only. */
  props?: Record<string, string>,
): Promise<void> {
  if (c.kind === "tests") {
    const p = await profileOf(c);
    const { runTests } = await import("../editor/testing");
    return runTests(c.root, [{ module: p.module, class: p.main, method: p.method }], debug, p);
  }
  if (preparing()[c.run]) return;
  pick(c);
  setShownRun(c.run);
  // Started from a window that waits for it: that one stays in front.
  if (!props) openView("run", { singleton: true, where: "bottom" });
  try {
    if (alive(runningOf(c))) {
      say(c.run, "Stopping");
      await call("run.stop", { run: c.run }, 40_000);
    }
    say(c.run, "Building");
    const ask = () =>
      call<Started>(
        "run.start",
        { run: c.run, debug, suspend: debug, wait: false, force, ...(props ? { props } : {}) },
        900_000,
      );
    let r: Started;
    try {
      r = await ask();
    } catch (e) {
      const fix = fixOf(e);
      if (!fix) throw e;
      say(c.run, "Reading the libraries");
      await repair(fix);
      say(c.run, "Building");
      r = await ask();
    }
    await refreshRuns();
    if (r.admission) {
      notify({
        kind: "info",
        text: `${c.name} was not started: with it, running applications would need more than the ${r.budget_mb ?? "set"} MB kept for them.`,
        actions: [{ label: "Start anyway", run: () => void start(c, debug, true, props) }],
      });
      return;
    }
    if (debug && r.debug_port) {
      say(c.run, "Attaching the debugger");
      const { attachWhenReady } = await import("../editor/debug");
      await attachWhenReady({
        name: c.name,
        root: c.root,
        port: r.debug_port,
        run: c.run,
      });
    }
  } catch (e) {
    lastFailure[c.run] = message(e);
    notify({
      kind: "error",
      text: `${c.name} did not start: ${message(e).split("\n")[0]}`,
      actions: [
        { label: "Show", run: () => showRun(c.run) },
        { label: "Edit", run: () => editConfigs(c.root, c.run) },
      ],
    });
    setFailures((n) => n + 1);
  } finally {
    say(c.run, "");
    void refreshRuns().catch(() => undefined);
  }
}

/** Why a start failed, whole, for the Run window. */
export const lastFailure: Record<string, string> = {};
export const [failures, setFailures] = createSignal(0);

export function showRun(run: string) {
  setShownRun(run);
  openView("run", { singleton: true, where: "bottom" });
}

export async function stop(c: Config) {
  try {
    if (c.kind === "tests") {
      const t = testRun();
      if (t?.state === "running") await call("test.stop", { id: t.id });
      return;
    }
    say(c.run, "Stopping");
    await call("run.stop", { run: c.run }, 40_000);
  } catch (e) {
    notify({ kind: "error", text: `${c.name} could not be stopped: ${message(e)}` });
  } finally {
    say(c.run, "");
    void refreshRuns().catch(() => undefined);
  }
}
