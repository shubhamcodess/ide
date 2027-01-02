/**
 * Trusted folders (ADR-0043, ADR-0147): only in them may a repository's own
 * build, its Git settings and hooks, or an agent in it start programs. The
 * daemon enforces it; this asks.
 */
import { createSignal } from "solid-js";
import { setGitTick } from "../editor/state";
import { Told, text } from "./access";
import { askConfirm } from "./confirm";
import { ws } from "./layout";
import { repair } from "./notify";
import { holds } from "./places";
import { savePref } from "./prefs";
import { reviewOf } from "./review";
import { call } from "./rpc";

/** null until read from the daemon, so the question never flashes up. */
export const [trusted, setTrusted] = createSignal<string[] | null>(null);
const [later, setLater] = createSignal<string[]>([]);

const under = (root: string, folder: string) =>
  root === folder || root.startsWith(`${folder.replace(/[\\/]+$/, "")}/`);

/** A review copy holds somebody else's code: it counts only when trusted itself. */
export const isTrusted = (root: string) =>
  (trusted() ?? []).some((f) => under(root, f) && (!reviewOf(root) || under(f, root)));

export async function loadTrust() {
  try {
    const r = await call<{ value: unknown }>("settings.get", { key: "trust.folders" });
    setTrusted(
      Array.isArray(r.value) ? r.value.filter((f): f is string => typeof f === "string") : [],
    );
  } catch {
    // The daemon keeps builds off; asked again at the next start.
  }
}

/** The open folder, while the person has not answered for it. */
export const undecided = (): string | null => {
  const root = ws()?.root;
  if (!root || trusted() === null || isTrusted(root) || later().includes(root)) return null;
  // An organisation without projects has nothing that could run.
  const h = holds();
  return h && h.kind !== "empty" ? root : null;
};

export const askLater = (root: string) => setLater([...later(), root]);

/** Takes the trust of a folder and all below it back. */
export async function untrust(root: string): Promise<boolean> {
  const next = (trusted() ?? []).filter((f) => !under(f, root));
  if (next.length === (trusted() ?? []).length) return true;
  if (!(await savePref("trust.folders", next))) return false;
  setTrusted(next);
  return true;
}

export async function trust(root: string): Promise<boolean> {
  const next = [...(trusted() ?? []), root];
  if (!(await savePref("trust.folders", next))) return false;
  setTrusted(next);
  // What Git held back is read now.
  setGitTick((n) => n + 1);
  return true;
}

/** The folder an answer of the daemon wants trusted first, when that is what stopped it. */
export const wantsTrust = (e: unknown): string | null =>
  /`([^`]+)`.*: trust the folder first$/s.exec(e instanceof Error ? e.message : String(e))?.[1] ??
  null;

repair.of = (said) => {
  const root = wantsTrust(said);
  return root ? { label: `Trust ${root.split(/[\\/]/).pop()}`, run: () => void trust(root) } : null;
};

/** Does something; asks for the trust it needs, and then goes on. */
export async function withTrust<T>(work: () => Promise<T>): Promise<T> {
  // A session may have several folders: each is asked for by its name.
  const asked = new Set<string>();
  for (;;) {
    try {
      return await work();
    } catch (e) {
      const root = wantsTrust(e);
      if (!root || asked.has(root)) throw e;
      asked.add(root);
      const yes = await askConfirm({
        title: `Trust ${root.split(/[\\/]/).pop()}?`,
        body: "Its files can start programs, through an agent, Git or a build. Trust it only if you know where it comes from.",
        action: "Trust folder and go on",
      });
      if (!yes) throw new Told(text(e));
      if (!(await trust(root))) throw e;
    }
  }
}
