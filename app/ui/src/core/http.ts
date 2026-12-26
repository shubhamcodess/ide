/**
 * The requests of the open place: those that are kept, those sent before, the
 * environments, and what is being written. Secrets that are kept never come
 * here; `(kept)` stands for them, and `from` says to the daemon whose they are.
 */
import { createEffect, createRoot, createSignal } from "solid-js";
import { createStore, produce, reconcile, unwrap } from "solid-js/store";
import { debugging } from "../editor/debug";
import { copyText } from "../editor/gitActions";
import { blank, KEPT, type Req, toCurl } from "./httpText";
import { openView, ws } from "./layout";
import { notify } from "./notify";
import { call } from "./rpc";
import { alive, configs, message, refreshRuns, runs } from "./running";

export interface Answer {
  status: number;
  reason?: string | null;
  headers: [string, string][];
  /** Where it was sent on to. */
  went?: string | null;
  body: string;
  binary: boolean;
  cut: boolean;
  bytes: number;
  ms: number;
  sent: string;
}
export interface Sent {
  id: string;
  at_ms: number;
  request: Req;
  to: string;
  status?: number | null;
  ms: number;
  short?: boolean;
}
export interface Env {
  id: string;
  name: string;
  place: string;
  vars: { name: string; value: string; secret: boolean }[];
}
/** What a request brings along from the file it is written in. */
export interface FromFile {
  /** The file and the line, to go back to it. */
  root: string;
  path: string;
  line: number;
  title: string;
  vars: [string, string][];
  /** The environment beside the file; one that is chosen in the window takes its place. */
  env?: { name: string; vars: [string, string][]; secret: string[] };
}
/** A request that is open, with what came back. */
export interface Draft {
  key: string;
  req: Req;
  /** As it was opened or sent last, to tell whether it was changed. */
  was: string;
  /** Whose secrets `(kept)` stands for. */
  from: string;
  answer?: Answer;
  failed?: string;
  /** Since when it is on its way. */
  since?: number;
  /** What the daemon calls it by meanwhile. */
  ticket?: string;
  file?: FromFile;
}
/** The longest a timer can be. */
const FOREVER_MS = 2 ** 31 - 1;

interface Lists {
  place: string;
  kept: Req[];
  envs: Env[];
  sent: Sent[];
}
const NONE: Lists = { place: "", kept: [], envs: [], sent: [] };
export const [lists, setLists] = createStore<Lists>({ ...NONE });
const [drafts, setDrafts] = createStore<Record<string, Draft>>({});
const [open, setOpen] = createStore<Record<string, string>>({});
const [envs, setEnvs] = createStore<Record<string, string>>({});
/** The environment that is being changed. */
export const [envOpen, setEnvOpen] = createSignal<Env | null>(null);
/** Answers of this session, so that one can go back to them. */
const answers = new Map<string, Answer>();
const ANSWERS = 20;

export const placeNow = () => ws()?.root ?? "";
let turn = 0;
export async function refreshRequests() {
  const place = placeNow();
  const mine = ++turn;
  const r = await call<Omit<Lists, "place">>("requests.list", { place });
  if (mine === turn) setLists(reconcile({ ...r, place }, { key: "id" }));
}
const said = (e: unknown) => notify({ kind: "error", text: message(e) });

// --- which one is open ----------------------------------------------------------

const plain = <T>(v: T): T => structuredClone(unwrap(v));
const print = (r: Req) => JSON.stringify(unwrap(r));
export const changed = (d: Draft) => JSON.stringify(d.req) !== d.was;
export const current = (): Draft | undefined => drafts[open[placeNow()] ?? ""];
export const isOpen = (key: string) => open[placeNow()] === key;
/** Written and never sent or kept. */
export const unsaved = () =>
  Object.values(drafts).filter(
    (d) => !d.key.startsWith("r:") && d.req.place === placeNow() && changed(d),
  );

export const openDraft = (key: string) => show(key, () => ({ req: blank(), from: "" }));

