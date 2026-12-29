/** Clusters as the window needs them: connections, what is looked at, ports that are forwarded. */

import { createSignal } from "solid-js";
import { freeTitle } from "../editor/terminal";
import { askConfirm } from "./confirm";
import { type Pod, plainly, type Work } from "./kubeText";
import { openView, uid, ws } from "./layout";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";
import { has } from "./wild";

export interface Connection {
  name: string;
  context: string;
  namespace?: string;
  production: boolean;
  color?: string;
  /** A file of ours; without it the person's own is read. */
  kept?: string;
  files?: string;
  /** Fetches its file anew. */
  command?: string;
  server?: string;
  sign_in?: string;
  /** The program that signs in. */
  runs?: string;
  insecure?: boolean;
  /** The file or the context in it is gone. */
  missing: boolean;
  usual_namespace?: string;
}
export type Tab = "work" | "pods" | "network" | "config" | "limits" | "events" | "connections";
export const ALL = "*";

// --- which one is looked at -------------------------------------------------------

const [connections, setConnections] = createSignal<Connection[] | null>(null);

export { connections };
export const [tab, setTab] = createSignal<Tab>("work");

/** The last connection of each folder, and the last namespace of each connection. */
const LAST = "kube.last";
interface Last {
  at: Record<string, string>;
  in: Record<string, string>;
}
const readLast = (): Last => {
  try {
    const l = JSON.parse(localStorage.getItem(LAST) ?? "{}") as Partial<Last>;
    return { at: l.at ?? {}, in: l.in ?? {} };
  } catch {
    return { at: {}, in: {} };
  }
};
const [last, setLast] = createSignal(readLast());
const remember = (next: Last) => {
  setLast(next);
  localStorage.setItem(LAST, JSON.stringify(next));
};
const place = () => ws()?.root ?? "";

export const current = (): Connection | undefined =>
  connections()?.find((c) => c.name === last().at[place()]) ?? connections()?.[0];
export const namespaceOf = (c: Connection) =>
  last().in[c.name] || c.namespace || c.usual_namespace || "default";
export const choose = (name: string) =>
  remember({ ...last(), at: { ...last().at, [place()]: name } });
export const chooseNamespace = (c: Connection, namespace: string) =>
  remember({ ...last(), in: { ...last().in, [c.name]: namespace } });

export async function refreshConnections() {
  const r = await call<{ connections: Connection[] }>("kube.list", {});
  setConnections(r.connections);
}

export const ask = <T>(c: Connection, command: string, params: object = {}, timeoutMs = 75_000) =>
  call<T>(command, { connection: c.name, namespace: namespaceOf(c), ...params }, timeoutMs);

export const openKube = (at?: Tab) => {
  if (at) setTab(at);
  openView("kube", { singleton: true, where: "bottom" });
};
export const said = (e: unknown) => plainly(e).text;
const failed = (e: unknown) => notify({ kind: "error", text: said(e) });

/** Goes to a connection in two keys. */
export async function connect() {
  try {
    if (!connections()) await refreshConnections();
  } catch (e) {
    return failed(e);
  }
  const add = {
    id: "+",
    label: "Add a connection…",
    icon: "plus" as const,
    run: () => void import("../views/kubeConnections").then((v) => v.addConnection()),
  };
  openPicker({
    title: "Connect to a cluster",
    placeholder: "Name of a connection",
    items: () => [
      ...(connections() ?? []).map((c) => ({
        id: c.name,
        label: c.name,
        description: [c.production ? "production" : "", namespaceOf(c)].filter(Boolean).join(", "),
        icon: "cluster" as const,
        run: () => {
          choose(c.name);
          openKube("work");
        },
      })),
      add,
    ],
  });
}

