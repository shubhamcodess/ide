/** Kafka as the window needs it: clusters, what may be written, and failures in plain words. */
import { createSignal } from "solid-js";
import { openView, ws } from "./layout";
import { here } from "./places";
import { call } from "./rpc";

export type Security = "plaintext" | "ssl" | "sasl_plaintext" | "sasl_ssl";
export type Mechanism = "PLAIN" | "SCRAM-SHA-256" | "SCRAM-SHA-512" | "OAUTHBEARER" | "GSSAPI";
export interface Profile {
  name: string;
  bootstrap: string[];
  security: Security;
  sasl?: {
    mechanism: Mechanism;
    username?: string;
    token_url?: string;
    client_id?: string;
    scope?: string;
  };
  tls?: { ca?: string; cert?: string; key?: string; verify_hostname: boolean };
  registry?: { url: string; auth: "none" | "basic" | "bearer"; username?: string; ca?: string };
  writes: boolean;
  production: boolean;
  color?: string;
  props?: Record<string, string>;
}
export type SecretKind = "sasl" | "key" | "registry";
export interface Cluster extends Profile {
  /** The folder it belongs to; empty for everywhere. */
  ws: string;
  local: boolean;
  read_only: boolean;
  secrets_set: Record<SecretKind, boolean>;
}

export type Tab = "clusters" | "topics" | "groups" | "streams" | "code";
export type Part = "messages" | "send" | "partitions" | "settings" | "code";

export const place = () => ws()?.root ?? "";
/** The folders whose code belongs to what is open: each project by itself. */
export const roots = () => {
  const h = here();
  const list = h && h.path === place() ? h.projects.map((p) => p.path) : [];
  return list.length ? list : [place()].filter(Boolean);
};

// --- which one is looked at -------------------------------------------------------

const [clusters, setClusters] = createSignal<Cluster[] | null>(null);
/** Writing to other computers at all: a setting that an organisation can lock. */
const [remote, setRemote] = createSignal({ allowed: true, locked: false });

export { clusters };

const LAST = "kafka.last";
const readLast = (): Record<string, string> => {
  try {
    return JSON.parse(localStorage.getItem(LAST) ?? "{}") as Record<string, string>;
  } catch {
    return {};
  }
};
const [last, setLast] = createSignal(readLast());
export const [tab, setTab] = createSignal<Tab>("topics");
export const [topic, setTopic] = createSignal("");
export const [part, setPart] = createSignal<Part>("messages");
export const [group, setGroup] = createSignal("");

export const current = (): Cluster | undefined =>
  clusters()?.find((c) => c.name === last()[place()]) ?? clusters()?.[0];

export function choose(name: string) {
  if (current()?.name !== name) {
    setTopic("");
    setGroup("");
  }
  const next = { ...last(), [place()]: name };
  setLast(next);
  localStorage.setItem(LAST, JSON.stringify(next));
}

export async function refreshClusters() {
  const at = place();
  const r = await call<{
    clusters: Cluster[];
    remote_writes: { allowed: boolean; locked: boolean };
  }>("kafka.cluster.list", { ws: at });
  if (at !== place()) return;
  setClusters(r.clusters);
  setRemote(r.remote_writes);
}

/** A command for a cluster of what is open. */
export const ask = <T>(
  c: { name: string },
  command: string,
  params: object = {},
  timeoutMs = 60_000,
) => call<T>(command, { cluster: c.name, ws: place(), ...params }, timeoutMs);

export const openKafka = (at?: Tab) => {
  if (at) setTab(at);
  openView("kafka", { singleton: true, where: "bottom" });
};
/** Shows a topic of the cluster that is looked at. */
export function openTopic(name: string, at: Part = "messages") {
  setTopic(name);
  setPart(at);
  openKafka("topics");
}

// --- writing ----------------------------------------------------------------------

/** Why nothing can be written here; empty when it can. */
export function locked(c: Pick<Cluster, "local" | "writes" | "name">, may = remote()): string {
  if (c.local) return "";
  if (!may.allowed)
    return may.locked
      ? "Your organisation does not allow writing to clusters on other computers."
      : "Writing to clusters on other computers is turned off in the settings.";
  return c.writes ? "" : `${c.name} is read only.`;
}
/** Whether the profile itself can lift it. */
export const canUnlock = (c: Cluster) => !c.local && !c.writes && remote().allowed;

export interface Asking {
  cluster: Cluster;
  /** What happens, as the end of "Type x to …". */
  what: string;
  /** The word on the button. */
  action: string;
  /** Has to be typed. */
  word: string;
  danger: boolean;
  answer: (yes: boolean) => void;
}
export const [asking, setAsking] = createSignal<Asking | null>(null);

/**
 * Asks before anything is written, as the cluster wants it: nothing on this
 * computer, a yes elsewhere, the cluster's name in production. Gives what the
 * daemon wants as `confirm`, or null when the person changed their mind.
 */
export function mayWrite(
  c: Cluster,
  q: { what: string; action: string; word?: string; danger?: boolean },
): Promise<{ confirm?: string | boolean } | null> {
  asking()?.answer(false);
  if (locked(c)) return Promise.resolve(null);
  if (c.local && !q.word) return Promise.resolve({});
  const word = q.word ?? (c.production ? c.name : "");
  return new Promise((done) =>
    setAsking({
      cluster: c,
      what: q.what,
      action: q.action,
      word,
      danger: !!q.danger,
      answer: (yes) => {
        setAsking(null);
        done(yes ? { confirm: word || true } : null);
      },
    }),
  );
}

