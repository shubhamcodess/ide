/** The JVMs that run on this computer, for the debugger to join one (ADR-0072). */

import { createSignal } from "solid-js";
import { copyText } from "../editor/gitActions";
import { ago } from "./estate";
import { openView } from "./layout";
import { notify } from "./notify";
import { openPicker, type PickItem, picker } from "./palette";
import { holds } from "./places";
import { call } from "./rpc";
import { configs, message, repoHere, repoName, runningOf, runs, start } from "./running";
import { has } from "./wild";

export interface Jvm {
  pid: number;
  /** Main class or the name of its jar. */
  name: string;
  up_ms: number | null;
  debug: "ready" | "which" | "asleep" | "taken" | "off";
  port: number | null;
  /** Where it may wait for the debugger, when it does not say; likeliest first. */
  ports?: number[];
  root: string | null;
  tool: boolean;
  run: string | null;
}
/** What the rows need besides the JVMs. */
export interface Around {
  /** The project whose code is used for one of unknown origin. */
  here: string;
  /** Names of our runs. */
  names: Record<string, string>;
  /** Debugging goes on here with this one. */
  joined: (j: Jvm) => boolean;
}
export interface Row extends Omit<PickItem, "run"> {
  jvm?: Jvm;
  port?: number;
}

export const READY = "Can be joined";
const BUSY = "Being debugged";
const OFF = "Started without a debugger";
const TOOLS = "Build tools and IDEs";
export const OPTION =
  "-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:5005";

/** `shop.till.TillKt` is known as `TillKt`; a name without a class stays whole. */
export const shortName = (j: Jvm) => {
  const last = j.name.split(".").pop() ?? j.name;
  return /^[A-Z]/.test(last) ? last : j.name;
};

const groupOf = (j: Jvm, here: boolean) =>
  here || j.debug === "taken" ? BUSY : j.debug !== "off" ? READY : j.tool ? TOOLS : OFF;
const ORDER = [READY, BUSY, OFF, TOOLS];

/** The rows for what was typed: a port, or a part of a name, a project or a process id. */
export function rowsOf(jvms: Jvm[] | null, typed: string, a: Around, now = Date.now()): Row[] {
  const q = typed.trim().toLowerCase();
  const port = /^\d+$/.test(q) ? Number(q) : 0;
  const rows: Row[] = [];
  if (port > 0 && port < 65536)
    rows.push({
      id: "port",
      label: `Port ${port} on this computer`,
      description: a.here ? `with the code of ${repoName(a.here)}` : "",
      port,
    });
  if (!jvms) return [...rows, { id: "wait", label: "Looking for running JVMs…", disabled: true }];
  const shown = jvms
    .map((j) => ({ j, name: a.names[j.run ?? ""] ?? shortName(j), group: groupOf(j, a.joined(j)) }))
    .filter(({ j, name, group }) => {
      // What one works with, not on, comes when it is asked for.
      if (!q) return group !== TOOLS;
      return [name, j.name, j.root ? repoName(j.root) : "", `${j.port ?? ""}`, `${j.pid}`].some(
        (t) => has(t.toLowerCase(), q),
      );
    })
    .sort(
      (x, y) =>
        ORDER.indexOf(x.group) - ORDER.indexOf(y.group) ||
        Number(y.j.root === a.here) - Number(x.j.root === a.here) ||
        Number(!!y.j.root) - Number(!!x.j.root),
    );
  for (const { j, name, group } of shown) {
    const mine = a.joined(j);
    rows.push({
      id: `jvm-${j.pid}`,
      label: name,
      group,
      description: [
        j.root ? repoName(j.root) : "",
        j.debug === "ready" || (j.debug === "taken" && j.port) ? `port ${j.port}` : "",
        j.debug === "asleep" && !mine ? "opens its port when asked" : "",
        mine ? "here" : j.debug === "taken" ? "by another debugger" : "",
        j.up_ms == null ? "" : `started ${ago((now - j.up_ms) / 1000, now)}`,
        `process ${j.pid}`,
      ]
        .filter(Boolean)
        .join(", "),
      disabled: j.debug === "taken" && !mine,
      jvm: j,
    });
  }
  if (!rows.length)
    rows.push({
      id: "none",
      label: q ? "No running JVM has this name" : "No JVM runs on this computer",
      disabled: true,
    });
  return rows;
}