/** Opens a request of a file as the file has it now. */
export function openFromFile(key: string, req: Req, file: FromFile, came?: Partial<Draft>) {
  setDrafts(
    produce((all) => {
      delete all[key];
    }),
  );
  show(key, () => ({ req: { ...req, place: placeNow() }, from: "", file, ...came }));
}
/** What the file has for its names; those of the environment only while no other is chosen. */
export const fileVars = (f?: FromFile, secret = true): [string, string][] =>
  !f
    ? []
    : [
        ...(envNow()
          ? []
          : (f.env?.vars ?? []).filter(([n]) => secret || !f.env?.secret.includes(n))),
        ...f.vars,
      ];

let count = 0;
function show(key: string, make: () => Omit<Draft, "key" | "was">) {
  const place = placeNow();
  const before = open[place];
  if (!drafts[key]) {
    const d = make();
    setDrafts(key, { ...d, key, was: print(d.req) });
  }
  setOpen(place, key);
  const old = before && before !== key ? drafts[before] : undefined;
  // What was only looked at is not kept; an answer that is awaited is.
  if (old && !changed(old) && !old.since)
    setDrafts(
      produce((all) => {
        delete all[old.key];
      }),
    );
}
/** A new one: to the application that runs, if there is one. */
export function newRequest(more: Partial<Req> = {}) {
  const live = targets()[0];
  const req = blank({
    place: placeNow(),
    run: more.url === undefined ? (live?.run ?? "") : "",
    url: live ? "/" : "http://localhost:8080/",
    ...more,
  });
  show(`n${++count}`, () => ({ req, from: "" }));
}
export const openKept = (r: Req) =>
  show(`r:${r.id}`, () => ({ req: plain(r), from: r.id, answer: lastOf(r) }));
/** The answer it got last in this session. */
const lastOf = (r: Req) => {
  const s = lists.sent.find((x) => x.request.id === r.id);
  return s && answers.get(s.id);
};
export function openSent(s: Sent) {
  show(`s:${s.id}`, () => ({
    // A copy: what is kept does not change by looking at what was sent.
    req: { ...plain(s.request), id: "", name: "", group: "" },
    from: s.id,
    answer: answers.get(s.id),
    failed: answers.has(s.id)
      ? undefined
      : s.short
        ? "Its body was too long to keep. Put it in again before sending."
        : undefined,
  }));
}
export function edit(change: (r: Req) => void) {
  const d = current();
  if (d) setDrafts(d.key, "req", produce(change));
}
export function dropDraft(key: string) {
  setDrafts(
    produce((all) => {
      delete all[key];
    }),
  );
}

// --- where it goes --------------------------------------------------------------

/** Applications that run and have a port. */
export const targets = () =>
  runs().flatMap((r) => {
    const port = r.ports.http ?? Object.values(r.ports)[0];
    return alive(r) && port ? [{ run: r.run, name: r.name, port }] : [];
  });
