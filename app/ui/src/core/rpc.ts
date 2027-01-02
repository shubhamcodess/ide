/**
 * The daemon connection (northstar §17.2, D-093): JSON-RPC 2.0 over a loopback
 * WebSocket with a per-session token. The UI talks to the daemon only through
 * this client, in the desktop shell, in browser mode and in tests.
 *
 * - Authenticates with `session.authenticate` as the first message.
 * - Requests carry ids and time out; replies resolve or reject them.
 * - `events.subscribe` prefixes are remembered and re-sent after a reconnect.
 * - Reconnects with backoff; `status()` drives the status line.
 */
import { createSignal } from "solid-js";

export interface Endpoint {
  url: string;
  token: string;
}

export type Status = "connecting" | "connected" | "offline";

export interface DaemonEvent {
  kind?: string;
  [key: string]: unknown;
}

/** The key a `settings.changed` is about. */
export function settingOf(e: DaemonEvent): string {
  const p = e.payload as { data?: { key?: string }; key?: string } | undefined;
  return p?.data?.key ?? p?.key ?? "";
}

export class RpcError extends Error {
  constructor(
    readonly code: number,
    message: string,
    readonly data?: unknown,
  ) {
    super(message);
    this.name = "RpcError";
  }
}

interface Pending {
  resolve: (v: unknown) => void;
  reject: (e: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

const REQUEST_TIMEOUT_MS = 30_000;
const BACKOFF_MS = [250, 500, 1000, 2000, 5000];

const [status, setStatus] = createSignal<Status>("connecting");

export { status };

let socket: WebSocket | undefined;
let endpoint: Endpoint | undefined;
let nextId = 1;
let attempt = 0;
let ready: Promise<void> = new Promise(() => {});
let markReady: () => void = () => {};
const pending = new Map<number, Pending>();
const listeners = new Set<(e: DaemonEvent) => void>();
const prefixes = new Set<string>();

function resetReady() {
  ready = new Promise((r) => {
    markReady = r;
  });
}
resetReady();

function send(method: string, params: unknown, id?: number) {
  socket?.send(JSON.stringify({ jsonrpc: "2.0", method, params, ...(id ? { id } : {}) }));
}

function raw<T>(method: string, params: unknown, timeoutMs = REQUEST_TIMEOUT_MS): Promise<T> {
  const id = nextId++;
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new RpcError(-32000, `${method} timed out`));
    }, timeoutMs);
    pending.set(id, { resolve: resolve as (v: unknown) => void, reject, timer });
    send(method, params, id);
  });
}

function onMessage(text: string) {
  let msg: {
    id?: number;
    result?: unknown;
    error?: { code: number; message: string; data?: unknown };
    method?: string;
    params?: unknown;
  };
  try {
    msg = JSON.parse(text);
  } catch {
    return;
  }
  if (msg.method === "event" && msg.params) {
    for (const l of listeners) l(msg.params as DaemonEvent);
    return;
  }
  if (typeof msg.id !== "number") return;
  const p = pending.get(msg.id);
  if (!p) return;
  pending.delete(msg.id);
  clearTimeout(p.timer);
  if (msg.error) p.reject(new RpcError(msg.error.code, msg.error.message, msg.error.data));
  else p.resolve(msg.result);
}

function open() {
  if (!endpoint) return;
  setStatus("connecting");
  const ws = new WebSocket(endpoint.url);
  socket = ws;
  ws.onmessage = (e) => onMessage(String(e.data));
  ws.onopen = async () => {
    try {
      await raw("session.authenticate", { token: endpoint?.token });
      if (prefixes.size) await raw("events.subscribe", { prefixes: [...prefixes] });
      attempt = 0;
      setStatus("connected");
      markReady();
    } catch {
      ws.close();
    }
  };
  ws.onclose = () => {
    if (socket !== ws) return;
    for (const [id, p] of pending) {
      clearTimeout(p.timer);
      p.reject(new RpcError(-32001, "connection to the daemon closed"));
      pending.delete(id);
    }
    if (status() === "connected") resetReady();
    setStatus("offline");
    const wait = BACKOFF_MS[Math.min(attempt++, BACKOFF_MS.length - 1)] ?? 5000;
    // After two failures the daemon may have restarted on a new port: ask again.
    setTimeout(() => {
      if (attempt >= 2) {
        void discover().then((ep) => {
          if (ep) endpoint = ep;
          open();
        });
      } else open();
    }, wait);
  };
}

/** Start the connection. Called once at boot with the endpoint the shell gave us. */
export function connect(ep: Endpoint) {
  endpoint = ep;
  open();
}

/** Finds the daemon at the start, and goes on looking while there is none. */
export async function findDaemon(): Promise<void> {
  const ep = await discover();
  if (ep) return connect(ep);
  setStatus("offline");
  if (!moved()) setTimeout(() => void findDaemon(), 3000);
}

/** Methods the kernel serves itself; every other command belongs to a module. */
const KERNEL = /^(kernel|ledger|settings|process|plugin|session|events)\./;

/**
 * Call a daemon command. Module commands (`doc.open`, `git.status`, …) go
 * through `plugin.invoke`, which starts their module on first use (rule L1).
 * Waits for the connection if it is not up yet.
 */
export async function call<T = unknown>(
  method: string,
  params: unknown = {},
  timeoutMs?: number,
): Promise<T> {
  await ready;
  if (KERNEL.test(method)) return raw<T>(method, params, timeoutMs);
  return raw<T>("plugin.invoke", { command: method, params }, timeoutMs);
}

/** Receive bus events whose kind starts with one of `prefixes`. */
export async function subscribe(want: string[], fn: (e: DaemonEvent) => void): Promise<() => void> {
  listeners.add(fn);
  const fresh = want.filter((p) => !prefixes.has(p));
  for (const p of fresh) prefixes.add(p);
  if (fresh.length) await call("events.subscribe", { prefixes: fresh });
  return () => listeners.delete(fn);
}

/**
 * The daemon came back at another port than this page may talk to (ADR-0148).
 * Only loading the page again helps.
 */
const [moved, setMoved] = createSignal(false);

export { moved };

/**
 * Where the daemon is. The desktop shell says it once to each page that loads,
 * and again after the daemon has started anew; in development the Vite server
 * answers `/__daemon` from the daemon's `run/api.json` (loopback only, never
 * shipped).
 */
/** Ask the shell (which starts the daemon if needed) or the dev server for the current endpoint. */
export async function discover(): Promise<Endpoint | undefined> {
  const tauri = (window as { __TAURI__?: { core?: { invoke<T>(cmd: string): Promise<T> } } })
    .__TAURI__;
  try {
    if (tauri?.core) {
      const ep = await tauri.core.invoke<Endpoint | { moved: true } | null>("daemon_endpoint");
      if (ep && "moved" in ep) setMoved(true);
      else return ep ?? undefined;
    }
    if (import.meta.env.DEV) {
      const r = await fetch("/__daemon");
      return r.ok ? ((await r.json()) as Endpoint) : undefined;
    }
  } catch {
    // Keep retrying the last known endpoint.
  }
  return undefined;
}
