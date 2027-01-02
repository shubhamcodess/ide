/**
 * Newer versions of the app (docs/ui.md §10). The shell looks, gets and puts
 * them in place, and reads for itself what is allowed; here is what it found
 * and how far it is. Small: it comes with the start.
 */
import { createSignal } from "solid-js";
import { notify } from "./notify";
import { call } from "./rpc";

interface Tauri {
  core?: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
  event?: { listen(name: string, cb: (e: { payload: unknown }) => void): Promise<() => void> };
}
const tauri = () => (window as { __TAURI__?: Tauri }).__TAURI__;

export interface Newer {
  version: string;
  notes: string;
  size: number | null;
  /** Why the app cannot install it by itself. */
  stuck: string | null;
  /** Where to get it by hand, "" where there is no such page. */
  page: string;
}
type Look =
  | { state: "off" | "quiet" | "unset" | "current" }
  | { state: "held"; version: string }
  | ({ state: "new" } & Newer);

export type Step =
  | { at: "found" }
  | { at: "gets"; got: number; all: number | null }
  | { at: "ready" }
  | { at: "puts" }
  | { at: "failed"; why: string; ready: boolean };

export const [newer, setNewer] = createSignal<Newer | null>(null);
export const [step, setStep] = createSignal<Step>({ at: "found" });
export const [updateOpen, setUpdateOpen] = createSignal(false);

const words = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** While one is got or put in place, nothing else is looked for. */
const busy = () => ["gets", "ready", "puts"].includes(step().at);

/** What a look gave, in words, where there is nothing to install. */
export function sayLook(l: Look): string {
  switch (l.state) {
    case "off":
      return "Updates are switched off in Settings, Updates.";
    case "unset":
      return "This build looks for no updates.";
    case "held":
      return `Version ${l.version} is out. Settings, Updates keep this app at an earlier one.`;
    default:
      return "This is the newest version.";
  }
}

/** Looks for a newer version; `asked` is a click, which always gets an answer. */
export async function lookForUpdate(asked = false) {
  const core = tauri()?.core;
  if (!core) {
    if (asked) notify({ text: "In a browser there is nothing to update." });
    return;
  }
  if (busy()) return asked ? setUpdateOpen(true) : undefined;
  try {
    const l = (await core.invoke("update_look", { asked })) as Look;
    if (busy()) return;
    setStep({ at: "found" });
    setNewer(l.state === "new" ? l : null);
    if (!asked) return;
    if (l.state === "new") setUpdateOpen(true);
    else notify({ kind: l.state === "current" ? "success" : "info", text: sayLook(l) });
  } catch (e) {
    // By itself it is quiet: one may be without a network.
    if (asked) notify({ kind: "error", text: words(e) });
  }
}

/** Gets it and checks who signed it; one works on meanwhile. */
export async function getUpdate(): Promise<boolean> {
  const t = tauri();
  const n = newer();
  if (!t?.core || !n || busy()) return false;
  setStep({ at: "gets", got: 0, all: n.size });
  const off = await t.event?.listen("update-progress", ({ payload }) => {
    const p = payload as { got: number; all: number | null };
    if (step().at === "gets") setStep({ at: "gets", got: p.got, all: p.all ?? n.size });
  });
  try {
    await t.core.invoke("update_get", { version: n.version });
    setStep({ at: "ready" });
    return true;
  } catch (e) {
    setStep({ at: "failed", why: words(e), ready: false });
    return false;
  } finally {
    off?.();
  }
}

let hears = false;
/** Ends the local service, puts the new version in place and opens it. */
export async function putUpdate() {
  const t = tauri();
  if (!t?.core) return;
  setStep({ at: "puts" });
  try {
    if (!hears) {
      await t.event?.listen("update-failed", ({ payload }) => {
        setStep({ at: "failed", why: String(payload), ready: true });
        setUpdateOpen(true);
      });
      hears = true;
    }
    await t.core.invoke("update_put");
    void call("kernel.stop").catch(() => undefined);
  } catch (e) {
    setStep({ at: "failed", why: words(e), ready: false });
  }
}

const LAST = "app.version";
const FIRST_MS = 20_000;
const DAY_MS = 24 * 60 * 60 * 1000;
let watching = false;

/** Says once that this is a new version, and looks for the next one each day. */
export function watchUpdates() {
  if (watching || !tauri()) return;
  watching = true;
  void call<{ version: string }>("kernel.info")
    .then(({ version }) => {
      const last = localStorage.getItem(LAST);
      localStorage.setItem(LAST, version);
      if (last && last !== version)
        notify({ kind: "success", text: `The app is now version ${version}.` });
    })
    .catch(() => undefined);
  setTimeout(() => void lookForUpdate(), FIRST_MS);
  setInterval(() => void lookForUpdate(), DAY_MS);
}
