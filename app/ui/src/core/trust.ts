/**
 * Trusted folders (ADR-0043): only in them may the app run a repository's own
 * Maven or Gradle build by itself. The daemon enforces it; this asks.
 */
import { createSignal } from "solid-js";
import { ws } from "./layout";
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
  return true;
}
