/**
 * Service groups: containers and services that belong together, started and
 * stopped as one. The daemon keeps the order and waits for what others need;
 * here is what a person sees of it.
 */
import { createSignal } from "solid-js";
import { dismiss, notify } from "./notify";
import { call } from "./rpc";
import {
  alive,
  type Config,
  configs,
  fixOf,
  type Group,
  type GroupRun,
  groupConfig,
  groupLives,
  groups,
  lastFailure,
  message,
  newLibraries,
  openGroups,
  pick,
  readying,
  refreshRuns,
  repair,
  runningOf,
  setFailures,
  setReadying,
  tellRun,
} from "./running";

/** One that is not read yet or was deleted has no setting. */
export const configOf = (r: GroupRun): Config | undefined => configs().find((c) => c.run === r.run);
export const groupOf = (run: string): Group | undefined =>
  groups().find((g) => groupConfig(g).run === run);

interface Proposal {
  run: string;
  idle_min: number;
  frees_mb: number;
}
export interface TooMuch {
  budget_mb: number;
  used_mb: number;
  need_mb: number;
  enough?: boolean;
  proposals: Proposal[];
}
interface Outcome {
  containers: { name: string }[];
  started: { run: string; already_running?: boolean }[];
  failed: { run?: string; container?: string; error: string }[];
  skipped: { run: string; because: string }[];
  admission?: TooMuch;
  cancelled?: boolean;
  elapsed_ms?: number;
}
interface Said {
  much?: TooMuch;
  containers?: { text: string; engine: boolean }[];
  debug?: boolean;
}
/** What the last start of a group left to say, by the group's run. */
export const [said, setSaid] = createSignal<Record<string, Said>>({});
const say = (run: string, what?: Said) => setSaid((s) => ({ ...s, [run]: what ?? {} }));

