/** What stands around a pod or a workload: its pods, what was reported, the way to it, what it may use. */
import { createMemo, For, type JSX, onCleanup, onMount, Show } from "solid-js";
import { ask, type Connection } from "../core/kube";
import {
  age,
  amount,
  type Group,
  type Pod,
  restarts,
  sayAmount,
  sayPod,
  shareOf,
} from "../core/kubeText";
import { openWeb } from "../core/os";
import { createRead } from "../core/read";
import { bytes } from "../core/units";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { Facts } from "./containerSide";
import { lifetime, Port, sayCpu, type Thing, type Use } from "./kubeSide";
import { Trouble } from "./kubeTrouble";

export interface Rule {
  who: string[];
  ports: string[];
}
export interface Item {
  kind: string;
  name: string;
  namespace: string;
  created?: string;
  type?: string;
  ip?: string;
  ports?: { port: number; name: string; to?: number | string }[];
  outside?: string[];
  rules?: { host: string; url: string; path: string; to: string }[];
  /** Which pods it means. */
  selector?: string;
  /** What a network policy lets in and out; without it, it says nothing about that way. */
  in?: Rule[];
  out?: Rule[];
  keys?: string[];
  hard?: Record<string, string>;
  used?: Record<string, string> | null;
  limits?: Record<string, Record<string, string> | string>[];
  min?: number;
  max?: number;
  now?: number;
  want?: number;
  by?: { name: string; aim?: number | null; now?: number | null }[];
  at?: string;
  warns?: boolean;
  why?: string;
  message?: string;
  times?: number;
  of?: { kind: string; name: string };
  id?: string;
}

/** Reads again while it is looked at. */
function useAgain(again: () => unknown, ms: number, seen: () => boolean) {
  onMount(() => {
    const t = window.setInterval(() => seen() && void again(), ms);
    onCleanup(() => clearInterval(t));
  });
}
const Wait = (p: { error: unknown; again: () => void }) => (
  <Show when={p.error} fallback={<div class="view-empty">Looking…</div>}>
    <Trouble of={p.error} again={p.again} />
  </Show>
);
const Copy = (p: { text: string; what: string }) => (
  <button
    type="button"
    class="icon-btn"
    title={`Copy ${p.what}`}
    aria-label={`Copy ${p.text}`}
    onClick={() => void copyText(p.text, "Copied")}
  >
    <Icon name="copy" size={13} />
  </button>
);
export const WebLink = (p: { url: string }) => (
  <button
    type="button"
    class="run-port mono kube-link"
    title="Open in the browser"
    onClick={(e) => {
      e.stopPropagation();
      void openWeb(p.url);
    }}
  >
    {p.url}
  </button>
);
/** How much of what one may have is used. */
export const Meter = (p: { share: number | undefined }) => (
  <Show when={typeof p.share === "number"}>
    <span class="kube-meter" classList={{ bad: (p.share ?? 0) >= 0.9 }} aria-hidden="true">
      <span style={{ width: `${Math.min(100, Math.round((p.share ?? 0) * 100))}%` }} />
    </span>
  </Show>
);

// --- pods of a workload -----------------------------------------------------------

export function PodTable(props: { g: Group; use: (p: Pod) => Use; go: (id: string) => void }) {
  return (
    <div class="kube-table-box">
      <Show when={props.g.pods.length} fallback={<div class="view-empty">It has no pod now.</div>}>
        <table class="kube-table">
          <thead>
            <tr>
              <th>Pod</th>
              <th>State</th>
              <th class="num">Ready</th>
              <th class="num">Restarts</th>
              <th class="num">Memory</th>
              <th class="num">CPU</th>
              <th>Node</th>
              <th>Address</th>
              <th class="num">Age</th>
            </tr>
          </thead>
          <tbody>
            <For each={props.g.pods}>
              {(p) => {
                const said = () => sayPod(p);
                const main = () => p.containers.filter((b) => !b.first);
                return (
                  <tr>
                    <td>
                      <button type="button" class="kube-go mono" onClick={() => props.go(p.id)}>
                        <span
                          class="run-dot"
                          classList={{
                            live: said().tone === "good",
                            bad: said().tone === "bad",
                            wait: said().tone === "wait",
                          }}
                        />
                        {p.name}
                      </button>
                    </td>
                    <td classList={{ bad: said().tone === "bad" }} title={said().detail}>
                      {said().text}
                    </td>
                    <td class="num">{`${main().filter((b) => b.ready).length} of ${main().length}`}</td>
                    <td class="num">{restarts(p) || ""}</td>
                    <td class="num">{props.use(p) ? bytes(props.use(p)?.[1]) : ""}</td>
                    <td class="num">{sayCpu(props.use(p))}</td>
                    <td>{p.node}</td>
                    <td class="mono">{p.ip}</td>
                    <td class="num">{lifetime(p.created)}</td>
                  </tr>
                );
              }}
            </For>
          </tbody>
        </table>
      </Show>
    </div>
  );
}

