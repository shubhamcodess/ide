/**
 * Project structure (ADR-0139): a repository's JDK, language level, modules and libraries.
 * What the build file decides is changed in the build file; only the JDK is kept here.
 */
import { createSignal } from "solid-js";
import { BUILD_FILE } from "../views/fileKinds";
import { notify } from "./notify";
import { readSettings, savePref } from "./prefs";
import { call } from "./rpc";
import { message } from "./running";

/** What the page is to show, until it has done so. */
export const [projectAt, setProjectAt] = createSignal<{
  root: string;
  part?: string;
  dir?: string;
} | null>(null);
export function openProject(root?: string, part?: string, dir?: string) {
  if (root) setProjectAt({ root, part, dir });
  void import("./layout").then((l) => l.openView("project", { singleton: true }));
}

export type FolderKind =
  "main" | "test" | "resources" | "test_resources" | "generated" | "test_generated";
export interface Folder {
  path: string;
  kind: FolderKind;
  there?: boolean;
}
export interface Level {
  release: number | null;
  file: string;
  line: number;
  by: string;
  inherited: boolean;
  toolchain: boolean;
  /** From a parent that is a library; `file` names it. */
  outside: boolean;
}
export interface Declared {
  group: string;
  artifact: string;
  version: string | null;
  scope: string;
}
export interface Module {
  name: string;
  dir: string;
  coords: { group: string; artifact: string; version: string | null } | null;
  packaging: string | null;
  file: string;
  /** It only holds other modules. */
  holds: boolean;
  kotlin: boolean;
  level: Level | null;
  sources: Folder[];
  missing: Folder[];
  output: string;
  test_output: string;
  depends_on: string[];
  dependencies: Declared[];
}
export interface Library {
  name: string;
  version: string | null;
  jar: string;
  there: boolean;
  sources: boolean;
  modules: string[];
  tests: boolean;
}
/** Why a build tool failed, and what a button can do about it. */
export interface Failure {
  reason?: string;
  act?: "sign_in" | "online" | "jdk" | null;
  /** Where the tool looks for sign-ins. */
  file?: string | null;
}
export interface Structure {
  root: string;
  tool: "maven" | "gradle";
  wrapper: boolean;
  modules: Module[];
  libraries: Library[] | null;
  status: string | null;
  notes: string[];
  /** What the last look at the libraries said, while the build files are the same. */
  trouble?: Failure | null;
}
export interface Jdk {
  home: string;
  version: string;
  major: number;
  implementor: string | null;
  vendor: string | null;
  jre_only: boolean;
  sources: string[];
}
export interface Choice {
  requirement: { major: number; file: string } | null;
  jdk: Jdk | null;
  /** What the build tool runs with, when it cannot run with that one. */
  build_jdk?: Jdk | null;
  fit: string;
}

export const readStructure = (root: string) =>
  call<Structure>("build.structure", { path: root }, 30_000);
export const readChoice = (root: string, refresh = false) =>
  call<Choice>("jdk.for_repo", { path: root, refresh }, 30_000);
export const readJdks = async (refresh = false) =>
  (await call<{ jdks: Jdk[] }>("jdk.list", { refresh }, 30_000)).jdks;

const VENDORS: Record<string, string> = {
  temurin: "Temurin",
  corretto: "Corretto",
  zulu: "Zulu",
  graalvm: "GraalVM",
  liberica: "Liberica",
  microsoft: "Microsoft",
  oracle: "Oracle",
  openjdk: "OpenJDK",
  semeru: "Semeru",
  sapmachine: "SapMachine",
};
export const vendorOf = (j: Jdk) =>
  VENDORS[j.vendor ?? ""] ?? j.vendor ?? j.implementor ?? "Unknown vendor";
export const jdkName = (j: Jdk) => `${vendorOf(j)} ${j.version}${j.jre_only ? " (JRE)" : ""}`;

