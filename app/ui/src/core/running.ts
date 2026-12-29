/**
 * What can be run and what is running, by repository: the run settings kept by
 * the service, the processes started from them and the test runs. Read when a
 * window needs it and after each start or stop; never on a clock while nothing
 * runs.
 */
import { createSignal } from "solid-js";
import { inFolder, openView } from "./layout";
import { notify } from "./notify";
import { settle } from "./read";
import { call, subscribe } from "./rpc";
import { withTemplate } from "./runOptions";
import { SQL_PROPS, saysSql } from "./sqlLog";
import { explain } from "./startFailure";

export interface PortSpec {
  name: string;
  property?: string | null;
  env?: string | null;
  fixed?: number | null;
  own?: boolean;
}
export type Kind = "main" | "spring_boot" | "kafka_streams" | "tests" | "build" | "group";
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
  /** Of a build: phases, goals or tasks with their options. */
  goals?: string[];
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
  /** Where it is shown in the list. */
  folder?: string | null;
  /** Goals or tasks that run first, one list of words for each. */
  before?: string[][];
  test_classpath?: boolean;
  provided?: boolean;
  /** The run window stays as it is. */
  quiet?: boolean;
  /** For coverage: only these packages or classes. */
  cover?: string[];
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
  folder?: string | null;
  quiet?: boolean;
  /** A build that is not kept as a setting: what it runs. */
  goals?: string[];
  /** Tests that were run from the code, not kept as a setting: what to run. */
  tests?: Pick[];
}
export interface Running {
  run: string;
  name: string;
  status: string;
  pid?: number | null;
  uptime_ms?: number | null;
  ports: Record<string, number>;
  debug_port?: number | null;
  /** The group it was started for. */
  group?: string | null;
  rss_mb?: number | null;
  cpu?: number | null;
  java?: string;
  command?: string[];
  started_ms?: number | null;
  ended_ms?: number | null;
  /** How it ended by itself. */
  exit?: { code: number | null; signal: number | null } | null;
  /** For how long it is recorded; also once it ended, until the recording is taken. */
  recording_ms?: number | null;
  /** Which lines it runs is seen, and read when it ends. */
  covers?: boolean;
  /** The last line of the output before this start. */
  began?: number;
  /** Not started here: by a terminal, an agent or another program. */
  outside?: Outside;
}
/** An application of a project that runs without having been started here. */
export interface Outside {
  pid: number;
  /** Main class or the name of its jar. */
  name: string;
  root: string;
  module?: string | null;
  up_ms?: number | null;
  started_ms?: number;
  ports: number[];
  above?: number[];
  /** The run setting that starts it otherwise. */
  run?: string | null;
  /** The terminal of this app it runs in. */
  term?: number;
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
/** Ended although nobody stopped it, and not because its work was done. */
export const broke = (r: Running | undefined) => r?.status === "exited" && r.exit?.code !== 0;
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

/** One thing a group starts. */
export interface GroupRun {
  run: string;
  name: string;
  /** Not chosen: something in the group depends on it. */
  needed?: boolean;
  /** Its run setting was deleted. */
  missing?: boolean;
  expected_mb?: number;
  depends_on?: string[];
}
export interface Group {
  name: string;
  ws: string;
  /** Not saved: run settings name it themselves. */
  saved: boolean;
  runs: GroupRun[];
  containers: string[];
  compose: { file: string; services: string[] }[];
  /** What a start may take. */
  need_mb: number;
  step?: { doing: "containers" | "building" | "waiting"; run?: string | null } | null;
}
export interface Governor {
  budget_mb: number;
  used_mb: number;
  physical_mb: number;
  /** Of what is used: the IDE itself, its language servers and builds. */
  others_mb?: number;
}
export const [groups, setGroups] = createSignal<Group[]>([]);
export const [governor, setGovernor] = createSignal<Governor | null>(null);
/** A run of Maven or Gradle that is started without being kept as a setting. */
export const buildProfile = (c: {
  name: string;
  ws?: string;
  root: string;
  module?: string | null;
  goals: string[];
}): Profile => ({
  ...{ name: c.name, ws: c.ws ?? "", root: c.root, module: c.module ?? null, goals: c.goals },
  ...{ kind: "build", launch: "build_tool", runtime: "repo", compile: false },
  ...{ args: [], vm_args: [], env: {}, props: {}, secret_env: {}, secret_props: {} },
  ...{ dev_profile: false, framework_tuning: false, ports: [], depends_on: [] },
});
/** A group as the top bar and its list start it. */
export const groupConfig = (g: { ws: string; name: string }): Config => ({
  run: `group:${g.ws ? `${g.ws}/` : ""}${g.name}`,
  ws: g.ws,
  name: g.name,
  root: "",
  kind: "group",
});
/** Groups with something of the open folder, and those that are still empty. */
export const groupsHere = (): Config[] =>
  groups()
    .filter((g) => {
      const of = configs().filter((c) => g.runs.some((r) => r.run === c.run));
      return !of.length || of.some((c) => inFolder(c.root));
    })
    .map(groupConfig);
/** Groups whose libraries are read before they can start, by their run. */
export const [readying, setReadying] = createSignal<string[]>([]);
const groupBehind = (c: Config) => groups().find((g) => groupConfig(g).run === c.run);
/** How many of its services run. */
export function groupLives(c: Config): { live: number; all: number; starting: boolean } {
  const g = groupBehind(c);
  const live = g?.runs.filter((r) => alive(runs().find((x) => x.run === r.run))).length ?? 0;
  return { live, all: g?.runs.length ?? 0, starting: !!g?.step || readying().includes(c.run) };
}
export const openGroups = (run = "") => openView("rungroups", { singleton: true, props: { run } });

export const configsOf = (root: string) => configs().filter((c) => c.root === root);
export const runningOf = (c: Config | undefined) => runs().find((r) => r.run === c?.run);
/** The setting the top bar starts for a repository: the one used last, else the first. */
export function pickedFor(root: string): Config | undefined {
  const all = configsOf(root);
  const last = picked()[root];
  return (
    all.find((c) => c.run === last) ??
    recentTests().find((c) => c.root === root && c.run === last) ??
    all.find((c) => c.kind !== "tests" && c.kind !== "build") ??
    all[0]
  );
}
export function pick(c: Config) {
  if (c.kind === "group") return stayWith(c.run);
  const next = { ...picked(), [c.root]: c.run };
  setPicked(next);
  localStorage.setItem(PICKED, JSON.stringify(next));
  if (c.root === repoHere()?.root) stayWith("");
}

const STAYS = "run.stays";
const [stays, setStays] = createSignal(localStorage.getItem(STAYS) ?? "");
/** The top bar keeps this one, whatever file is open; "" follows the file again. */
export function stayWith(run: string) {
  if (run === stays()) return;
  setStays(run);
  localStorage.setItem(STAYS, run);
}
/** The one kept although the open file is of another repository. */
export const stayed = () => {
  const g = groupsHere().find((x) => x.run === stays());
  if (g) return g;
  const c = configs().find((x) => x.run === stays());
  return c && inFolder(c.root) && c.root !== repoHere()?.root ? c : undefined;
};
/** What the top bar and its keys start and stop. */
export const chosen = (): Config | undefined => {
  const root = repoHere()?.root;
  return stayed() ?? (root ? pickedFor(root) : undefined);
};

const RECENT = "run.recentTests";
const RECENT_KEPT = 5;
const readRecent = (): Config[] => {
  try {
    const l = JSON.parse(localStorage.getItem(RECENT) ?? "[]");
    return Array.isArray(l) ? l.filter((c) => c?.run && c.root && Array.isArray(c.tests)) : [];
  } catch {
    return [];
  }
};
/** Tests run from the code, newest first: they can be run again like a setting. */
export const [recentTests, setRecentTests] = createSignal(readRecent());
const keepRecent = (l: Config[]) => {
  setRecentTests(l);
  localStorage.setItem(RECENT, JSON.stringify(l));
};
const some = (tests: Pick[]) => tests.filter((t) => t.module || t.class || t.method);
/** The same tests in the same repository have the same key. */
export const testsKey = (root: string, tests: Pick[]) =>
  `tests:${root}:${some(tests)
    .map((t) => [t.module ?? "", t.class ?? "", t.method ?? ""].join("#"))
    .sort()
    .join(",")}`;
export function testsName(tests: Pick[]): string {
  const t = some(tests)[0];
  if (!t) return "All tests";
  if (tests.length > 1) return `${tests.length} tests`;
  const cls = t.class?.split(/[.$]/).pop();
  return cls ? (t.method ? `${cls}.${t.method}` : cls) : `Tests of ${t.module}`;
}
export const testsConfig = (root: string, tests: Pick[]): Config => ({
  run: testsKey(root, tests),
  ws: "",
  name: testsName(tests),
  root,
  kind: "tests",
  tests: some(tests),
});
/** Tests started in the code are what the top bar runs next. */
export function rememberTests(root: string, tests: Pick[]) {
  const c = testsConfig(root, tests);
  const rest = recentTests().filter((x) => x.run !== c.run);
  const mine = rest.filter((x) => x.root === root).slice(0, RECENT_KEPT - 1);
  keepRecent([c, ...mine, ...rest.filter((x) => x.root !== root)].slice(0, 60));
  pick(c);
}
export const forgetTests = (c: Config) => keepRecent(recentTests().filter((x) => x.run !== c.run));
/** Keeps tests that ran from the code as a run setting. */
export async function saveTests(c: Config): Promise<Config> {
  const t = c.tests?.[0];
  const saved = await saveProfile({
    ...profileFor(c.root, {
      main: t?.class ?? "",
      kind: "tests",
      module: t?.module,
      file: "",
      line: 1,
      suggested_name: c.name,
    }),
    main: t?.class ?? null,
    method: t?.method ?? null,
    compile: false,
    dev_profile: false,
  });
  forgetTests(c);
  pick(saved);
  return saved;
}

/** Whether the test run on screen is the one of this setting. */
export function testRunOf(c: Config): TestRun | undefined {
  const t = testRun();
  if (!t || t.root !== c.root || c.kind !== "tests") return undefined;
  const mine = c.tests ?? [{ module: c.module, class: c.main, method: c.method }];
  return testsKey(t.root, t.tests) === testsKey(c.root, mine) ? t : undefined;
}
/** Whether there is something that Stop would stop, a build before a start too. */
/** Its button starts it again; a group only starts what does not run yet. */
export const again = (c: Config | undefined): boolean => c?.kind !== "group" && stoppable(c);
export const stoppable = (c: Config | undefined): boolean =>
  !!c &&
  (c.kind === "tests"
    ? testRunOf(c)?.state === "running"
    : c.kind === "group"
      ? groupLives(c).live > 0 || groupLives(c).starting
      : alive(runningOf(c)) || !!preparing()[c.run]);

/** What the service told last, without what runs elsewhere. */
let told: { configs: Config[]; runs: Running[] } = { configs: [], runs: [] };
const [outside, tellOutside] = createSignal<Outside[]>([]);

export { outside };

const OUT = "outside:";
const isOut = (c: Config) => c.run.startsWith(OUT);

/** What runs elsewhere, as a run of its setting; without one it gets an entry for as long as it runs. */
export function withOutside(
  t: { configs: Config[]; runs: Running[] },
  list: Outside[],
): { configs: Config[]; runs: Running[] } {
  const configs = [...t.configs];
  const runs = [...t.runs];
  for (const o of list) {
    const at = runs.findIndex((r) => r.run === o.run);
    let c = configs.find((x) => x.run === o.run);
    if (!c || (at >= 0 && (runs[at]?.outside || alive(runs[at])))) {
      const cls = /\.jar$/.test(o.name) ? null : o.name;
      let run = `${OUT}${o.root}:${o.name}`;
      if (configs.some((x) => x.run === run)) run += `:${o.pid}`;
      const name = cls ? (cls.split(/[.$]/).pop() ?? cls) : (o.module ?? o.name);
      c = { run, ws: "", name, root: o.root, kind: "main", main: cls, module: o.module };
      configs.push(c);
    }
    const mine = c.run;
    const live: Running = {
      ...{ run: mine, name: c.name, status: "running", pid: o.pid, outside: o },
      started_ms: o.started_ms ?? Date.now(),
      ports: Object.fromEntries(
        o.ports.map((p, i) => [i ? `also${i > 1 ? ` ${i}` : ""}` : "http", p]),
      ),
    };
    const old = runs.findIndex((r) => r.run === mine);
    if (old >= 0) runs[old] = live;
    else runs.push(live);
  }
  return { configs, runs };
}
function showAll() {
  const all = withOutside(told, outside());
  setConfigs(all.configs);
  setRuns(all.runs);
}
export function setOutside(list: Outside[]) {
  if (JSON.stringify(list) === JSON.stringify(outside())) return;
  tellOutside(list);
  showAll();
}
/** Ends one that was not started here. */
async function endOutside(o: Outside, name: string, force = false): Promise<boolean> {
  const r = await call<{ stopped: boolean }>(
    "run.outside.stop",
    { pid: o.pid, roots: [o.root], force },
    40_000,
  );
  if (r.stopped) setOutside(outside().filter((x) => x.pid !== o.pid));
  else
    notify({
      kind: "error",
      text: `${name} was asked to stop and still runs.`,
      actions: [{ label: "End it by force", run: () => void endOutside(o, name, true) }],
    });
  return r.stopped;
}

let hearing = false;
let asked = 0;
let heard = 0;
export async function refreshRuns() {
  const mine = ++asked;
  if (!hearing) {
    hearing = true;
    void subscribe(["run.", "lsp.debugging", "test.covered"], (e) => {
      if (e.topic === "test.covered")
        return void import("../editor/coverage").then((m) => m.appCovered(e));
      void refreshRuns();
    }).catch(() => {
      hearing = false;
    });
  }
  const [p, r, g] = await Promise.all([
    call<{ profiles: Config[] }>("run.profile.list", {}),
    call<{ runs: Running[]; governor?: Governor }>("run.list", {}),
    // Without it single applications still start.
    call<{ groups: Group[] } | null>("run.group.list", {})
      .then((l) => l?.groups ?? [])
      .catch(() => [] as Group[]),
  ]);
  // Answers may come in another order than they were asked for: an older one tells nothing new.
  if (mine < heard) return;
  heard = mine;
  // Builds started from the Maven and Gradle window have no setting; they are listed all the same.
  const loose = (r.runs as (Running & Config)[]).filter(
    (x) => x.kind === "build" && x.goals && !p.profiles.some((c) => c.run === x.run),
  );
  told = {
    configs: [
      ...p.profiles,
      ...loose.map(
        ({ run, ws, name, root, module, goals }): Config => ({
          ...{ run, ws, name, root, module, goals, kind: "build" },
        }),
      ),
    ],
    runs: r.runs,
  };
  showAll();
  setGovernor(r.governor ?? null);
  const debugged = r.runs.filter((x) => x.debug_port && alive(x));
  if (debugged.length)
    void import("../editor/debug").then((d) => d.adopt(r.runs)).catch(() => undefined);
  setGroups((was) => settle(was, g));
  // What a group does right now, said at the service it is about.
  const now: Record<string, string> = {};
  for (const x of g)
    if (x.step?.run) now[x.step.run] = x.step.doing === "building" ? "Building" : "Starting";
  for (const run of Object.keys(stepped)) if (!now[run]) tellRun(run, "");
  for (const [run, text] of Object.entries(now)) if (stepped[run] !== text) tellRun(run, text);
  stepped = now;
}
let stepped: Record<string, string> = {};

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

/** The same rule as the daemon's: what a file can be called on every system. */
export const NAME_RULE = 'Up to 64 characters, without / \\ : * ? " < > | , and no dot in front.';
export function validName(name: string): boolean {
  const n = name.trim();
  return !!n && [...n].length <= 64 && !/^\.|[\p{Cc}/\\:*?"<>|,]/u.test(n);
}

/** One that no other setting has. */
export function freeName(want: string, except = ""): string {
  const base =
    want
      .replace(/[\p{Cc}/\\:*?"<>|,]+/gu, "-")
      .replace(/^[-.]+|[-.]+$/g, "")
      .slice(0, 58) || "run";
  const taken = new Set(
    configs()
      .filter((c) => !isOut(c))
      .map((c) => c.name),
  );
  taken.delete(except);
  let name = base;
  for (let n = 2; taken.has(name); n++) name = `${base}-${n}`;
  return name;
}

/** The project's name for its first application; the class's for the others. */
function nameFor(c: Candidate): string {
  const first = freeName(c.suggested_name || "run");
  const own = (c.main.split(/[.$]/).pop() ?? "").replace(/Kt$/, "");
  return first === (c.suggested_name || "run") || !own ? first : freeName(own);
}

export function profileFor(root: string, c: Candidate): Profile {
  return withTemplate({
    name: nameFor(c),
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
  });
}

export async function saveProfile(profile: Profile): Promise<Config> {
  const r = await call<{ run: string }>("run.profile.save", { profile });
  await refreshRuns();
  const c = configs().find((x) => x.run === r.run);
  if (!c) throw new Error("The run setting was not saved.");
  return c;
}

/** The setting for one that runs without: made now, when its class can be found. */
async function settingFor(run: string): Promise<Config | undefined> {
  const c = configs().find((x) => x.run === run);
  if (!c?.main) return undefined;
  return configFor(c.root, c.main).catch(() => undefined);
}

/** The setting that starts this class; made when there is none. */
export async function configFor(root: string, main: string): Promise<Config> {
  await refreshRuns();
  const known = configsOf(root).find((c) => c.main === main && c.kind !== "tests" && !isOut(c));
  if (known) return known;
  const c = (await candidates(root)).find((x) => x.main === main);
  if (!c) throw new Error(`${main} was not found in ${repoName(root)}.`);
  return saveProfile(profileFor(root, c));
}

export const editConfigs = (root: string, run = ""): void =>
  run.startsWith(OUT)
    ? void settingFor(run).then((c) => editConfigs(root, c?.run))
    : run.startsWith("group:")
      ? openGroups(run)
      : openView("runconfigs", {
          singleton: true,
          props: { root, run, show: "", shared: "", group: "" },
        });
/** What it starts with and where each value is set, on its own or for a group. */
export const showStartValues = (c: Config, group = "") =>
  openView("runconfigs", {
    singleton: true,
    props: { root: c.root, run: c.run, show: "values", shared: "", group },
  });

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
  const r = await call<{
    status?: string;
    reason?: string;
    act?: string;
    output?: string[];
  } | null>(fix.command, fix.params, 900_000);
  if (r?.status !== "failed") return;
  // Known causes are said in plain words; the raw lines would only hide them.
  const said = (r.act ? [] : (r.output ?? [])).filter((l) =>
    /\bERROR\b|FAILURE|What went wrong/.test(l),
  );
  throw new Error(
    [
      `The build tool could not tell the libraries: ${r.reason ?? "it failed"}`,
      ...said.slice(0, 20),
    ]
      .join("\n")
      .trim(),
  );
}

/**
 * The build files may ask for other libraries than those loaded: then these are loaded first.
 * When that fails it is said, and the start goes on with the ones there are.
 */
export async function newLibraries(root: string, run: string) {
  const { loadBuild, lookAtBuild } = await import("../editor/build");
  const file = `${root}/pom.xml`;
  if ((await lookAtBuild(file))?.status !== "stale") return;
  tellRun(run, "Reading the libraries");
  await loadBuild(file);
}

/** Since when what `preparing` says is so. */
export const preparingSince: Record<string, number> = {};
export const tellRun = (key: string, text: string) => {
  preparingSince[key] = Date.now();
  setPreparing((p) => {
    const next = { ...p };
    if (text) next[key] = text;
    else delete next[key];
    return next;
  });
};

interface Started {
  run: string;
  admission?: string;
  message?: string;
  budget_mb?: number;
  already_running?: boolean;
  debug_port?: number | null;
}

/** Runs the tests of a setting and shows which lines they reach. */
/** What can run with coverage. */
export const coverable = (c: Config | null | undefined): boolean =>
  !!c && c.kind !== "group" && c.kind !== "build";

export async function startCovered(c: Config) {
  if (!c.goals) pick(c);
  if (c.kind !== "tests") {
    const { withJacoco } = await import("../editor/coverage");
    return withJacoco(() => start(c, false, false, undefined, "cover"));
  }
  if (c.tests) return (await import("../editor/coverage")).runCovered(c.root, c.tests);
  const p = await profileOf(c);
  const { runCovered } = await import("../editor/coverage");
  return runCovered(c.root, [{ module: p.module, class: p.main, method: p.method }], p);
}

/** Starts the person stopped before the application was there. */
const givenUp = new Set<string>();

/** Compiles and starts it; one that runs is stopped first, as "Rerun" does. */
export async function start(
  c: Config,
  debug = false,
  force = false,
  /** Properties for this start only. */
  props?: Record<string, string>,
  /** Records what it does from its very start, or sees which lines it runs. */
  record: boolean | "cover" = false,
  /** Started for this group: with the values that its services share. */
  forGroup?: string,
): Promise<void> {
  if (c.kind === "tests") {
    pick(c);
    const { runTests } = await import("../editor/testing");
    if (c.tests) return runTests(c.root, c.tests, debug);
    const p = await profileOf(c);
    return runTests(c.root, [{ module: p.module, class: p.main, method: p.method }], debug, p);
  }
  if (c.kind === "group") return (await import("./groups")).startGroup(c.run, debug, force);
  if (preparing()[c.run]) return;
  if (isOut(c)) {
    const o = runningOf(c)?.outside;
    const own = await settingFor(c.run);
    if (!own)
      return void notify({
        kind: "info",
        text: `${c.name} has no run setting yet, and its main class was not found.`,
        actions: [{ label: "Add one", run: () => editConfigs(c.root) }],
      });
    if (o && !(await endOutside(o, c.name))) return;
    return start(own, debug, force, props, record, forGroup);
  }
  if (!c.goals) pick(c);
  setShownRun(c.run);
  givenUp.delete(c.run);
  delete lastFailure[c.run];
  // Started from a window that waits for it: that one stays in front.
  if (!props && !record && !c.quiet) openView("run", { singleton: true, where: "bottom" });
  try {
    const was = runningOf(c);
    // Run again, it stays in the group it was started for.
    const group = forGroup ?? (alive(was) ? was?.group : undefined);
    if (alive(was)) {
      tellRun(c.run, "Stopping");
      if (!was?.outside) await call("run.stop", { run: c.run }, 40_000);
      else if (!(await endOutside(was.outside, c.name))) return;
    }
    if (c.kind !== "build") await newLibraries(c.root, c.run);
    if (givenUp.has(c.run)) return;
    tellRun(c.run, c.kind === "build" ? "Starting" : "Building");
    const ask = () =>
      call<Started>(
        "run.start",
        {
          run: c.run,
          ...(c.goals ? { profile: buildProfile({ ...c, goals: c.goals }) } : {}),
          debug,
          suspend: debug,
          wait: false,
          force,
          record: record === true,
          ...(record === "cover" ? { coverage: true } : {}),
          ...(props || saysSql(c.run)
            ? { props: { ...(saysSql(c.run) ? SQL_PROPS : {}), ...props } }
            : {}),
          ...(group ? { group } : {}),
        },
        900_000,
      );
    let r: Started;
    try {
      r = await ask();
    } catch (e) {
      const fix = fixOf(e);
      if (!fix) throw e;
      tellRun(c.run, "Reading the libraries");
      await repair(fix);
      if (givenUp.has(c.run)) return;
      tellRun(c.run, "Building");
      r = await ask();
    }
    // Stop came between the build and the start.
    if (givenUp.has(c.run)) await call("run.stop", { run: c.run }, 40_000);
    await refreshRuns();
    if (r.admission) {
      notify({
        kind: "info",
        text: `${c.name} was not started: with it, running applications would need more than the ${r.budget_mb ?? "set"} MB kept for them.`,
        actions: [{ label: "Start anyway", run: () => void start(c, debug, true, props, record) }],
      });
      return;
    }
    if (debug && r.debug_port) {
      tellRun(c.run, "Attaching the debugger");
      const { attachWhenReady } = await import("../editor/debug");
      await attachWhenReady({
        name: c.name,
        root: c.root,
        port: r.debug_port,
        run: c.run,
      });
    }
  } catch (e) {
    if (givenUp.has(c.run)) return;
    lastFailure[c.run] = message(e);
    setFailures((n) => n + 1);
    // The Run window says it better, when it is in sight.
    const seen =
      shownRun() === c.run && document.querySelector(".run-view")?.getClientRects().length;
    if (seen) return;
    notify({
      kind: "error",
      text: `${c.name} did not start. ${explain(message(e)).title}.`,
      actions: [
        { label: "Show", run: () => showRun(c.run) },
        { label: "Edit", run: () => editConfigs(c.root, c.run) },
      ],
    });
  } finally {
    tellRun(c.run, "");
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

/** Everything there is to stop, in all repositories. */
export const allRunning = (): Config[] => configs().filter(stoppable);
export async function stopAll() {
  const t = testRun();
  await Promise.all([
    ...allRunning()
      .filter((c) => c.kind !== "tests")
      .map(stop),
    ...(t?.state === "running" ? [call("test.stop", { id: t.id }).catch(() => undefined)] : []),
  ]);
}

/** The list under the top bar's run setting. */
export const [runPanel, setRunPanel] = createSignal(false);

export async function stop(c: Config) {
  if (c.kind === "group") return (await import("./groups")).stopGroup(c.run);
  try {
    if (c.kind === "tests") {
      const t = testRun();
      if (t?.state === "running") await call("test.stop", { id: t.id });
      return;
    }
    if (preparing()[c.run]) givenUp.add(c.run);
    const o = runningOf(c)?.outside;
    tellRun(c.run, "Stopping");
    if (o) await endOutside(o, c.name);
    else await call("run.stop", { run: c.run }, 40_000);
  } catch (e) {
    notify({ kind: "error", text: `${c.name} could not be stopped: ${message(e)}` });
  } finally {
    tellRun(c.run, "");
    void refreshRuns().catch(() => undefined);
  }
}