export const baseOf = (r: Req) => {
  const t = r.run && targets().find((x) => x.run === r.run);
  return t ? `http://localhost:${t.port}` : "";
};
const localPart = /^https?:\/\/(?:localhost|127\.0\.0\.1)(?::(\d+))?(?=\/|\?|#|$)/i;

/** Another application, or none: then the address is written out. */
export function chooseTarget(run: string) {
  edit((r) => {
    if (run) {
      r.url = r.url.replace(/^(?:\w+:\/\/|\{\{[\w.-]+\}\})[^/?#]*/, "");
      if (!/^[/?]/.test(r.url)) r.url = `/${r.url}`;
    } else if (r.url.startsWith("/")) r.url = (baseOf(r) || "http://localhost:8080") + r.url;
    r.run = run;
  });
}
/** What is typed as the address; a whole one goes where it says. */
export function setAddress(url: string) {
  edit((r) => {
    r.url = url;
    if (r.run && /^(\w+:\/\/|\{\{)/.test(url)) r.run = "";
  });
}

const ENV = "requests.env.";
/** The environment chosen in this place. */
export const envNow = () => {
  const place = placeNow();
  const id = envs[place] ?? localStorage.getItem(ENV + place) ?? "";
  return lists.envs.find((e) => e.id === id);
};
export function chooseEnv(id: string) {
  setEnvs(placeNow(), id);
  localStorage.setItem(ENV + placeNow(), id);
}

// --- what is done with it -------------------------------------------------------

export async function send(which?: string): Promise<Answer | undefined> {
  const d = which ? drafts[which] : current();
  if (!d || d.since) return;
  const req = plain(d.req);
  const { key, from } = d;
  let came: Answer | undefined;
  const since = Date.now();
  if (req.run && req.url.startsWith("/") && !baseOf(req)) {
    await refreshRuns().catch(() => undefined);
    if (!baseOf(req)) {
      const name = configs().find((c) => c.run === req.run)?.name ?? req.run;
      setDrafts(key, {
        answer: undefined,
        failed: `${name} does not run. Start it, or choose where this goes.`,
      });
      return;
    }
  }
  const ticket = `${key}/${since}`;
  setDrafts(key, { since, ticket, failed: undefined });
  const unhurried = debugging();
  // Debugged only after it was sent: from then on it has all the time too.
  const follow = createRoot((end) => {
    createEffect(() => {
      if (!unhurried && debugging())
        void call("requests.wait", { id: ticket }).catch(() => undefined);
    });
    return end;
  });
  const mine = () => drafts[key]?.since === since;
  try {
    const answer = await call<Answer>(
      "requests.send",
      {
        request: req,
        base: baseOf(req),
        env: envNow()?.id ?? "",
        from,
        ticket,
        unhurried,
        ...(d.file ? { vars: plain(fileVars(d.file)) } : {}),
      },
      // How long it may take is for the daemon to say.
      FOREVER_MS,
    );
    came = answer;
    answers.set(answer.sent, answer);
    const oldest = answers.keys().next().value;
    if (answers.size > ANSWERS && oldest !== undefined) answers.delete(oldest);
    if (mine()) {
      setDrafts(key, { answer, since: undefined });
      // It is in the list of what was sent now; a kept one stays changed until it is saved.
      if (!key.startsWith("r:")) setDrafts(key, "was", JSON.stringify(req));
    }
  } catch (e) {
    if (mine()) setDrafts(key, { answer: undefined, failed: message(e), since: undefined });
  } finally {
    follow();
  }
  await refreshRequests().catch(() => undefined);
  return came;
}
/** Why it got no answer. */
export const failedOf = (key: string) => drafts[key]?.failed;
/** Waits no longer; the connection is closed. */
export const giveUp = () => {
  const d = current();
  if (d?.ticket) void call("requests.stop", { id: d.ticket }).catch(() => undefined);
  if (d) setDrafts(d.key, { since: undefined, failed: "You stopped waiting for the answer." });
};

/** Keeps it: under its name, or under a new one. */
export async function save(as?: { name: string; group: string }): Promise<boolean> {
  const d = current();
  if (!d) return false;
  const request = plain(d.req);
  if (as) Object.assign(request, as, { id: "" });
  try {
    const { request: r } = await call<{ request: Req }>("requests.save", {
      request,
      from: d.from,
    });
    const key = `r:${r.id}`;
    const { answer, failed } = d;
    setDrafts(key, { key, req: r, was: JSON.stringify(r), from: r.id, answer, failed });
    setOpen(placeNow(), key);
    if (d.key !== key) dropDraft(d.key);
    await refreshRequests();
    return true;
  } catch (e) {
    said(e);
    return false;
  }
}
/** Changes the name or the group of kept ones. */
export async function rearrange(list: Req[], change: Partial<Pick<Req, "name" | "group">>) {
  try {
    for (const one of list) {
      const r = { ...plain(one), ...change };
      await call("requests.save", { request: r, from: r.id });
      const d = drafts[`r:${r.id}`];
      if (d) {
        const was = { ...(JSON.parse(d.was) as Req), ...change };
        setDrafts(d.key, "req", change);
        setDrafts(d.key, "was", JSON.stringify(was));
      }
    }
    await refreshRequests();
  } catch (e) {
    said(e);
  }
}
export async function duplicate(r: Req) {
  try {
    const copy = { ...plain(r), id: "", name: `${r.name} copy` };
    const got = await call<{ request: Req }>("requests.save", { request: copy, from: r.id });
    await refreshRequests();
    openKept(got.request);
  } catch (e) {
    said(e);
  }
}
export async function remove(list: Req[]) {
  const ids = list.map((r) => r.id);
  try {
    await call("requests.remove", { ids });
    for (const id of ids) dropDraft(`r:${id}`);
    await refreshRequests();
    notify({
      kind: "info",
      text: list.length === 1 ? `${list[0]?.name} is removed.` : `${ids.length} requests removed.`,
      actions: [
        {
          label: "Undo",
          run: () => void call("requests.restore", { ids }).then(refreshRequests).catch(said),
        },
      ],
    });
  } catch (e) {
    said(e);
  }
}
export async function forget(id?: string) {
  await call("requests.forget", { place: placeNow(), id }).then(refreshRequests).catch(said);
}

export async function saveEnv(env: Env): Promise<boolean> {
  try {
    const r = await call<{ env: Env }>("requests.env.save", { env: { ...env, place: placeNow() } });
    await refreshRequests();
    chooseEnv(r.env.id);
    return true;
  } catch (e) {
    said(e);
    return false;
  }
}
export async function removeEnv(id: string) {
  await call("requests.env.remove", { id }).then(refreshRequests).catch(said);
}

export function copyCurl(r: Req, file?: FromFile) {
  const vars = Object.fromEntries([
    ...(envNow()?.vars ?? []).filter((v) => !v.secret).map((v) => [v.name, v.value]),
    ...fileVars(file, false),
  ]) as Record<string, string>;
  // Those of a file may be made of each other.
  for (let n = 0; n < 5; n++)
    for (const k of Object.keys(vars))
      vars[k] = (vars[k] ?? "").replace(/\{\{\s*([\w.-]+)\s*\}\}/g, (all, x: string) =>
        x === k ? all : (vars[x] ?? all),
      );
  const text = toCurl(plain(r), baseOf(r), vars);
  void copyText(
    text,
    JSON.stringify(r).includes(KEPT)
      ? "the request as curl, without the password or token that is kept"
      : "the request as curl",
  );
}

export async function copyHttp(r: Req) {
  const { toHttp } = await import("./httpFile");
  void copyText(toHttp(plain(r), baseOf(r)), "the request for a .http file");
}

// --- from elsewhere -------------------------------------------------------------

/** The running application whose folder holds this file. */
export const runOf = (file: string) => {
  const roots = new Map(configs().map((c) => [c.run, c.root]));
  return runs()
    .filter((r) => alive(r) && file.startsWith(`${roots.get(r.run) ?? "\u0000"}/`))
    .sort((a, b) => (roots.get(b.run)?.length ?? 0) - (roots.get(a.run)?.length ?? 0))[0];
};
export const front = () => openView("request", { singleton: true, where: "bottom" });

/** Opens the window with an endpoint of the code; again, as it was left. */
export async function askEndpoint(e: { method: string; path: string }, file: string, port: number) {
  await refreshRuns().catch(() => undefined);
  const method = /^[A-Z]+$/.test(e.method) && e.method !== "ANY" ? e.method : "GET";
  const path = e.path.startsWith("/") ? e.path : `/${e.path}`;
  const run = runOf(file)?.run ?? "";
  const writes = ["POST", "PUT", "PATCH"].includes(method);
  const req = blank({
    place: placeNow(),
    run,
    method,
    url: run ? path : `http://localhost:${port}${path}`,
    body: { kind: writes ? "json" : "none", text: writes ? "{\n  \n}" : "", fields: [] },
  });
  show(`e:${method} ${req.url}`, () => ({ req, from: "" }));
  front();
}
/** Opens the window with an address of an application that runs. */
export function askRun(run: string, method: string, url: string) {
  const writes = ["POST", "PUT", "PATCH"].includes(method);
  const req = blank({
    place: placeNow(),
    run,
    method,
    url,
    body: { kind: writes ? "json" : "none", text: writes ? "{\n  \n}" : "", fields: [] },
  });
  show(`e:${run} ${method} ${url}`, () => ({ req, from: "" }));
  front();
}
/** Opens the window for an application. */
export async function askAt(run: string | undefined, port: number) {
  await refreshRuns().catch(() => undefined);
  const known = run && targets().some((t) => t.run === run);
  newRequest(known ? { run, url: "/" } : { url: `http://localhost:${port}/` });
  front();
}
/** An address of this computer belongs to the application that has the port. */
export function atHome(r: Req): Req {
  const m = localPart.exec(r.url);
  const t = m && targets().find((x) => String(x.port) === (m[1] ?? "80"));
  return t ? { ...r, run: t.run, url: r.url.replace(localPart, "") || "/" } : r;
}