const [found, setFound] = createSignal<Jvm[] | null>(null);
const EVERY_MS = 3000;

/** The projects one of them may be from. */
export const roots = () => [
  ...new Set(
    [
      repoHere()?.root,
      ...configs().map((c) => c.root),
      ...(holds()?.projects ?? []).map((p) => p.path),
    ].filter((r): r is string => !!r),
  ),
];

const debug = () => import("../editor/debug");
/** Which process a session debugs, where its port does not tell. */
const pids: Record<string, number> = {};
const SLOW_MS = 1200;
/** A port of the application itself says nothing to a debugger. */
const GUESS_MS = 1500;

async function sessionOf(): Promise<(j: Jvm) => string | undefined> {
  const { sessions } = await debug();
  return (j) =>
    Object.values(sessions).find(
      (s) => s.state !== "ended" && (pids[s.id] === j.pid || (!!j.port && s.port === j.port)),
    )?.id;
}

async function join(name: string, root: string | null, ports: number[], j?: Jvm) {
  const code = root ?? repoHere()?.root;
  if (!code) return notify({ kind: "info", text: "Open a file of the application first." });
  const { attach } = await debug();
  let last: unknown = "it opened no port";
  const slow = setTimeout(
    () =>
      notify({
        kind: "info",
        text: `Attaching the debugger to ${name}. The first time takes longer.`,
      }),
    SLOW_MS,
  );
  try {
    for (const port of ports) {
      try {
        const id = await attach({
          name,
          root: code,
          port,
          run: j?.run ?? undefined,
          timeout: ports.length > 1 ? GUESS_MS : undefined,
        });
        if (j) pids[id] = j.pid;
        return;
      } catch (e) {
        last = e;
      }
    }
  } finally {
    clearTimeout(slow);
  }
  notify({ kind: "error", text: `The debugger could not attach: ${message(last)}` });
}

/** Started without a debugger, it can only be started again with one. */
function tellHow(name: string, j: Jvm) {
  const c = configs().find((x) => x.run === j.run);
  if (c && runningOf(c))
    return notify({
      kind: "info",
      text: `${name} was started without a debugger.`,
      actions: [{ label: "Start it again with one", run: () => void start(c, true) }],
    });
  notify({
    kind: "info",
    text: `${name} was started without a debugger, and Java takes none later. Start it again with this option.`,
    actions: [{ label: "Copy the option", run: () => void copyText(OPTION, "the option") }],
  });
}

async function choose(r: Row) {
  if (r.port) return join(`port ${r.port}`, null, [r.port]);
  const j = r.jvm;
  if (!j) return;
  const mine = (await sessionOf())(j);
  if (mine) {
    (await debug()).setShown(mine);
    return openView("debugger", { singleton: true, where: "bottom" });
  }
  if (j.debug === "off") return tellHow(r.label, j);
  try {
    const ports =
      j.debug === "asleep"
        ? [(await call<{ port: number }>("run.process.debug", { pid: j.pid }, 20_000)).port]
        : j.port
          ? [j.port]
          : (j.ports ?? []);
    await join(r.label, j.root, ports, j);
  } catch (e) {
    notify({ kind: "error", text: `The debugger could not attach: ${message(e)}` });
  }
}

/** Joins a running application: one of a list that keeps up, or a port. */
export async function attachTo() {
  setFound(null);
  const session = await sessionOf();
  const items = (q: string): PickItem[] =>
    rowsOf(found(), q, {
      here: repoHere()?.root ?? "",
      names: Object.fromEntries(runs().map((r) => [r.run, r.name])),
      joined: (j) => !!session(j),
    }).map((r) => ({ ...r, run: () => void choose(r) }));
  openPicker({
    title: "Attach the debugger to a running application",
    placeholder: "Name, project or port",
    asTyped: true,
    items,
  });
  const open = () => picker()?.items === items;
  while (open()) {
    try {
      const r = await call<{ processes?: Jvm[] }>("run.processes", { roots: roots() }, 20_000);
      setFound(r.processes ?? []);
    } catch (e) {
      setFound((was) => was ?? []);
      if (open()) notify({ kind: "error", text: `The list could not be read: ${message(e)}` });
      return;
    }
    await new Promise((done) => setTimeout(done, EVERY_MS));
  }
}
