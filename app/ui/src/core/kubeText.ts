/** Clusters in words: how a pod or a workload stands, whose it is, how old. */

export interface Box {
  name: string;
  image?: string;
  /** Runs to its end before the others begin. */
  first?: boolean;
  debug?: number;
  ports?: { port: number; name: string }[];
  ready?: boolean;
  restarts?: number;
  state?: "runs" | "waits" | "ended";
  since?: string;
  why?: string;
  message?: string;
  code?: number;
  last_why?: string;
  last_code?: number;
  last_at?: string;
}
interface Of {
  kind: string;
  name: string;
}
export interface Pod {
  id: string;
  name: string;
  namespace: string;
  created?: string;
  phase?: string;
  why?: string;
  message?: string;
  node?: string;
  ip?: string;
  ending?: boolean;
  unplaced?: string;
  owner?: Of;
  containers: Box[];
}
export interface Work {
  kind: string;
  name: string;
  namespace: string;
  created?: string;
  want: number;
  ready: number;
  failed?: number;
  active?: number;
  schedule?: string;
  last?: string;
  off?: boolean;
  selector?: string;
  owner?: Of;
  images?: string[];
  trouble?: string;
}
export type Tone = "good" | "bad" | "wait" | "off";
export interface Said {
  text: string;
  tone: Tone;
  /** The cluster's own words, when they say more. */
  detail?: string;
}

/** `3 hours`, in the one unit that matters. */
export function long(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  const [n, unit] =
    s < 60
      ? [s, "second"]
      : s < 3600
        ? [Math.floor(s / 60), "minute"]
        : s < 172_800
          ? [Math.floor(s / 3600), "hour"]
          : [Math.floor(s / 86_400), "day"];
  return `${n} ${unit}${n === 1 ? "" : "s"}`;
}
export const age = (at: string | undefined, now = Date.now()) =>
  at ? long(now - Date.parse(at)) : "";

/** Why a container ended, as far as anybody was told. */
function ended(why?: string, code?: number): string {
  if (why === "OOMKilled") return "it used more memory than it may have";
  if (code) return `code ${code}`;
  return why && why !== "Completed" ? why : "it came to its end";
}
const NO_IMAGE = /^(ErrImagePull|ImagePullBackOff|InvalidImageName|ErrImageNeverPull)$/;

/** One container that does not run. */
function waiting(c: Box): Said {
  const detail = c.message;
  if (c.why === "CrashLoopBackOff")
    return {
      text: `Fails and starts again, ${ended(c.last_why, c.last_code)}`,
      tone: "bad",
      detail,
    };
  if (c.why && NO_IMAGE.test(c.why))
    return { text: "Its image cannot be had", tone: "bad", detail };
  if (c.why === "CreateContainerConfigError")
    return { text: "A config map or a secret is missing", tone: "bad", detail };
  if (!c.why || c.why === "ContainerCreating" || c.why === "PodInitializing")
    return { text: "Starts", tone: "wait", detail };
  return { text: c.why, tone: "bad", detail };
}

export function sayPod(p: Pod, now = Date.now()): Said {
  if (p.ending) return { text: "Stops", tone: "wait" };
  if (p.phase === "Succeeded") return { text: "Done", tone: "off" };
  if (p.phase === "Failed") {
    if (p.why === "Evicted")
      return { text: "Its node had no room left", tone: "bad", detail: p.message };
    const c = p.containers.find((x) => x.state === "ended" && x.code);
    return { text: `Failed, ${ended(p.why ?? c?.why, c?.code)}`, tone: "bad", detail: p.message };
  }
  if (p.unplaced) return { text: "No node takes it", tone: "bad", detail: p.unplaced };
  const before = p.containers.filter((c) => c.first);
  const step = before.findIndex((c) => !(c.state === "ended" && !c.code));
  if (step >= 0) {
    const c = before[step] as Box;
    const of = `step ${step + 1} of ${before.length}`;
    if (c.state === "waits" && c.why !== "PodInitializing") {
      const said = waiting(c);
      if (said.tone === "bad") return { ...said, text: `${said.text} (${of})` };
    }
    if (c.state === "ended") return { text: `Fails, ${ended(c.why, c.code)} (${of})`, tone: "bad" };
    return { text: `Prepares, ${of}`, tone: "wait" };
  }
  const main = p.containers.filter((c) => !c.first);
  const stuck = main.filter((c) => c.state === "waits").map(waiting);
  const worst = stuck.find((s) => s.tone === "bad") ?? stuck[0];
  if (worst) return worst;
  const over = main.find((c) => c.state === "ended");
  if (over)
    return over.code
      ? { text: `Fails, ${ended(over.why, over.code)}`, tone: "bad" }
      : { text: "One of its containers is done", tone: "wait" };
  if (!main.length || main.some((c) => !c.state)) return { text: "Starts", tone: "wait" };
  const since = Math.max(...main.map((c) => Date.parse(c.since ?? "") || 0));
  const runs = since ? `Runs ${long(now - since)}` : "Runs";
  return main.every((c) => c.ready)
    ? { text: runs, tone: "good" }
    : { text: `${runs}, not ready`, tone: "wait" };
}