/** Chooses the namespace; one that is not listed can be typed. */
export async function pickNamespace(c = current()) {
  if (!c) return openKube("connections");
  let names: string[] = [];
  let hint = "Namespace";
  try {
    const r = await ask<{ namespaces: string[]; forbidden?: boolean }>(c, "kube.namespaces");
    names = r.namespaces;
    if (r.forbidden) hint = "You may not list them; type its name";
  } catch (e) {
    return failed(e);
  }
  const go = (n: string) => () => chooseNamespace(c, n);
  openPicker({
    title: `Namespaces of ${c.name}`,
    placeholder: hint,
    asTyped: true,
    items: (q) => {
      const want = q.trim().toLowerCase();
      const fits = names.filter((n) => has(n, want));
      return [
        ...(!want ? [{ id: ALL, label: "All namespaces", run: go(ALL) }] : []),
        ...fits.map((n) => ({ id: n, label: n, run: go(n) })),
        ...(want && !names.includes(want)
          ? [{ id: `=${want}`, label: `Go to ${want}`, run: go(want) }]
          : []),
      ];
    },
  });
}

/** A terminal whose kubectl means this cluster and this namespace. */
export async function openShell(
  c: Connection,
  run = "",
  namespace = namespaceOf(c),
  title = c.name,
) {
  try {
    const s = await call<{ env: Record<string, string> }>("kube.shell", {
      connection: c.name,
      namespace,
    });
    openView("terminal", {
      where: "bottom",
      props: {
        title: freeTitle(title),
        key: uid(),
        env: JSON.stringify(s.env),
        ...(run ? { run } : {}),
      },
    });
  } catch (e) {
    failed(e);
  }
}

// --- what runs --------------------------------------------------------------------

export interface Overview {
  rev: number;
  pods: Pod[];
  work: Work[];
  /** Thousandths of a core and bytes, by name; nothing when the cluster measures nothing. */
  uses: Record<string, [number, number]> | null;
  notes: string[];
  error: string | null;
}

export interface Forward {
  id: number;
  connection: string;
  production: boolean;
  namespace: string;
  kind: string;
  name: string;
  port: number;
  local: number;
  is: "on" | "again" | "ended";
  why: string;
}
const [forwards, setForwards] = createSignal<Forward[]>([]);

export { forwards };
export async function refreshForwards() {
  const { forwards: now } = await call<{ forwards: Forward[] }>("kube.forwards", {});
  if (JSON.stringify(now) !== JSON.stringify(forwards())) setForwards(now);
}
export const forwardsOf = (t: { kind: string; name: string; namespace: string }) =>
  forwards().filter(
    (f) =>
      f.connection === current()?.name &&
      f.kind === t.kind &&
      f.name === t.name &&
      f.namespace === t.namespace,
  );

export async function forward(
  c: Connection,
  t: { kind: string; name: string; namespace: string },
  port: number,
  local?: number,
): Promise<number | null> {
  try {
    const r = await ask<{ local: number }>(c, "kube.forward", {
      kind: t.kind,
      name: t.name,
      namespace: t.namespace,
      port,
      local,
    });
    await refreshForwards();
    return r.local;
  } catch (e) {
    failed(e);
    return null;
  }
}
export async function stopForward(id: number) {
  await call("kube.forward.stop", { id }).catch(failed);
  await refreshForwards().catch(() => undefined);
}

/** Forwards the port the JVM of a pod waits on, and attaches there. */
export async function attachTo(c: Connection, p: Pod, root: string) {
  const box = p.containers.find((x) => x.debug && x.state === "runs");
  if (!box?.debug)
    return notify({
      kind: "info",
      text: `${p.name} waits for no debugger. Its container needs this variable.`,
      actions: [
        {
          label: "Copy the variable",
          run: () =>
            void import("../editor/fileActions").then((f) =>
              f.copyText(
                "JAVA_TOOL_OPTIONS=-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005",
                "Variable copied",
              ),
            ),
        },
      ],
    });
  if (!root) return notify({ kind: "info", text: "Open a file of the application first." });
  if (
    c.production &&
    !(await askConfirm({
      title: `Debug in production, ${c.name}?`,
      body: "While it stands at a breakpoint, this pod answers nobody.",
      action: "Attach",
    }))
  )
    return;
  const port = await forward(c, { kind: "Pod", name: p.name, namespace: p.namespace }, box.debug);
  if (!port) return;
  try {
    await (await import("../editor/debug")).attach({ name: p.name, root, port });
  } catch (e) {
    notify({
      kind: "error",
      text: `The debugger could not attach: ${e instanceof Error ? e.message : e}`,
    });
  }
}
