/** MCP servers of others that agents get (ADR-0104): what is known of them, and how they are doing. */
import { createSignal } from "solid-js";
import { notify } from "./notify";
import { openWeb } from "./os";
import { call, subscribe } from "./rpc";

export type Kind = "stdio" | "http" | "sse";
export interface Server {
  name: string;
  type: Kind;
  command?: string;
  args?: string[];
  url?: string;
  /** Names only: the values never come here. */
  env?: string[];
  headers?: string[];
  cwd?: string;
  agents?: string[];
  projects?: string[];
  each?: boolean;
  off?: boolean;
  without?: string[];
  seconds?: number;
  client_id?: string;
  scopes?: string;
  callback_port?: number;
  /** The plugin it came with. */
  plugin?: string;
}
export interface Known {
  server: Server;
  is: "on" | "off" | "starting" | "failed" | "sign_in";
  why: string;
  runs: {
    chat: string | null;
    pid: number | null;
    seconds: number;
    busy: number;
    events: boolean;
  }[];
  links: { chat: string | null; agent: string }[];
  told: {
    version: string;
    title: string | null;
    its_version: string | null;
    tools: number;
    prompts: number;
    resources: number;
    instructions: string;
  } | null;
  signing: boolean;
  signed_in: boolean;
  /** It comes with the settings and is changed there. */
  settings: boolean;
  refused: string | null;
  calls: { n: number; failed: number; last: string | null };
}
export interface Found {
  of: string;
  file: string;
  project: string | null;
  name: string;
  server?: Server;
  why?: string;
  refused?: string | null;
  known?: boolean;
}
export interface Called {
  seq: number;
  at: string;
  server: string;
  what: string;
  agent: string;
  chat: string | null;
  ms: number;
  failed: number;
  why: string;
}

/** A form of a server: values that were not changed are null. */
export interface Form {
  name: string;
  type: Kind;
  line: string;
  url: string;
  env: [string, string | null][];
  headers: [string, string | null][];
  cwd: string;
  agents: string[];
  projects: string[];
  each: boolean;
  client_id: string;
  client_secret: string;
  scopes: string;
  port: string;
  seconds: string;
}

export const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

export const [servers, setServers] = createSignal<Known[] | null>(null);
export const [enabled, setEnabled] = createSignal(true);
export const [trouble, setTrouble] = createSignal("");

let turn = 0;
export async function refresh() {
  const mine = ++turn;
  try {
    const r = await call<{ enabled: boolean; servers: Known[] }>("mcp.list", {});
    if (mine !== turn) return;
    setServers(r.servers);
    setEnabled(r.enabled);
    setTrouble("");
  } catch (e) {
    if (mine === turn) setTrouble(saidOf(e));
  }
}

let watched = false;
/** Reads them, and again whenever something changes. */
export function watchServers() {
  void refresh();
  if (watched) return;
  watched = true;
  let soon: ReturnType<typeof setTimeout> | undefined;
  void subscribe(["mcp.", "settings.changed"], () => {
    clearTimeout(soon);
    soon = setTimeout(() => void refresh(), 120);
  }).catch(() => {
    watched = false;
  });
}

/** Connects anew; a server that starts for the first time may be fetched first. */
export async function connect(name: string) {
  try {
    await call("mcp.open", { name }, 150_000);
  } catch {
    // Why it did not work stands at the server.
  }
  await refresh();
}
export async function signIn(name: string) {
  try {
    const r = await call<{ url: string; host: string }>("mcp.sign_in", { name }, 90_000);
    await openWeb(r.url);
    notify({ kind: "info", text: `Sign in to ${name} in your browser, at ${r.host}.` });
  } catch (e) {
    notify({ kind: "error", text: `${name}: ${saidOf(e)}` });
  }
  await refresh();
}

/** A word for a command line; quoted when a shell would cut it. */
const quoted = (w: string) =>
  w && /^[\w@%+=:,./~${}-]+$/.test(w) ? w : `'${w.replace(/'/g, `'\\''`)}'`;
export const lineOf = (s: { command?: string; args?: string[] }) =>
  s.command ? [s.command, ...(s.args ?? [])].map(quoted).join(" ") : "";
/** The words of a command line, as a shell cuts them. */
export function wordsOf(line: string): string[] {
  const out: string[] = [];
  let now: string | undefined;
  let quote = "";
  for (let i = 0; i < line.length; i++) {
    const c = line[i] as string;
    if (quote) {
      if (c === quote) quote = "";
      else if (c === "\\" && quote === '"' && '"\\$`'.includes(line[i + 1] ?? " "))
        now = (now ?? "") + line[++i];
      else now = (now ?? "") + c;
    } else if (c === "'" || c === '"') {
      quote = c;
      now ??= "";
    } else if (c === "\\" && i + 1 < line.length) now = (now ?? "") + line[++i];
    else if (/\s/.test(c)) {
      if (now !== undefined) out.push(now);
      now = undefined;
    } else now = (now ?? "") + c;
  }
  if (now !== undefined) out.push(now);
  return out;
}