// --- in words ---------------------------------------------------------------------

export const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const WHY: [RegExp, string][] = [
  [
    /certificate verify failed|unable to get (local )?issuer|self.signed/i,
    "The certificate of the broker is not signed by an authority this computer trusts. Choose the CA file of your company in the cluster.",
  ],
  [
    /hostname mismatch|IP address mismatch|certificate.*(host|name)/i,
    "The certificate of the broker is for another name than this address.",
  ],
  [
    /certificate required|bad certificate|alert.*certificate|handshake failure/i,
    "The broker wants a certificate from you, or does not accept the one it got.",
  ],
  [
    /PLAINTEXT broker listener|wrong version number|packet length too long/i,
    "The broker does not speak TLS on this port. Choose another security or another port.",
  ],
  [
    /incorrect security\.protocol|SSL.*(listener|required)|disconnected while requesting ApiVersion/i,
    "The broker closed the connection at once. Most often it wants TLS or a sign-in on this port.",
  ],
  [/UnsupportedFeature|not supported by broker/i, "This broker does not offer that."],
  [/set the .* (password|secret|token) for|registry password/i, ""],
  [
    /oauth|token endpoint|oidc/i,
    "No token came from the sign-in address, or the broker does not accept it.",
  ],
  [/unsupported sasl|mechanism/i, "The broker does not offer this way to sign in."],
  [/sasl|authenticat/i, "The broker did not accept the user or the password."],
  [/authoriz|denied/i, "You are signed in, but this user may not do that."],
  [
    /failed to resolve|name or service|nodename nor|host.*not known/i,
    "This computer does not know the address. Is it written right, and is the VPN on?",
  ],
  [
    /connection refused/i,
    "Nothing answers at this address. Does the broker run, and is the port right?",
  ],
  [
    /timed out|timeout|all broker connections are down|transport failure/i,
    "The broker did not answer in time. Is the address right, and is the VPN on?",
  ],
];
/** What went wrong and what to do, and the client's own words when they say more. */
export function plainly(e: unknown): { text: string; detail: string } {
  const own = message(e)
    .replace(/^plugin [^:]*: /i, "")
    .replace(/`/g, "");
  const known = WHY.find(([at]) => at.test(own))?.[1];
  return known ? { text: known, detail: own } : { text: own, detail: "" };
}

export const SECURITY: Record<Security, string> = {
  plaintext: "None",
  ssl: "TLS",
  sasl_plaintext: "Sign-in without TLS",
  sasl_ssl: "TLS and sign-in",
};
/** How one signs in to a cluster, in a word or two. */
export const sayAccess = (c: Profile) =>
  [
    c.security === "ssl" || c.security === "sasl_ssl" ? (c.tls?.cert ? "mutual TLS" : "TLS") : "",
    c.sasl?.mechanism ?? "",
  ]
    .filter(Boolean)
    .join(", ") || "no sign-in";
/** Whether it takes writes, as everyone should see it. */
export const sayWrites = (c: Cluster) =>
  c.local ? "on this computer" : locked(c) ? "read only" : "writes on";

export const count = (n: number) => n.toLocaleString("en-US");
export const many = (n: number, one: string) => `${count(n)} ${one}${n === 1 ? "" : "s"}`;

/** Quick numbers such as 15m, 2h or 3d, or a date with or without a time; null when it is neither. */
export function timeOf(text: string, now = Date.now()): number | null {
  const t = text.trim();
  const ago = /^(\d+(?:\.\d+)?)\s*(s|sec|m|min|h|d)\w*(\s+ago)?$/i.exec(t);
  if (ago) {
    const unit = { s: 1000, m: 60_000, h: 3_600_000, d: 86_400_000 }[
      ago[2]?.[0]?.toLowerCase() as "s" | "m" | "h" | "d"
    ];
    return Math.round(now - Number(ago[1]) * unit);
  }
  const clock = /^(\d{1,2}):(\d{2})(?::(\d{2}))?$/.exec(t);
  if (clock) {
    const [h, m, s] = [Number(clock[1]), Number(clock[2]), Number(clock[3] ?? 0)];
    if (h > 23 || m > 59 || s > 59) return null;
    return new Date(now).setHours(h, m, s, 0);
  }
  // Without a zone it is the time of this computer, also for a date alone.
  if (!/^\d{4}-\d{2}-\d{2}/.test(t)) return null;
  const at = Date.parse(t.length === 10 ? `${t}T00:00` : t.replace(" ", "T"));
  return Number.isNaN(at) ? null : at;
}
const two = (n: number, wide = 2) => String(n).padStart(wide, "0");
/** The time of a message: the day only when it is not today. */
export function sayTime(ms: number | null | undefined, now = Date.now()): string {
  if (ms == null) return "";
  const d = new Date(ms);
  const clock = `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}.${two(d.getMilliseconds(), 3)}`;
  return d.toDateString() === new Date(now).toDateString()
    ? clock
    : `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${clock}`;
}

/** Kafka's own word for a group, as one says it. */
export function sayGroup(state: string | undefined): string {
  if (!state) return "";
  if (/rebalanc/i.test(state)) return "Sharing out its partitions";
  return { stable: "Reading", empty: "No members", dead: "Gone" }[state.toLowerCase()] ?? state;
}