/** What each Java brought to the language; the versions people choose between. */
const BROUGHT: Record<number, string> = {
  8: "lambdas, streams",
  11: "var in lambda parameters",
  17: "sealed types, records, text blocks",
  21: "patterns in switch, virtual threads",
  25: "flexible constructor bodies, module imports",
};
export const levelWords = (n: number) => BROUGHT[n] ?? "";
/** The levels to choose from: those with long support, those of the JDKs here, and the present one. */
export const levelsFor = (jdks: Pick<Jdk, "major">[], now?: number | null) =>
  [...new Set([8, 11, 17, 21, 25, ...jdks.map((j) => j.major), ...(now ? [now] : [])])].sort(
    (a, b) => b - a,
  );

export interface Trouble {
  text: string;
  /** What helps. */
  about: string;
  kind: "error" | "warning";
  act?: "jdk" | "load" | "wrapper" | "file" | "help";
  module?: string;
  file?: string;
  line?: number;
}

/** What is wrong with a repository, the worst first. */
export function troubles(s: Structure, c: Choice | null): Trouble[] {
  const out: Trouble[] = [];
  if (c && !c.jdk)
    out.push({
      kind: "error",
      text: c.requirement ? `No JDK ${c.requirement.major} on this computer` : "No JDK found",
      about: c.requirement
        ? `${c.requirement.file} asks for it.`
        : "Without one nothing compiles or runs.",
      act: "jdk",
    });
  for (const m of s.modules)
    if (c?.jdk && m.level?.release && m.level.release > c.jdk.major && !m.level.toolchain)
      out.push({
        kind: "error",
        text: `${m.name} asks for Java ${m.level.release}, the JDK is ${c.jdk.major}`,
        about: "Choose a newer JDK, or a lower language level.",
        act: "jdk",
        module: m.dir,
      });
  if (s.trouble?.reason)
    out.push({
      kind: "error",
      text: "The libraries could not be loaded",
      about: s.trouble.reason,
      act: s.trouble.act ? "help" : "load",
    });
  else if (s.libraries === null)
    out.push({
      kind: "warning",
      text: "The libraries are not loaded",
      about: "Code from libraries is unknown until the build ran once.",
      act: "load",
    });
  else if (s.status === "stale")
    out.push({
      kind: "warning",
      text: "The build files changed since the libraries were loaded",
      about: "Load the changes to use them.",
      act: "load",
    });
  const gone = s.libraries?.filter((l) => !l.there) ?? [];
  if (gone.length)
    out.push({
      kind: "error",
      text: `${gone.length === 1 ? (gone[0]?.name ?? "A library") : `${gone.length} libraries`} ${gone.length === 1 ? "is" : "are"} missing on this computer`,
      about: "Load the project again to download what is missing.",
      act: "load",
    });
  const byName = new Map(s.modules.map((m) => [m.name, m]));
  for (const m of s.modules)
    for (const d of m.depends_on) {
      const other = byName.get(d);
      const [mine, its] = [m.level?.release, other?.level?.release];
      if (mine && its && its > mine)
        out.push({
          kind: "error",
          text: `${m.name} (Java ${mine}) uses ${d} (Java ${its})`,
          about: "Classes for a newer Java cannot be read by an older one.",
          act: "file",
          module: m.dir,
          file: m.level && !m.level.outside ? m.level.file : m.file,
          line: m.level?.line || 1,
        });
    }
  const named = new Map<string, Library[]>();
  for (const l of s.libraries ?? []) named.set(l.name, [...(named.get(l.name) ?? []), l]);
  for (const [name, all] of named) {
    const versions = [...new Set(all.map((l) => l.version).filter(Boolean))];
    if (versions.length > 1)
      out.push({
        kind: "warning",
        text: `${name} is used in ${versions.length} versions: ${versions.join(", ")}`,
        about: all
          .slice(0, 4)
          .map((l) => `${l.version} in ${l.modules.slice(0, 3).join(", ")}`)
          .join("; "),
      });
  }
  if (!s.wrapper)
    out.push({
      kind: "warning",
      text: `The repository has no ${s.tool === "maven" ? "Maven" : "Gradle"} wrapper`,
      about: "Others may build it with another version of the tool.",
      act: "wrapper",
    });
  return out.sort((a, b) => Number(a.kind === "warning") - Number(b.kind === "warning"));
}

