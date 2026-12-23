/** Places of the Spring side of the code (mod-spring), and going to them. */
import { state, ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { copyText } from "./fileActions";
import { goTo } from "./goto";
import { withWork } from "./state";

export interface Place {
  root: string;
  path: string;
  /** 0-based, UTF-16. */
  line: number;
  col: number;
  label: string;
  detail: string;
}
export type Kind = "server" | "client" | "call" | "listener" | "event" | "producer" | "schedule";
export interface Meeting {
  method: string;
  path: string;
  kind: Kind;
}
export interface Endpoint extends Meeting {
  handler: string;
  service: string | null;
  module: string;
  port: number;
  place: Place;
}
export interface Bean {
  name: string;
  type: string;
  kind: string;
  module: string;
  profiles: string[];
  conditional: boolean;
  /** How many places it goes to. */
  uses: number;
  place: Place;
}
export interface ConfigFile {
  path: string;
  profiles: string[];
  module: string | null;
  keys: number;
}
export interface Project {
  dir: string;
  boot: string | null;
  modules: string[];
  /** The build's libraries are known: their settings can be checked. */
  libraries: boolean;
  beans: Bean[];
  endpoints: Endpoint[];
  configs: ConfigFile[];
  profiles: string[];
}

export const KIND_WORD: Record<Kind, string> = {
  server: "endpoint",
  client: "client",
  call: "call",
  listener: "listener",
  event: "event",
  producer: "sends",
  schedule: "schedule",
};

export const say = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const openPlace = (p: Pick<Place, "root" | "path" | "line" | "col">) =>
  goTo(p.root, p.path, p.line + 1, p.col + 1);

export const readModel = (root: string) =>
  call<{ projects: Project[] }>("spring.model", { root }, 120_000).then((r) => r.projects);

/** Every folder open as a workspace, the one on screen first. */
const roots = () => [
  ...new Set([ws()?.root, ...state.workspaces.map((w) => w.root)].filter((r) => r !== undefined)),
];

const LISTED = 24;
export const rows = (list: Place[]): MenuEntry[] => [
  ...list.slice(0, LISTED).map((p) => ({
    label: p.label,
    code: p.label,
    meta: `${p.path.split("/").pop()}:${p.line + 1}`,
    run: () => openPlace(p),
  })),
  ...(list.length > LISTED
    ? [
        {
          label: `All ${list.length}…`,
          run: () =>
            openPicker({
              title: "Places",
              placeholder: "Filter by name or file",
              items: () =>
                list.map((p) => ({
                  id: `${p.root}/${p.path}:${p.line}:${p.col}`,
                  label: p.label,
                  description: `${p.path}:${p.line + 1}`,
                  run: () => openPlace(p),
                })),
            }),
        },
      ]
    : []),
];

/** The other side of an endpoint, a call or a topic, in every open repository but this one. */
export async function elsewhere(m: Meeting, own: Place[]): Promise<Place[] | null> {
  const found = await withWork(
    `Looking for ${m.path} in your repositories`,
    call<{ places: Place[] }>("spring.across", { roots: roots(), endpoint: m }, 120_000),
  );
  if (!found) return null;
  const key = (p: Place) => `${p.root}/${p.path}:${p.line}`;
  const had = new Set(own.map(key));
  return found.places.filter((p) => !had.has(key(p)) && had.add(key(p)));
}

/** Looks in the other repositories, then shows what is there: one is opened, several are listed. */
export async function showElsewhere(m: Meeting, own: Place[], at: { x: number; y: number }) {
  try {
    const list = await elsewhere(m, own);
    if (!list) return;
    const only = list.length === 1 && !own.length ? list[0] : undefined;
    if (only) return openPlace(only);
    if (!list.length)
      return notify({
        kind: "info",
        text: `No ${own.length ? "other " : ""}repository of the open workspaces has the other side of ${m.method} ${m.path}.`,
      });
    openContextMenu(at.x, at.y, [{ heading: true, label: "In your repositories" }, ...rows(list)]);
  } catch (e) {
    notify({ kind: "error", text: say(e) });
  }
}

/** What a shell needs to call an endpoint; a value to fill in stays in braces. */
export function curlOf(m: Meeting, port: number): string {
  const method = m.method === "ANY" || !m.method ? "GET" : m.method;
  const quote = (s: string) => `'${s.replace(/'/g, "'\\''")}'`;
  const body = /^(POST|PUT|PATCH)$/.test(method)
    ? " -H 'Content-Type: application/json' -d '{}'"
    : "";
  const path = m.path.startsWith("/") ? m.path : `/${m.path}`;
  // Braces are a pattern to curl unless it is told not to look.
  const glob = /[{}[\]]/.test(path) ? " -g" : "";
  return `curl${glob} -X ${method}${body} ${quote(`http://localhost:${port}${path}`)}`;
}
export const copyCurl = (m: Meeting, port: number) => copyText(curlOf(m, port), "Copied as curl");

/** Endpoints of the workspace by path, as one types (IntelliJ: Go to URL). */
export async function goToEndpoint() {
  const root = ws()?.root;
  if (!root) return;
  let list: { dir: string; e: Endpoint }[] = [];
  try {
    const found = await withWork("Reading the endpoints", readModel(root));
    list = (found ?? []).flatMap((p) => p.endpoints.map((e) => ({ dir: p.dir, e })));
  } catch (e) {
    return notify({ kind: "error", text: say(e) });
  }
  if (!list.length)
    return notify({ kind: "info", text: "No Spring endpoint is in this workspace." });
  // What answers comes before what calls.
  list.sort((a, b) => Number(a.e.kind !== "server") - Number(b.e.kind !== "server"));
  openPicker({
    title: "Go to endpoint",
    placeholder: "A path, a topic or a handler",
    items: () =>
      list.map(({ dir, e }) => ({
        id: `${e.place.path}:${e.place.line}:${e.method}`,
        label: `${e.method} ${e.path}`.trim(),
        description: [KIND_WORD[e.kind], e.handler].filter(Boolean).join("  "),
        group: dir || e.module,
        run: () => openPlace(e.place),
      })),
  });
}