export const restarts = (p: Pod) => p.containers.reduce((n, c) => n + (c.restarts ?? 0), 0);
export const runsNow = (p: Pod) => p.containers.some((c) => !c.first && c.state === "runs");

export function sayWork(w: Work, pods: Pod[], now = Date.now()): Said {
  if (w.kind === "CronJob") {
    if (w.off) return { text: "Paused", tone: "off" };
    if (w.active) return { text: "Runs now", tone: "good" };
    return { text: w.last ? `Last ${age(w.last, now)} ago` : "Never ran", tone: "off" };
  }
  if (w.kind === "Job") {
    if (w.ready >= w.want) return { text: "Done", tone: "off" };
    if (w.trouble) return { text: "Failed", tone: "bad", detail: w.trouble };
    return { text: w.active ? "Runs" : "Waits", tone: w.active ? "good" : "wait" };
  }
  if (!w.want) return { text: "Turned down to none", tone: "off" };
  const text = `${w.ready} of ${w.want} ready`;
  if (w.ready >= w.want) return { text, tone: "good" };
  const bad = pods.map((p) => sayPod(p, now)).find((s) => s.tone === "bad");
  return {
    text: bad ? `${text}. ${bad.text}` : text,
    tone: bad || w.trouble ? "bad" : "wait",
    detail: bad ? bad.detail : w.trouble,
  };
}

/** A workload and its pods; pods of nobody stand in a group without one. */
export interface Group {
  id: string;
  name: string;
  namespace: string;
  work?: Work;
  pods: Pod[];
}
const RANK = ["Deployment", "StatefulSet", "DaemonSet", "CronJob", "Job"];

export function grouped(work: Work[], pods: Pod[]): Group[] {
  const id = (kind: string, namespace: string, name: string) => `${namespace}/${kind}/${name}`;
  const by = new Map<string, Group>();
  // A job of a cron job is one of its runs, no thing of its own.
  const runOf = new Map<string, string>();
  for (const w of work) {
    if (w.kind === "Job" && w.owner?.kind === "CronJob") {
      runOf.set(id("Job", w.namespace, w.name), id("CronJob", w.namespace, w.owner.name));
      continue;
    }
    const key = id(w.kind, w.namespace, w.name);
    by.set(key, { id: key, name: w.name, namespace: w.namespace, work: w, pods: [] });
  }
  for (const p of pods) {
    const own = p.owner ? id(p.owner.kind, p.namespace, p.owner.name) : "";
    const key = runOf.get(own) ?? own;
    let g = by.get(key);
    if (!g) {
      // Of something that is not listed, or that this person may not see.
      const other = p.owner ? key : `${p.namespace}//`;
      g = by.get(other) ?? {
        id: other,
        name: p.owner?.name ?? "On their own",
        namespace: p.namespace,
        pods: [],
      };
      by.set(other, g);
    }
    g.pods.push(p);
  }
  for (const g of by.values())
    g.pods.sort(
      (a, b) => (b.created ?? "").localeCompare(a.created ?? "") || a.name.localeCompare(b.name),
    );
  const rank = (g: Group) => {
    const at = RANK.indexOf(g.work?.kind ?? "");
    return at < 0 ? RANK.length : at;
  };
  return [...by.values()].sort(
    (a, b) =>
      a.namespace.localeCompare(b.namespace) || rank(a) - rank(b) || a.name.localeCompare(b.name),
  );
}

