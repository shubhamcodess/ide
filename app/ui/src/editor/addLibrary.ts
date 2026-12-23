/**
 * Adding a library to a Maven or Gradle build: its name, its version, what it
 * is for. Names come from this computer while one types; Maven Central is
 * asked only by a row that says so, and gets the typed words only (ADR-0053).
 */
import { createSignal } from "solid-js";
import { notify } from "../core/notify";
import { match, openPicker, type PickItem } from "../core/palette";
import { call } from "../core/rpc";
import { absolute, loadBuild } from "./build";
import { type FileAt, rewrite, textNow } from "./fileActions";
import { goTo } from "./goto";
import { activeFile, openEditors, withWork } from "./state";

export interface Library {
  group: string;
  artifact: string;
  version?: string | null;
}
export interface Version {
  version: string;
  finished: boolean;
  here: boolean;
}
export interface Versions {
  versions: Version[];
  managed: { version: string; by: string } | null;
}

const BUILD = /(^|\/)(pom\.xml|build\.gradle(\.kts)?)$/;
const isMaven = (f: FileAt) => f.path.endsWith("pom.xml");
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The build file a file belongs to: itself, or the nearest one above it. */
export async function buildFileOf(f: FileAt): Promise<FileAt | null> {
  if (BUILD.test(f.path)) return f;
  const parts = f.path.split("/").slice(0, -1);
  for (;;) {
    for (const name of ["pom.xml", "build.gradle.kts", "build.gradle"]) {
      const path = [...parts, name].join("/");
      const there = await call("file.info", { root: f.root, path }).catch(() => null);
      if (there) return { root: f.root, path };
    }
    if (!parts.length) return null;
    parts.pop();
  }
}

export async function addLibrary(from?: FileAt | null, words = "") {
  const at = from ?? activeFile();
  const f = at && (await buildFileOf(at));
  if (!f) {
    notify({ kind: "info", text: "No pom.xml or build.gradle belongs to this file." });
    return;
  }
  pickName(f, words);
}

const row = (l: Library, group: string, run: () => void): PickItem => ({
  id: `${l.group}:${l.artifact}`,
  label: l.artifact,
  description: [l.group, l.version].filter(Boolean).join("  "),
  group,
  run,
});

const centralRow = (words: string, run: () => void): PickItem => ({
  id: "central",
  label: `Search Maven Central for “${words}”`,
  icon: "search",
  group: "Online",
  run,
});

function pickName(f: FileAt, words = "") {
  const [found, setFound] = createSignal<Library[]>([]);
  let asked: string | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const look = (q: string) => {
    if (asked === q) return;
    asked = q;
    clearTimeout(timer);
    timer = setTimeout(
      () =>
        void call<{ libraries: Library[] }>("build.libraries", { words: q })
          .then((r) => asked === q && setFound(r.libraries))
          .catch(() => {}),
      80,
    );
  };
  openPicker({
    title: `Add a dependency to ${f.path}`,
    placeholder: "Name of a library, such as jackson-databind",
    initial: words,
    asTyped: true,
    items: (q) => {
      const t = q.trim();
      look(t);
      return [
        ...found().map((l) => row(l, "On this computer", () => void pickVersion(f, l, false))),
        ...(t ? [centralRow(t, () => void searchCentral(f, t))] : []),
      ];
    },
  });
}

async function searchCentral(f: FileAt, words: string) {
  try {
    const r = await withWork(
      "Searching Maven Central",
      call<{ libraries: Library[] }>("build.libraries", { words, online: true }, 60_000),
    );
    if (!r) return;
    if (!r.libraries.length) {
      notify({ kind: "info", text: `Maven Central has no library for “${words}”.` });
      pickName(f, words);
      return;
    }
    openPicker({
      title: `Maven Central: ${words}`,
      placeholder: "Filter by name or group",
      asTyped: true,
      items: (q) =>
        r.libraries
          .filter((l) => match(q.trim(), `${l.group}:${l.artifact}`))
          .map((l) => row(l, "Maven Central", () => void pickVersion(f, l, true))),
    });
  } catch (e) {
    notify({
      kind: "error",
      text: `Maven Central cannot be reached: ${message(e)}`,
      actions: [{ label: "Try again", run: () => void searchCentral(f, words) }],
    });
  }
}