const NO_ENGINE = /no container engine answers/;
/** What went wrong with the containers: one line for each reason. */
export function boxesToldOf(failed: Outcome["failed"]): { text: string; engine: boolean }[] {
  const by = new Map<string, string[]>();
  for (const f of failed)
    if (f.container) by.set(f.error, [...(by.get(f.error) ?? []), f.container]);
  return [...by].map(([error, names]) => {
    const engine = NO_ENGINE.test(error);
    const why = engine ? "no container engine answers on this computer." : error;
    return { text: `${names.join(", ")}: ${why}`, engine };
  });
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
/** How a start went, in a sentence. */
export function toldOf(name: string, o: Outcome): { ok: boolean; text: string } {
  const bad = o.failed.length;
  if (!bad) {
    const parts = [
      o.containers.length ? plural(o.containers.length, "container") : "",
      o.started.length ? plural(o.started.length, "service") : "",
    ].filter(Boolean);
    const s = Math.round((o.elapsed_ms ?? 0) / 1000);
    return {
      ok: true,
      text: `${name} runs: ${parts.join(" and ")}${s ? `, ready in ${s} s` : ""}.`,
    };
  }
  const which = o.failed.map((f) => f.run ?? f.container).join(", ");
  const n = o.skipped.length;
  const why = [...new Set(o.skipped.map((s) => s.because))].join(", ");
  const left = n
    ? ` ${o.skipped.map((s) => s.run).join(", ")} ${n === 1 ? "was" : "were"} left out, as ${n === 1 ? "it needs" : "they need"} ${why === "containers" ? "the containers" : why}.`
    : "";
  return { ok: false, text: `${name}: ${which} did not start.${left}` };
}

/** Joins the debugger to each service as soon as it has a port for it. */
function joinDebugger(g: Group): () => void {
  const had = new Set(g.runs.filter((r) => alive(runningOf(configOf(r)))).map((r) => r.run));
  const look = async () => {
    for (const r of g.runs) {
      const c = configOf(r);
      const now = runningOf(c);
      if (!c || had.has(r.run) || !alive(now) || !now?.debug_port) continue;
      had.add(r.run);
      const { attachWhenReady } = await import("../editor/debug");
      void attachWhenReady({ name: c.name, root: c.root, port: now.debug_port, run: c.run }).catch(
        (e) =>
          // One that ended is told with the group.
          alive(runningOf(c)) &&
          notify({ kind: "error", text: `The debugger could not join ${c.name}: ${message(e)}` }),
      );
    }
  };
  const timer = setInterval(() => void look(), 250);
  return () => {
    clearInterval(timer);
    void look();
  };
}

/** The last word on a group: a new start takes it away. */
const noted = new Map<string, number>();

export async function startGroup(run: string, debug = false, force = false): Promise<void> {
  const g = groupOf(run);
  if (!g || groupLives(groupConfig(g)).starting) return;
  if (!g.runs.length && !g.containers.length && !g.compose.length) return openGroups(run);
  say(run);
  pick(groupConfig(g));
  const old = noted.get(run);
  if (old) dismiss(old);
  for (const r of g.runs) delete lastFailure[r.run];
  setFailures((n) => n + 1);
  const done = debug ? joinDebugger(g) : undefined;
  const ask = () =>
    call<Outcome>(
      "run.group.start",
      { group: g.name, ws: g.ws, force, debug, suspend: debug },
      3_600_000,
    );
  try {
    // One after the other: each may run a build tool.
    const seen = new Set<string>();
    for (const r of g.runs) {
      const root = configs().find((c) => c.run === r.run)?.root;
      if (!root || seen.has(root)) continue;
      seen.add(root);
      await newLibraries(root, r.run);
      tellRun(r.run, "");
    }
    let o = await ask();
    // What the build tool has to tell first; then the ones left are started.
    const fixes = new Map(
      o.failed.flatMap((f) => {
        const fix = fixOf(f.error);
        return fix && f.run ? [[JSON.stringify(fix), { fix, run: f.run }] as const] : [];
      }),
    );
    if (fixes.size && !o.cancelled) {
      setReadying((l) => [...l, run]);
      for (const { fix, run: of } of fixes.values()) {
        if (!readying().includes(run)) break;
        tellRun(of, "Reading the libraries");
        // When it fails the next start says why.
        await repair(fix).catch(() => undefined);
        tellRun(of, "");
      }
      // Stopped meanwhile.
      if (!readying().includes(run)) return;
      setReadying((l) => l.filter((x) => x !== run));
      o = await ask();
    }
    await refreshRuns();
    if (o.cancelled) return;
    if (o.admission) {
      say(run, { much: o.admission, debug });
      openGroups(run);
      return;
    }
    for (const f of o.failed) if (f.run) lastFailure[f.run] = f.error;
    say(run, {
      containers: boxesToldOf(o.failed),
    });
    setFailures((n) => n + 1);
    const told = toldOf(g.name, o);
    const id = notify({
      kind: told.ok ? "success" : "error",
      text: told.text,
      ...(told.ok ? {} : { actions: [{ label: "Show", run: () => openGroups(run) }] }),
    });
    noted.set(run, id);
  } catch (e) {
    notify({ kind: "error", text: `${g.name} did not start: ${message(e)}` });
  } finally {
    done?.();
    setReadying((l) => l.filter((x) => x !== run));
    void refreshRuns().catch(() => undefined);
  }
}

export async function stopGroup(run: string): Promise<void> {
  const g = groupOf(run);
  if (!g) return;
  setReadying((l) => l.filter((x) => x !== run));
  try {
    const r = await call<{ kept: { run?: string; container?: string; for: string }[] }>(
      "run.group.stop",
      { group: g.name, ws: g.ws },
      180_000,
    );
    const first = r.kept[0];
    if (first)
      notify({
        kind: "info",
        text: `${r.kept.map((k) => k.run ?? k.container).join(", ")} still run${r.kept.length === 1 ? "s" : ""}: ${first.for} uses ${r.kept.length === 1 ? "it" : "them"}.`,
      });
  } catch (e) {
    notify({ kind: "error", text: `${g.name} could not be stopped: ${message(e)}` });
  } finally {
    void refreshRuns().catch(() => undefined);
  }
}

/** Frees memory as proposed, then starts the group. */
export async function makeRoom(run: string, much: TooMuch, debug: boolean) {
  try {
    for (const p of much.proposals) await call("run.freeze", { run: p.run }, 90_000);
    await refreshRuns();
    await startGroup(run, debug);
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

/** Ends it to have its memory back; `resume` starts it as it was. */
export async function freeze(c: Config) {
  try {
    await call("run.freeze", { run: c.run }, 90_000);
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
  await refreshRuns().catch(() => undefined);
}
export async function resume(c: Config, force = false): Promise<void> {
  try {
    const r = await call<{ admission?: string; budget_mb?: number }>(
      "run.thaw",
      { run: c.run, force },
      300_000,
    );
    if (r.admission)
      notify({
        kind: "info",
        text: `${c.name} was not started: running applications would need more than the ${r.budget_mb} MB kept for them.`,
        actions: [{ label: "Start anyway", run: () => void resume(c, true) }],
      });
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
  await refreshRuns().catch(() => undefined);
}

/** Keeps a group; `was` is the name it had. */
export async function saveGroup(g: Group, was?: string): Promise<string> {
  const { name, ws, containers, compose } = g;
  const runs = g.runs.filter((r) => !r.needed).map((r) => r.name);
  await call("run.group.save", { group: { name, ws, runs, containers, compose }, was });
  await refreshRuns();
  return groupConfig(g).run;
}
export async function removeGroup(g: Group) {
  await call("run.group.remove", { group: g.name, ws: g.ws });
  await refreshRuns();
}
/** A run setting has a new name: groups keep it under that name. */
export async function renamedIn(before: string, after: string) {
  for (const g of groups().filter((x) => x.saved && x.runs.some((r) => r.name === before)))
    await saveGroup({
      ...g,
      runs: g.runs.map((r) => (r.name === before ? { ...r, name: after } : r)),
    });
}
export function freeGroupName(want: string): string {
  const taken = new Set(groups().map((g) => g.name));
  let name = want;
  for (let n = 2; taken.has(name); n++) name = `${want} ${n}`;
  return name;
}