// --- what was reported ------------------------------------------------------------

/** Events of a thing; of a workload also those of its pods. */
export function EventsOf(props: { c: Connection; of: Thing; pods: Pod[]; seen: () => boolean }) {
  const [read, { refetch }] = createRead(() =>
    ask<{ things: Item[] }>(props.c, "kube.things", {
      part: "events",
      namespace: props.of.namespace,
      of: [
        { kind: props.of.kind, name: props.of.name },
        ...props.pods.flatMap((p) => [
          { kind: "Pod", name: p.name },
          // The runs of a cron job report under their own name.
          ...(p.owner?.kind === "Job" ? [p.owner] : []),
        ]),
      ],
    }),
  );
  useAgain(refetch, 8000, props.seen);
  return (
    <Show when={read()} fallback={<Wait error={read.error} again={() => void refetch()} />}>
      {(r) => (
        <div class="box-about kube-events">
          <For
            each={r().things.slice(0, 200)}
            fallback={
              <div class="view-empty">
                Nothing was reported about it lately. A cluster forgets events after an hour or so.
              </div>
            }
          >
            {(e) => (
              <div class="kube-event">
                <span class="run-dot" classList={{ bad: e.warns }} />
                <span class="meta kube-ago" title={e.at && new Date(e.at).toLocaleString()}>
                  {age(e.at)}
                </span>
                <span class="kube-event-text selectable">
                  <span classList={{ bad: e.warns }}>{e.why}</span>
                  <Show when={(e.times ?? 0) > 1}>
                    <span class="meta">{` ${e.times} ×`}</span>
                  </Show>
                  <Show when={e.of?.name !== props.of.name}>
                    <span class="meta">{` ${e.of?.name}`}</span>
                  </Show>
                  <br />
                  <span class="meta">{e.message}</span>
                </span>
              </div>
            )}
          </For>
        </div>
      )}
    </Show>
  );
}

// --- the way to it ----------------------------------------------------------------

const sayRules = (rules: Rule[]) =>
  rules.length
    ? rules
        .map(
          (r) =>
            `${r.who.length ? r.who.join(", ") : "anybody"}${r.ports.length ? `, port ${r.ports.join(", ")}` : ""}`,
        )
        .join("\n")
    : "nobody";
export const Policy = (p: { of: Item; title?: string }) => (
  <Facts
    title={p.title ?? p.of.name}
    of={[
      ["For pods", p.of.selector || "all of the namespace"],
      ["Lets in", p.of.in && sayRules(p.of.in)],
      ["Lets out to", p.of.out && sayRules(p.of.out)],
    ]}
  />
);
/** Where a service is heard from outside the cluster. */
export const outsideUrls = (s: Item) =>
  (s.outside ?? []).flatMap((host) =>
    (s.ports ?? []).map(({ port, name }) => {
      const scheme = port === 443 || name === "https" ? "https" : "http";
      return `${scheme}://${host}${port === 80 || port === 443 ? "" : `:${port}`}`;
    }),
  );
/** The addresses of a service, inside and outside, and the way from this computer. */
export const ServiceWays = (p: { c: Connection; s: Item }) => (
  <>
    <For each={p.s.ports?.length ? p.s.ports : [{ port: 0, name: "" }]}>
      {(x) => {
        const inside = `${p.s.name}.${p.s.namespace}.svc${x.port ? `:${x.port}` : ""}`;
        return (
          <div class="kube-way">
            <span class="mono selectable">{inside}</span>
            <Copy text={inside} what="the address in the cluster" />
            <Show when={x.port}>
              <Port c={p.c} of={p.s} port={x.port} name={x.name} long />
            </Show>
          </div>
        );
      }}
    </For>
    <For each={outsideUrls(p.s)}>
      {(url) => (
        <div class="kube-way">
          <WebLink url={url} />
          <Copy text={url} what="the address" />
        </div>
      )}
    </For>
  </>
);

