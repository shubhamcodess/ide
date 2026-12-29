/**
 * Maven and Gradle as the window of the same name shows them: what the build
 * files say at once, what only the build tool knows when it is asked for, and
 * running goals and tasks as runs of their own (ADR-0138).
 */

import { createSignal } from "solid-js";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { savePref } from "./prefs";
import type { Failure } from "./project";
import { call } from "./rpc";
import {
  alive,
  buildProfile,
  type Config,
  configs,
  configsOf,
  freeName,
  message,
  pick,
  repoHere,
  repoName,
  runningOf,
  saveProfile,
  start,
} from "./running";
import { isTrusted, trust } from "./trust";

export interface Goal {
  name: string;
  about?: string | null;
}
export interface Plugin {
  group: string;
  artifact: string;
  version?: string | null;
  prefix: string;
  goals: Goal[];
  here: boolean;
}
export interface BuildModule {
  name: string;
  dir: string;
  coords?: { group: string; artifact: string; version?: string | null } | null;
  packaging?: string | null;
  /** Its build file, from the project's folder. */
  file: string;
  plugins: Plugin[];
}
export interface BuildPanel {
  root: string;
  tool: "maven" | "gradle";
  wrapper: boolean;
  modules: BuildModule[];
  profiles: { id: string; default: boolean; file: string }[];
  fingerprint: string;
  notes: string[];
}
export interface Dep {
  name: string;
  version?: string;
  scope?: string;
  /** Another version is used in its place. */
  lost_to?: string;
  asked?: string;
  again?: boolean;
  optional?: boolean;
  own?: boolean;
  missing?: string;
  children?: Dep[];
}
export interface DepSet {
  name: string;
  nodes: Dep[];
  error?: string;
}
export interface Task {
  name: string;
  group?: string | null;
  about?: string | null;
}
export interface Answer<T> {
  status: "fresh" | "stale" | "asked" | "failed" | "none";
  answer?: T;
  reason?: string | null;
  output?: string[];
}
export type Trees = Record<string, DepSet[]>;
export type Tasks = Record<string, Task[]>;

/** The phases people start, in the order Maven goes through them. */
export const PHASES: Goal[] = [
  { name: "clean", about: "Removes what earlier builds made" },
  { name: "validate", about: "Checks that the project is complete" },
  { name: "compile", about: "Compiles the sources" },
  { name: "test", about: "Runs the unit tests" },
  { name: "package", about: "Builds the jar or war" },
  { name: "verify", about: "Runs the integration tests and checks" },
  { name: "install", about: "Puts the result into the local repository" },
  { name: "site", about: "Writes the project's site" },
  { name: "deploy", about: "Copies the result to the remote repository" },
];

/** A build tool runs code of the repository: only of one the person trusts. */
export function mayBuild(root: string, then: () => void): boolean {
  if (isTrusted(root)) return true;
  notify({
    kind: "info",
    text: `Maven and Gradle run code from ${repoName(root)}, so it needs your trust first.`,
    actions: [
      {
        label: "Trust and go on",
        run: () => void trust(root).then((ok) => ok && then()),
      },
    ],
  });
  return false;
}

export const readPanel = (path: string) => call<BuildPanel>("build.panel", { path }, 60_000);
export const ask = <T>(
  path: string,
  what: "tasks" | "tree" | "effective" | "sources" | "docs",
  more: { module?: string; refresh?: boolean; kept?: boolean } = {},
) => call<Answer<T>>("build.ask", { path, what, ...more }, 620_000);