/** `registry.example.com/team/shop:1.2` is `shop:1.2` to everyone. */
export const shortImage = (image: string) =>
  (image.split("/").pop() ?? image).replace(/@sha256:(\w{7})\w*$/, "@$1");

/** A name for a context, without what clouds put around it. */
export function nameFor(context: string): string {
  const eks = /^arn:[^:]*:eks:[^:]*:[^:]*:cluster\/(.+)$/.exec(context);
  const gke = /^gke_[^_]+_[^_]+_(.+)$/.exec(context);
  // OpenShift: `namespace/host:port/user`
  const oc = /^([^/]*)\/([^/:]+):\d+\/.+$/.exec(context);
  if (oc) return [oc[2]?.replace(/^api-/, ""), oc[1]].filter(Boolean).join(" ");
  return eks?.[1] ?? gke?.[1] ?? context;
}
/** Whether a name says that this is no place to try things. */
export const soundsLive = (...words: string[]) =>
  words.some((w) => /(^|[^a-z])(prod(uction)?|prd|live)([^a-z]|$)/i.test(w));

const WHY: [RegExp, string][] = [
  [/kubectl is not (installed|at)/, "The program kubectl is needed for this, and was not found."],
  [
    /executable .* not found|getting credentials: exec|no such file or directory.*exec/i,
    "The program that signs you in to this cluster could not be run. Is it installed?",
  ],
  [
    /provide credentials|Unauthorized|token (has )?expired|ExpiredToken|SSO session|reauth|invalid_grant|logged in/i,
    "The cluster does not know you. Most often the sign-in ran out: sign in again and try once more.",
  ],
  [/forbidden|cannot (list|get|create)/i, "You are signed in, but you may not see this."],
  [
    /x509|certificate/i,
    "The certificate of the cluster is not one that this computer or the kubeconfig trusts.",
  ],
  [
    /no such host|lookup .*(:53|failed)/i,
    "This computer does not know the address of the cluster. Is the VPN on?",
  ],
  [
    /connection refused|was refused/i,
    "Nothing answers at the address of the cluster. Does it run?",
  ],
  [
    /i\/o timeout|timed? ?out|deadline exceeded|no answer within|unreachable/i,
    "The cluster did not answer in time. Is the VPN on?",
  ],
];
/** What went wrong and what to do, and the tool's own words when they say more. */
export function plainly(e: unknown): { text: string; detail: string } {
  const own = (e instanceof Error ? e.message : String(e))
    .replace(/^plugin [^:]*: /i, "")
    .replace(/^error: /i, "");
  const known = WHY.find(([at]) => at.test(own))?.[1];
  return known ? { text: known, detail: own } : { text: own, detail: "" };
}

/** `512Mi`, `250m` or `2` as a number: bytes, cores or pieces. */
export function amount(q: string | number | null | undefined): number | undefined {
  const m = /^([\d.]+(?:e\d+)?)(m|[kKMGTP]i?)?$/.exec(String(q ?? ""));
  if (!m) return undefined;
  const n = Number(m[1]);
  const u = m[2];
  if (!u) return n;
  if (u === "m") return n / 1000;
  const step = "KMGTP".indexOf((u[0] as string).toUpperCase()) + 1;
  return n * (u.endsWith("i") ? 1024 : 1000) ** step;
}
/** An amount as the rest of the window says it. */
export function sayAmount(key: string, q: string | number | null | undefined): string {
  const n = amount(q);
  if (n === undefined) return String(q ?? "");
  if (/memory|storage$/.test(key)) {
    // In the units of a manifest, so that one finds it there again.
    const step = n >= 1024 ** 3 ? 3 : n >= 1024 ** 2 ? 2 : 1;
    return `${Math.round((n / 1024 ** step) * 10) / 10} ${" KMG"[step]}iB`;
  }
  if (/cpu$/.test(key))
    return n < 1
      ? `${Math.round(n * 1000) / 10} % of a core`
      : `${n} ${n === 1 ? "core" : "cores"}`;
  return String(n);
}
/** What part of it is used; nothing where that says nothing. */
export function shareOf(used?: string | number | null, hard?: string | number | null) {
  const [a, b] = [amount(used), amount(hard)];
  return a === undefined || !b ? undefined : a / b;
}