export function NetworkOf(props: {
  c: Connection;
  of: Thing;
  ports: { port: number; name: string }[];
}) {
  const [read, { refetch }] = createRead(() =>
    ask<{ services: Item[]; addresses: Item[]; policies: Item[]; notes: string[] }>(
      props.c,
      "kube.around",
      { ...props.of, what: "network" },
    ),
  );
  const Head = (p: { children: JSX.Element }) => <h3 class="section-label">{p.children}</h3>;
  const urls = () => [
    ...new Set((read()?.addresses ?? []).flatMap((i) => i.rules ?? []).map((r) => r.url || r.path)),
  ];
  return (
    <Show when={read()} fallback={<Wait error={read.error} again={() => void refetch()} />}>
      {(r) => (
        <div class="box-about">
          <Show when={urls().length}>
            <Head>Addresses</Head>
            <For each={urls()}>
              {(url) => (
                <div class="kube-way">
                  <Show
                    when={url.startsWith("http")}
                    fallback={<span class="mono">{`any host ${url || "/"}`}</span>}
                  >
                    <WebLink url={url} />
                    <Copy text={url} what="the address" />
                  </Show>
                </div>
              )}
            </For>
          </Show>
          <For
            each={r().services}
            fallback={
              <Show when={!r().notes.length}>
                <Head>Services</Head>
                <p class="kafka-note meta">No service leads to it.</p>
              </Show>
            }
          >
            {(s) => (
              <>
                <Head>{`Service ${s.name}`}</Head>
                <ServiceWays c={props.c} s={s} />
              </>
            )}
          </For>
          <Show when={props.ports.length && /^(Pod|Deployment|StatefulSet)$/.test(props.of.kind)}>
            <Head>{props.of.kind === "Pod" ? "Ports of the pod" : "Ports of a pod"}</Head>
            <For each={props.ports}>
              {(x) => (
                <div class="kube-way">
                  <span class="mono">{`${x.port}${x.name ? ` ${x.name}` : ""}`}</span>
                  <Port c={props.c} of={props.of} port={x.port} name={x.name} long />
                </div>
              )}
            </For>
          </Show>
          <Show
            when={r().policies.length}
            fallback={
              <Show when={!r().notes.length}>
                <Head>Network policies</Head>
                <p class="kafka-note meta">
                  None is for it, so all of the cluster may reach it and it may reach everything.
                </p>
              </Show>
            }
          >
            <For each={r().policies}>
              {(p) => <Policy of={p} title={`Network policy ${p.name}`} />}
            </For>
          </Show>
          <For each={r().notes}>{(n) => <NotAll note={n} />}</For>
        </div>
      )}
    </Show>
  );
}
const NotAll = (p: { note: string }) => (
  <p class="kafka-note meta" title={p.note}>
    You may not see everything here.
  </p>
);

// --- what it may use --------------------------------------------------------------

const PROBE: Record<string, string> = {
  startup: "Has started when",
  readiness: "Gets requests while",
  liveness: "Is started anew unless",
};

export const Quota = (p: { of: Item; title?: string }) => (
  <>
    <h3 class="section-label">{p.title ?? "Of the namespace"}</h3>
    <For each={Object.entries(p.of.hard ?? {})}>
      {([key, hard]) => {
        const used = () => p.of.used?.[key];
        return (
          <div class="kube-quota">
            <span class="meta truncate" title={key}>
              {key}
            </span>
            <span class="mono">
              {used() ? `${sayAmount(key, used())} of ` : "at most "}
              {sayAmount(key, hard)}
            </span>
            <Meter share={shareOf(used(), hard)} />
          </div>
        );
      }}
    </For>
  </>
);
const RANGE: [string, string][] = [
  ["defaultRequest", "asked for by default"],
  ["default", "limit by default"],
  ["min", "at least"],
  ["max", "at most"],
];
export const Range = (p: { of: Item }) => (
  <For each={p.of.limits}>
    {(l) => (
      <Facts
        title={`Each ${String(l.type).toLowerCase()} of the namespace`}
        of={RANGE.flatMap(([key, says]) =>
          Object.entries((l[key] as Record<string, string>) ?? {}).map(
            ([what, v]) => [`${what}, ${says}`, sayAmount(what, v)] as [string, string],
          ),
        )}
      />
    )}
  </For>
);
export const sayScale = (s: Item) =>
  `${s.now ?? 0} ${s.now === 1 ? "pod" : "pods"}, ${s.min} to ${s.max}`;