/** Version rows: what a parent gives, then releases, then previews. Exported for its test. */
export function versionRows(
  v: Versions,
  maven: boolean,
  q: string,
  pick: (version: string | null) => void,
): PickItem[] {
  const t = q.trim();
  const out: PickItem[] = [];
  const given = v.managed;
  if (given && match(t, given.version))
    out.push({
      id: "given",
      label: `${given.version}, given by ${given.by}`,
      description: "no version is written",
      run: () => pick(null),
    });
  const one = (x: Version): PickItem => ({
    id: x.version,
    label: x.version,
    description: x.here ? "on this computer" : "",
    group: x.finished ? "Releases" : "Previews",
    run: () => pick(x.version),
  });
  const fits = v.versions.filter((x) => match(t, x.version));
  out.push(...fits.filter((x) => x.finished).map(one));
  out.push(...fits.filter((x) => !x.finished).map(one));
  if (!maven && !t)
    out.push({
      id: "none",
      label: "No version",
      description: "a platform or plugin gives it",
      group: "Other",
      run: () => pick(null),
    });
  if (/^[\w.+-]+$/.test(t) && !v.versions.some((x) => x.version === t))
    out.push({ id: "typed", label: `Use version ${t}`, group: "Other", run: () => pick(t) });
  return out;
}

async function pickVersion(f: FileAt, l: Library, online: boolean) {
  let v: Versions | null = null;
  try {
    const text = await textNow(f);
    v = await withWork(
      `Reading the versions of ${l.artifact}`,
      call<Versions>(
        "build.versions",
        { group: l.group, artifact: l.artifact, online, ...f, text },
        60_000,
      ),
    );
  } catch (e) {
    notify({ kind: "error", text: `The versions cannot be read: ${message(e)}` });
  }
  if (!v) return;
  const versions = v;
  openPicker({
    title: `Version of ${l.artifact}`,
    placeholder: "Pick a version, or type one",
    asTyped: true,
    items: (q) => [
      ...versionRows(versions, isMaven(f), q, (version) => pickScope(f, l, version)),
      ...(online || q.trim()
        ? []
        : [
            {
              id: "central",
              label: "Look for all versions in Maven Central",
              icon: "search" as const,
              group: "Online",
              run: () => void pickVersion(f, l, true),
            },
          ]),
    ],
  });
}

const SCOPES: [scope: string, gradle: string, what: string][] = [
  ["compile", "implementation", "used by the code"],
  ["test", "testImplementation", "used by the tests only"],
  ["runtime", "runtimeOnly", "needed while it runs, not to compile"],
  ["provided", "compileOnly", "needed to compile; the place it runs has it"],
];

function pickScope(f: FileAt, l: Library, version: string | null) {
  const maven = isMaven(f);
  const rows: [string, string, string][] = maven
    ? SCOPES
    : [...SCOPES, ["processor", "annotationProcessor", "makes code while compiling"]];
  openPicker({
    title: `What ${l.artifact} is for`,
    placeholder: "Pick its scope",
    items: () =>
      rows.map(([scope, gradle, what]) => ({
        id: scope,
        label: maven ? scope : gradle,
        description: what,
        run: () => void add(f, l, version, scope),
      })),
  });
}

async function add(f: FileAt, l: Library, version: string | null, scope: string) {
  const file = absolute(f.root, f.path);
  try {
    const text = await textNow(f);
    const r = await call<{ at: number; text: string; cursor: number }>("build.add", {
      path: f.path,
      text,
      group: l.group,
      artifact: l.artifact,
      version,
      scope,
    });
    const after = text.slice(0, r.at) + r.text + text.slice(r.at);
    await rewrite(f, text, after, `Add ${l.artifact}`);
    if (openEditors.get(file)) {
      const lines = after.slice(0, r.at + r.cursor).split("\n");
      goTo(f.root, f.path, lines.length, (lines.at(-1)?.length ?? 0) + 1);
    }
    notify({
      kind: "success",
      text: `Added ${[l.artifact, version].filter(Boolean).join(" ")}. Load the ${isMaven(f) ? "Maven" : "Gradle"} changes to use it.`,
      actions: [{ label: "Load changes", run: () => void loadBuild(file) }],
    });
  } catch (e) {
    notify({ kind: "error", text: `Nothing was added: ${message(e)}` });
  }
}