/** Splits a typed line as a shell would: `-Dname="a b"` is one word. */
export function wordsOf(line: string): string[] {
  const out: string[] = [];
  const word = /(?:[^\s"']+|"[^"]*"|'[^']*')+/g;
  for (const [w] of line.matchAll(word)) out.push(w.replace(/"([^"]*)"|'([^']*)'/g, "$1$2"));
  return out;
}
/** The words as one line that reads back the same. */
export const lineOf = (words: string[]) =>
  words.map((w) => (/[\s"']/.test(w) || !w ? `"${w.replace(/"/g, "'")}"` : w)).join(" ");

const SKIPS = "build.skipTests";
export const [skipTests, setSkip] = createSignal(localStorage.getItem(SKIPS) === "1");
export function setSkipTests(on: boolean) {
  setSkip(on);
  localStorage.setItem(SKIPS, on ? "1" : "0");
}

export interface BuildRun {
  root: string;
  tool: "maven" | "gradle";
  /** Name of the module; none for the whole project. */
  module?: string | null;
  goals: string[];
}
/** The goals with what the switches of the window add. */
export function withSwitches(r: BuildRun): string[] {
  if (!skipTests() || r.goals.some((g) => /skipTests|maven\.test\.skip|^-x$/.test(g)))
    return r.goals;
  // Asked for by name, tests run.
  if (r.goals.some((g) => /^(test|check)$|:(test|check)$|surefire|failsafe/.test(g)))
    return r.goals;
  return r.tool === "maven" ? [...r.goals, "-DskipTests"] : [...r.goals, "-x", "test"];
}
export function buildName(r: BuildRun): string {
  const said = r.goals
    .filter((g) => !g.startsWith("-"))
    .map((g) => g.replace(/^.*?([^:]+:[^:]+)$/, "$1"));
  const of = r.module && r.module !== ":" ? r.module.replace(/^:/, "") : repoName(r.root);
  return `${of} ${said.slice(0, 3).join(" ")}`;
}
const slug = (s: string) =>
  s
    .replace(/[^A-Za-z0-9._-]+/g, "-")
    .replace(/^[-.]+|[-.]+$/g, "")
    .slice(0, 60) || "build";

/** Runs it in the Run window, as a run that is not kept as a setting. */
export async function runGoals(r: BuildRun): Promise<void> {
  if (!r.goals.length || !mayBuild(r.root, () => void runGoals(r))) return;
  let name = slug(buildName(r));
  // The same name of another repository, or a kept setting, is another run.
  for (let n = 2; configs().some((c) => c.name === name && (c.root !== r.root || !c.goals)); n++)
    name = `${slug(buildName(r)).slice(0, 56)}-${n}`;
  const c: Config = {
    ...{ run: name, ws: "", name, root: r.root, kind: "build" },
    ...{ module: r.module ?? null, goals: withSwitches(r) },
  };
  const now = runningOf(c);
  if (alive(now) && now?.status !== "running") return;
  await start(c);
}
/** Keeps it as a run setting, where it can be given a name and more options. */
export async function keepGoals(r: BuildRun): Promise<Config | undefined> {
  try {
    const c = await saveProfile(
      buildProfile({ ...r, name: freeName(slug(buildName(r))), goals: withSwitches(r) }),
    );
    pick(c);
    notify({ kind: "success", text: `Kept as the run setting ${c.name}.` });
    return c;
  } catch (e) {
    notify({ kind: "error", text: `It could not be kept: ${message(e)}` });
  }
}

const LATELY = "build.lately";
const lately = (root: string): string[] => {
  try {
    const l = JSON.parse(localStorage.getItem(LATELY) ?? "{}")[root];
    return Array.isArray(l) ? l.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
};
function remember(root: string, line: string) {
  const all = JSON.parse(localStorage.getItem(LATELY) ?? "{}");
  all[root] = [line, ...lately(root).filter((l) => l !== line)].slice(0, 12);
  localStorage.setItem(LATELY, JSON.stringify(all));
}

const USUAL = {
  maven: [
    "clean install",
    "clean verify",
    "test",
    "package",
    "dependency:tree",
    "versions:display-dependency-updates",
  ],
  gradle: ["build", "clean build", "test", "assemble", "check", "dependencies"],
};
const PROGRAM = { maven: "mvn", gradle: "gradle" };
export interface BuildPlace {
  root: string;
  tool: "maven" | "gradle";
}
/** `mvn clean install`, as one types it in a terminal; null for anything else. */
export function buildLine(text: string): { tool: BuildPlace["tool"]; line: string } | null {
  const m = text.trim().match(/^(?:\.[\\/])?(mvnw?|gradlew?)(?:\.cmd|\.bat)?(?:\s+(.*))?$/i);
  if (!m?.[1]) return null;
  return { tool: /^m/i.test(m[1]) ? "maven" : "gradle", line: m[2]?.trim() ?? "" };
}
/** The build a file belongs to first, then the others by name. */
export function nearestFirst(places: BuildPlace[], at: string | undefined): BuildPlace[] {
  const has = (p: BuildPlace) => at === p.root || !!at?.startsWith(`${p.root}/`);
  const near = (p: BuildPlace) => (has(p) ? p.root.length : 0);
  return [...places].sort((a, b) => near(b) - near(a) || a.root.localeCompare(b.root));
}
/** Lines that go on from what is typed: the last ones first, then the usual ones. */
export function goingOn(tool: BuildPlace["tool"], root: string | undefined, typed: string) {
  const all = [...(root ? lately(root) : []), ...USUAL[tool]];
  return [...new Set(all)].filter((l) => l !== typed && l.startsWith(typed)).slice(0, 5);
}
/** Runs a typed line in a project and keeps it among the last ones. */
export function runLine(at: BuildPlace & { module?: string | null }, line: string) {
  remember(at.root, line);
  void runGoals({ root: at.root, tool: at.tool, module: at.module, goals: wordsOf(line) });
}

/** Any line one would type after `mvn` or `gradle`, with the last ones to choose from. */
export async function askGoals(at?: { root: string; module?: string | null }): Promise<void> {
  const root = at?.root ?? repoHere()?.root;
  const p = root ? await readPanel(root).catch(() => null) : null;
  if (!root || !p) {
    notify({ kind: "info", text: "Open a file of a Maven or Gradle project first." });
    return;
  }
  const program = PROGRAM[p.tool];
  const usual = USUAL[p.tool];
  const go = (line: string) => runLine({ root, tool: p.tool, module: at?.module }, line);
  const where = at?.module && at.module !== ":" ? at.module : repoName(root);
  openPicker({
    title: `Run ${p.tool === "maven" ? "a Maven goal" : "a Gradle task"} in ${where}`,
    placeholder: `${program} …`,
    asTyped: true,
    items: (q) => {
      const typed = q.trim().replace(new RegExp(`^(\\./)?(${program}w?)\\s+`), "");
      const old = lately(root);
      const all = [...old, ...usual.filter((u) => !old.includes(u))].filter(
        (l) => l !== typed && l.includes(typed),
      );
      return [...(typed ? [typed] : []), ...all].map((line) => ({
        id: line,
        label: `${program} ${line}`,
        description: old.includes(line) ? "used before" : undefined,
        icon: "play" as const,
        run: () => go(line),
      }));
    },
  });
}

/** Ticked profiles of each project (`build.maven.profiles`). */
export const saveProfiles = (all: Record<string, string[]>) =>
  savePref("build.maven.profiles", all);
/** Builds kept as run settings of this project. */
export const keptBuilds = (root: string) =>
  configsOf(root).filter((c) => c.kind === "build" && !c.goals);

/** Every folder with a build of its own in the repositories here, by its path. */
export const buildsHere = async (root?: string | null) =>
  (await buildPlaces(root)).map((p) => p.root);
export async function buildPlaces(root?: string | null): Promise<BuildPlace[]> {
  const { reposHere } = await import("../editor/branches");
  const all = await reposHere().catch(() => [] as string[]);
  const paths = [...new Set([...all, ...(root ? [root] : [])])];
  if (!paths.length) return [];
  const r = await call<{ projects: BuildPlace[]; skipped?: BuildPlace[] }>(
    "build.links",
    { paths },
    60_000,
  );
  // One that cannot be read is there all the same: that is where help is needed.
  const found = [...r.projects, ...(r.skipped ?? [])];
  return found.filter((p, i) => found.findIndex((x) => x.root === p.root) === i);
}

/** What helps when a build tool failed, as buttons; the first is the best. */
export function helps(
  f: Failure,
  root: string,
  tool: "maven" | "gradle",
): { label: string; run: () => void }[] {
  if (f.act === "jdk")
    return [
      {
        label: "Choose a JDK",
        run: () => void import("./project").then((p) => p.openProject(root)),
      },
    ];
  if (f.act === "online")
    return [
      {
        label: "Work online",
        run: () =>
          void savePref(`build.${tool}.offline`, false).then(async (ok) => {
            if (ok) await (await import("../editor/build")).loadBuild(fileOf(root, tool));
          }),
      },
    ];
  if (f.act === "sign_in") {
    const at = f.file?.match(/^(.*)[\\/]([^\\/]+)$/);
    if (at?.[1] && at[2]) {
      const [folder, name] = [at[1], at[2]];
      return [
        {
          label: `Open ${name}`,
          run: () => void import("../editor/goto").then((g) => g.goTo(folder, name, 1)),
        },
      ];
    }
    return [
      {
        label: "Settings of the build tools",
        run: () => void import("./commands").then((c) => c.openSettings("Build tools")),
      },
    ];
  }
  return [];
}
/** A file that names the build of a folder; it need not be there. */
const fileOf = (root: string, tool: "maven" | "gradle") =>
  `${root}/${tool === "maven" ? "pom.xml" : "build.gradle.kts"}`;