export const Scale = (p: { of: Item; title?: string }) => (
  <Facts
    title={p.title ?? "Scales by itself"}
    of={[
      ["Of", p.of.of && `${p.of.of.kind} ${p.of.of.name}`],
      ["Pods", sayScale(p.of)],
      ["Wants", p.of.want !== p.of.now && p.of.want],
      ...(p.of.by ?? []).map(
        (b) =>
          [
            b.name,
            b.aim
              ? `${b.now == null ? "not known" : `${b.now} %`}, more pods above ${b.aim} %`
              : "by its own measure",
          ] as [string, string],
      ),
    ]}
  />
);

interface Limits {
  containers: {
    name: string;
    /** Runs to its end before the others begin. */
    first?: boolean;
    asks?: Record<string, string> | null;
    may?: Record<string, string> | null;
    probes: { kind: string; how: string }[];
  }[];
  class?: string | null;
  account?: string | null;
  scaled: Item[];
  space: Item[];
  notes: string[];
}
const CLASS: Record<string, string> = {
  Guaranteed: "Guaranteed: it goes last when a node runs out of memory",
  Burstable: "Burstable: it may go when a node runs out of memory",
  BestEffort: "Best effort: it goes first when a node runs out of memory",
};
export function LimitsOf(props: {
  c: Connection;
  of: Thing;
  owner?: { kind: string; name: string };
  use: Use;
  pods: number;
}) {
  const [read, { refetch }] = createRead(() =>
    ask<Limits>(props.c, "kube.around", {
      ...props.of,
      what: "limits",
      ...(props.owner ? { owner: props.owner } : {}),
    }),
  );
  /** All its pods together may have this much; nothing when one container has no limit. */
  const may = createMemo(() => (key: string) => {
    let sum = 0;
    for (const c of read()?.containers ?? []) {
      if (c.first) continue;
      const n = amount(c.may?.[key]);
      if (n === undefined) return undefined;
      sum += n;
    }
    return sum ? sum * Math.max(1, props.pods) : undefined;
  });
  const Now = (p: { what: string; now: number; says: string; key_: string }) => (
    <div class="kube-quota">
      <span class="meta">{p.what}</span>
      <span class="mono">
        {p.says}
        {may()(p.key_)
          ? ` of ${p.key_ === "memory" ? sayAmount("memory", may()(p.key_)) : `${Math.round((may()(p.key_) ?? 0) * 100)} %`}`
          : ", no limit"}
      </span>
      <Meter share={may()(p.key_) && p.now / (may()(p.key_) as number)} />
    </div>
  );
  return (
    <Show when={read()} fallback={<Wait error={read.error} again={() => void refetch()} />}>
      {(r) => (
        <div class="box-about">
          <Show when={props.use}>
            {(u) => (
              <>
                <h3 class="section-label">{props.pods > 1 ? "Its pods use now" : "Uses now"}</h3>
                <Now what="Memory" now={u()[1]} says={sayAmount("memory", u()[1])} key_="memory" />
                <Now what="CPU" now={u()[0] / 1000} says={sayCpu(u())} key_="cpu" />
              </>
            )}
          </Show>
          <For each={r().containers}>
            {(c) => (
              <Facts
                title={c.first ? `Runs first, ${c.name}` : `Container ${c.name}`}
                of={[
                  ...["memory", "cpu", "ephemeral-storage"].map((k): [string, string] => [
                    k === "cpu" ? "CPU" : k === "memory" ? "Memory" : "Disk",
                    [
                      c.asks?.[k] && `asks for ${sayAmount(k, c.asks[k])}`,
                      c.may?.[k]
                        ? `may use ${sayAmount(k, c.may[k])}`
                        : k === "ephemeral-storage"
                          ? ""
                          : "no limit",
                    ]
                      .filter(Boolean)
                      .join(", "),
                  ]),
                  ...c.probes.map((p): [string, string] => [PROBE[p.kind] ?? p.kind, p.how]),
                ]}
              />
            )}
          </For>
          <Facts
            title="Pod"
            of={[
              ["Class", r().class && (CLASS[r().class as string] ?? r().class)],
              ["Service account", r().account],
            ]}
          />
          <For each={r().scaled}>{(s) => <Scale of={s} />}</For>
          <For each={r().space}>
            {(s) =>
              s.kind === "ResourceQuota" ? (
                <Quota of={s} title={`Quota of the namespace, ${s.name}`} />
              ) : (
                <Range of={s} />
              )
            }
          </For>
          <Show when={!r().space.length && !r().notes.length}>
            <p class="kafka-note meta">The namespace has no quota.</p>
          </Show>
          <For each={r().notes}>{(n) => <NotAll note={n} />}</For>
        </div>
      )}
    </Show>
  );
}
