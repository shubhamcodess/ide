/** Known security holes of the libraries a project uses; asked only with leave (ADR-0089). */
import { createStore } from "solid-js/store";
import { openView } from "./layout";
import { notify } from "./notify";
import { savePref } from "./prefs";
import { call } from "./rpc";

export interface Hole {
  id: string;
  cve: string;
  summary: string;
  severity: string;
  closed_in?: string | null;
}
export interface Holed {
  name: string;
  version: string;
  severity: string;
  /** Only tests use it. */
  test: boolean;
  /** Named in a build file; else another library brings it. */
  declared: boolean;
  closes?: string | null;
  holes: Hole[];
  at?: { path: string; line: number; col: number }[];
}
export interface Holes {
  on: boolean;
  locked: boolean;
  /** All libraries are known, not just those the build files name. */
  resolved: boolean;
  libraries: number;
  at_ms?: number | null;
  found: Holed[];
}
export const SETTING = "build.library_holes";
const DAY = 86_400_000;

/** By project folder. */
export const [holes, setHoles] = createStore<Record<string, Holes>>({});
export const [asking, setAsking] = createStore<Record<string, boolean>>({});

/** Told when something new is known: build files on screen are marked anew. */
export const listeners = new Set<() => void>();

const read = async (root: string, more: object = {}, ms = 30_000) => {
  const r = await call<Holes>("build.holes", { path: root, ...more }, ms);
  setHoles(root, r);
  return r;
};
export const look = read;

export async function check(root: string, again = false): Promise<Holes | null> {
  if (asking[root]) return null;
  setAsking(root, true);
  try {
    const r = await read(root, { ask: true, again }, 180_000);
    for (const f of listeners) f();
    return r;
  } finally {
    setAsking(root, false);
  }
}

/** The person allows it, having read what is sent (the window says it). */
export async function allow(root: string): Promise<void> {
  if (await savePref(SETTING, true)) await check(root);
}

/** After a build was loaded, or its file opened: by itself, where it is allowed. */
export async function checkQuietly(root: string, now = false) {
  try {
    const was = holes[root] ?? (await read(root));
    if (!was.on || (!now && was.at_ms && Date.now() - was.at_ms < DAY)) return;
    const before = new Set(was.found.map((f) => `${f.name}:${f.version}`));
    const r = await check(root);
    const bad = r?.found.filter(
      (f) => /critical|high/.test(f.severity) && !f.test && !before.has(`${f.name}:${f.version}`),
    );
    if (bad?.length)
      notify({
        kind: "info",
        text:
          bad.length === 1
            ? `${bad[0]?.name} ${bad[0]?.version} has a known security hole.`
            : `${bad.length} libraries have known security holes.`,
        actions: [{ label: "Show", run: () => openHoles() }],
      });
  } catch {
    // Without a network, or without a build here, nothing is said.
  }
}

export const openHoles = () => openView("holes", { singleton: true, where: "bottom" });
export const worst = (root: string) => (holes[root]?.found ?? []).filter((f) => !f.test).length;