/** Chooses the JDK of a repository; empty: the one that fits what its files ask for. */
export async function chooseJdk(root: string, home: string): Promise<boolean> {
  const { effective } = await readSettings();
  const kept = (effective as { project?: { jdk?: Record<string, string> } }).project?.jdk ?? {};
  const next = { ...kept };
  if (home) next[root] = home;
  else delete next[root];
  return savePref("project.jdk", next);
}

/** Adds a JDK by its folder; says why when there is none in it. */
export async function addJdk(home: string): Promise<boolean> {
  const { effective } = await readSettings();
  const own = (effective as { jdk?: { homes?: string[] } }).jdk?.homes ?? [];
  const before = await readJdks();
  if (!(await savePref("jdk.homes", [...new Set([...own, home])]))) return false;
  const after = await readJdks(true);
  if (after.length > before.length) return true;
  await savePref("jdk.homes", own);
  notify({
    kind: "info",
    text: before.some((j) => home.startsWith(j.home) || j.home.startsWith(home))
      ? "This JDK is in the list already."
      : `There is no JDK in ${home}. Choose the folder that holds bin and release.`,
  });
  return false;
}
/** Takes one that was added by hand off the list; the folder stays. */
export async function dropJdk(home: string) {
  const { effective } = await readSettings();
  const own = (effective as { jdk?: { homes?: string[] } }).jdk?.homes ?? [];
  await savePref(
    "jdk.homes",
    own.filter((h) => h !== home && !home.startsWith(`${h}/`)),
  );
  await readJdks(true);
}

/** Says another language level in the build file that says it now, and offers to load it. */
/** Changes a build file as the daemon answers it, through the editor when it is open. */
async function changeBuild(
  s: Structure,
  ask: { command: string; params: Record<string, unknown> },
  say: { undo: string; done: (file: string) => string; failed: string },
): Promise<boolean> {
  try {
    const [{ openEditors }, { rewrite }, { loadBuild }] = await Promise.all([
      import("../editor/state"),
      import("../editor/fileActions"),
      import("../editor/build"),
    ]);
    const open = [...openEditors.values()].filter(
      (e) => e.file.startsWith(`${s.root}/`) && BUILD_FILE.test(e.file.split("/").pop() ?? ""),
    );
    // The place is looked for on the disk, not in the editors.
    for (const e of open) if (e.text() !== e.savedText()) await e.save();
    const r = await call<{ file: string; before: string; after: string }>(ask.command, ask.params);
    if (r.before === r.after) return true;
    await rewrite({ root: s.root, path: r.file }, r.before, r.after, say.undo);
    await openEditors.get(`${s.root}/${r.file}`)?.save();
    notify({
      kind: "success",
      text: `${say.done(r.file)} Load the changes to use it.`,
      actions: [
        { label: "Load changes", run: () => void loadBuild(`${s.root}/${r.file}`) },
        {
          label: "Show the change",
          run: () =>
            void import("../editor/goto").then((g) =>
              g.goTo(s.root, r.file, changedLine(r.before, r.after)),
            ),
        },
      ],
    });
    return true;
  } catch (e) {
    notify({ kind: "error", text: `${say.failed}: ${message(e)}.` });
    return false;
  }
}

/** Says another language level where the build says it. */
export const chooseLevel = (s: Structure, m: Module, release: number): Promise<boolean> =>
  changeBuild(
    s,
    { command: "build.level", params: { path: s.root, dir: m.dir, release } },
    {
      undo: `Java ${release}`,
      done: (file) => `${file} now asks for Java ${release}.`,
      failed: "The level was not changed",
    },
  );

/** Names one more folder of sources or resources; `path` is from the project's folder. */
export async function addFolder(
  s: Structure,
  m: Module,
  path: string,
  kind: FolderKind,
): Promise<boolean> {
  const folder = m.dir ? path.slice(m.dir.length + 1) : path;
  return changeBuild(
    s,
    { command: "build.folder", params: { path: s.root, dir: m.dir, folder, kind } },
    {
      undo: `Folder ${folder}`,
      done: (file) => `${file} now names ${folder}.`,
      failed: "The folder was not added",
    },
  );
}
export function changedLine(before: string, after: string): number {
  const [a, b] = [before.split("\n"), after.split("\n")];
  const i = b.findIndex((l, n) => l !== a[n]);
  return i < 0 ? 1 : i + 1;
}
