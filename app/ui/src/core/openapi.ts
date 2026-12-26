/** Requests out of an OpenAPI description: one to send, or all of them as a `.http` file. */
import { goTo } from "../editor/goto";
import { askConfirm } from "./confirm";
import { front, newRequest, runOf, targets } from "./http";
import { toHttp } from "./httpFile";
import type { Req } from "./httpText";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { type PickedFile, pickFile } from "./pickFile";
import { call } from "./rpc";
import { message, refreshRuns } from "./running";

export interface Operation {
  path: string;
  tag: string;
  summary: string;
  deprecated: boolean;
  request: Req;
}
export interface Description {
  title: string;
  servers: string[];
  prefix: string;
  operations: Operation[];
}
const wholeOf = (f: PickedFile) => `${f.root.replace(/[\\/]+$/, "")}/${f.path}`;
const said = (e: unknown) => notify({ kind: "error", text: message(e) });

export const describeApi = (from: { path?: string; text?: string; base?: string }) =>
  call<Description>("requests.openapi", from, 60_000);

/** Where they go: the application of this folder, the server of the description, or this computer. */
export function serverOf(d: Description, file?: string): { run: string; base: string } {
  const run = file ? runOf(file)?.run : undefined;
  if (run) return { run, base: d.prefix };
  return { run: "", base: d.servers[0] ?? `http://localhost:8080${d.prefix}` };
}
export function openOperation(o: Operation, to: { run: string; base: string }) {
  const url = to.base + o.request.url;
  newRequest({ ...o.request, url, run: to.run, name: "" });
  front();
}

/** One of its operations, by a word of it. */
export function pickOperation(d: Description, to: { run: string; base: string }) {
  if (!d.operations.length)
    return notify({ kind: "info", text: "This description has no operations." });
  openPicker({
    title: d.title || "Operations",
    placeholder: "Path or words of an operation",
    items: () =>
      d.operations.map((o, n) => ({
        id: String(n),
        label: `${o.request.method} ${o.path}`,
        description: `${o.deprecated ? "deprecated  " : ""}${o.summary}`,
        ...(o.tag ? { group: o.tag } : {}),
        run: () => openOperation(o, to),
      })),
  });
}
const loaded = (f: PickedFile) =>
  refreshRuns()
    .catch(() => undefined)
    .then(() => describeApi({ path: wholeOf(f) }));

/** Asks for a file of the project. */
export const fromFile = () =>
  void pickFile(
    ["openapi", "swagger", "api-docs"],
    "No file here has openapi, swagger or api-docs in its name.",
    (f) =>
      void loaded(f)
        .then((d) => pickOperation(d, serverOf(d, wholeOf(f))))
        .catch(said),
  );
/** Asks a running application for its own description. */
export async function fromApp(run: string) {
  const t = targets().find((x) => x.run === run);
  if (!t) return;
  try {
    const d = await describeApi({ base: `http://localhost:${t.port}` });
    pickOperation(d, { run, base: d.prefix });
  } catch (e) {
    said(e);
  }
}

/** All of them as a file has them. */
export function asFile(d: Description, base: string): string {
  const name = d.title ? `# ${d.title.replace(/\s+/g, " ")}\n` : "";
  const list = d.operations.map((o) =>
    toHttp(o.request, "{{baseUrl}}", (o.summary || o.request.name).replace(/\s+/g, " ")),
  );
  return `${name}@baseUrl = ${base}\n\n${list.join("\n")}`;
}
/** Writes it beside the description. */
export async function writeFile(f: PickedFile, d: Description, more: { all?: Operation[] } = {}) {
  const path = f.path.replace(/(\.[^./\\]+)?$/, ".http");
  const to = serverOf(d);
  const port = targets().find((t) => t.run === runOf(wholeOf(f))?.run)?.port;
  const base = port ? `http://localhost:${port}${d.prefix}` : to.base;
  const text = asFile({ ...d, operations: more.all ?? d.operations }, base);
  try {
    const had = await call<{ text?: string | null }>("file.read", { root: f.root, path }).catch(
      () => null,
    );
    if (typeof had?.text === "string") {
      const yes = await askConfirm({
        title: `${path.replace(/^.*[\\/]/, "")} is there already`,
        body: "Its requests are replaced; the local history keeps them",
        action: "Write it anew",
      });
      if (!yes) return;
      await call("file.write", { root: f.root, path, text });
    } else await call("file.create", { root: f.root, path, text });
    goTo(f.root, path, 1);
  } catch (e) {
    said(e);
  }
}