type Values = Record<string, string | null>;
/** A form from a server that is there, or from one that was read out of a text. */
export function formOf(
  s?: Omit<Partial<Server>, "env" | "headers"> & {
    env?: string[] | Values;
    headers?: string[] | Values;
  },
): Form {
  const pairs = (v?: string[] | Values): [string, string | null][] =>
    Array.isArray(v) ? v.map((k) => [k, null]) : Object.entries(v ?? {});
  return {
    name: s?.name ?? "",
    type: s?.type ?? "stdio",
    line: lineOf(s ?? {}),
    url: s?.url ?? "",
    env: pairs(s?.env),
    headers: pairs(s?.headers),
    cwd: s?.cwd ?? "",
    agents: s?.agents ?? [],
    projects: s?.projects ?? [],
    each: !!s?.each,
    client_id: s?.client_id ?? "",
    client_secret: "",
    scopes: s?.scopes ?? "",
    port: s?.callback_port ? String(s.callback_port) : "",
    seconds: s?.seconds ? String(s.seconds) : "",
  };
}

/** What is still missing; empty when it can be kept. */
export function lacks(f: Form): string {
  if (!f.name.trim()) return "It needs a name.";
  if (!/^[\w-]{1,40}$/.test(f.name.trim()))
    return "The name takes letters, digits, - and _ only: agents put it before each tool.";
  if (f.type === "stdio") return wordsOf(f.line).length ? "" : "Say which command starts it.";
  if (!/^https?:\/\/[^/\s]+/.test(f.url.trim())) return "Say its address, with https://.";
  if (f.port && !(Number(f.port) > 0 && Number(f.port) < 65536)) return "The port is a number.";
  return "";
}

/** As `mcp.save` takes it. */
export function given(f: Form, was?: Server) {
  const [command = "", ...args] = wordsOf(f.line);
  const values = (list: Form["env"]) =>
    Object.fromEntries(list.filter(([k]) => k.trim()).map(([k, v]) => [k.trim(), v]));
  const web = f.type !== "stdio";
  return {
    name: f.name.trim(),
    type: f.type,
    ...(web
      ? {
          url: f.url.trim(),
          headers: values(f.headers),
          client_id: f.client_id.trim(),
          client_secret: f.client_secret || undefined,
          scopes: f.scopes.trim(),
          callback_port: f.port ? Number(f.port) : undefined,
        }
      : { command, args, env: values(f.env), cwd: f.cwd.trim() || undefined, each: f.each }),
    agents: f.agents,
    projects: f.projects,
    seconds: Number(f.seconds) > 0 ? Math.round(Number(f.seconds)) : undefined,
    // What is chosen elsewhere stays.
    off: was?.off ?? false,
    without: was?.without ?? [],
  };
}

/** What came of trying a server that is not kept. */
export interface Tried {
  is: "on" | "failed" | "sign_in";
  why: string;
  told?: Known["told"];
  names?: string[];
}
/** Meets the server of a form once; nothing of it is kept, and no agent gets it. */
export async function tryOut(f: Form, was?: Server): Promise<Tried> {
  try {
    return await call<Tried>("mcp.try", { server: given(f, was), was: was?.name }, 150_000);
  } catch (e) {
    return { is: "failed", why: saidOf(e) };
  }
}
export function sayTried(t: Tried): string {
  if (t.is === "failed") return t.why || "It does not answer.";
  if (t.is === "sign_in")
    return "It answers and wants a sign-in. You can sign in once it is added.";
  const n = t.told?.tools ?? 0;
  return n ? `It works and has ${n} ${n === 1 ? "tool" : "tools"}.` : "It works, but has no tools.";
}

export const WAY: Record<Kind, string> = { stdio: "Program", http: "HTTP", sse: "SSE" };
/** How a server is doing, in a word. */
export function doing(k: Known): string {
  if (k.refused) return "Not allowed";
  if (k.server.off) return "Off";
  if (k.signing) return "Signing in…";
  if (k.is === "starting") return "Starting…";
  if (k.is === "failed") return "Failed";
  if (k.is === "sign_in") return "Sign in";
  if (k.is === "on") return k.server.type === "stdio" ? "Running" : "Connected";
  return k.told ? "Ready" : "Not tried yet";
}
