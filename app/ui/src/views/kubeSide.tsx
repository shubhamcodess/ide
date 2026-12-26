/** Beside the lists of the Kubernetes window: a log, what a thing is, and the cluster's own words for it. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  on,
  Show,
  Switch,
} from "solid-js";
import { Portal } from "solid-js/web";
import { openAddress } from "../core/address";
import {
  ask,
  type Connection,
  forward,
  forwardsOf,
  type Overview,
  openShell,
  stopForward,
} from "../core/kube";
import {
  age,
  type Box,
  type Group,
  long,
  type Pod,
  restarts,
  runsNow,
  type Said,
  sayPod,
  sayWork,
} from "../core/kubeText";
import type { MenuEntry } from "../core/menu";
import { createRead } from "../core/read";
import { bytes } from "../core/units";
import { CodeBox } from "../kit/CodeBox";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Facts } from "./containerSide";
import { EventsOf, LimitsOf, NetworkOf, PodTable } from "./kubeAround";
import { letterOf } from "./kubeKeys";
import { createKubeLog } from "./kubeLog";
import { Trouble } from "./kubeTrouble";

export interface Thing {
  kind: string;
  name: string;
  namespace: string;
}
const when = (t?: string) => (t ? `${new Date(t).toLocaleString()} (${age(t)} ago)` : "");

/** A port of the cluster: a click brings it to this computer, the next ones open it. */
export function Port(props: {
  c: Connection;
  of: Thing;
  port: number;
  name?: string;
  long?: boolean;
}) {
  const [busy, setBusy] = createSignal(false);
  const here = () => forwardsOf(props.of).find((f) => f.port === props.port);
  const go = async (el: HTMLElement) => {
    const f = here();
    let local = f && f.is !== "ended" ? f.local : null;
    if (!local) {
      setBusy(true);
      local = await forward(props.c, props.of, props.port);
      setBusy(false);
    }
    const now = here();
    if (local && now) await openAddress(el, { port: local }, stopEntry(now.id));
  };
  return (
    <button
      type="button"
      class="run-port"
      disabled={busy()}
      aria-haspopup="menu"
      title={
        here()
          ? `localhost:${here()?.local} leads to port ${props.port}\nOpen, copy or stop it`
          : `Bring port ${props.port}${props.name ? ` (${props.name})` : ""} to this computer`
      }
      onClick={(e) => {
        e.stopPropagation();
        void go(e.currentTarget);
      }}
    >
      {busy()
        ? "…"
        : here()
          ? `localhost:${here()?.local}`
          : props.long
            ? "Bring to this computer"
            : props.port}
    </button>
  );
}
export const stopEntry = (id: number): MenuEntry[] => [
  "-",
  { label: "Stop forwarding", run: () => void stopForward(id) },
];

export type Use = [number, number] | undefined;
/** Of one core, as in the other windows. */
export const sayCpu = (u: Use) => (u ? `${u[0] < 100 ? u[0] / 10 : Math.round(u[0] / 10)} %` : "");
/** What belongs to a part of the window stands in the line on top, so that lists get the room. */
export const [slot, setSlot] = createSignal<HTMLElement>();
export const Tools = (p: { children: JSX.Element }) => (
  <Show when={slot()}>{(at) => <Portal mount={at()}>{p.children}</Portal>}</Show>
);
export const sayUses = (u: Use) => (u ? `${bytes(u[1])}, ${sayCpu(u)} CPU` : "");
export const useOf = (o: Overview | undefined, all: boolean, p: Pod): Use =>
  o?.uses?.[all ? `${p.namespace}/${p.name}` : p.name];

export type Part = "log" | "pods" | "events" | "about" | "network" | "limits" | "yaml" | "describe";
const PARTS: Record<Part, string> = {
  log: "Log",
  pods: "Pods",
  events: "Events",
  about: "Details",
  network: "Network",
  limits: "Resources",
  yaml: "Manifest",
  describe: "Describe",
};
const [part, setPart] = createSignal<Part>("log");

export { setPart };

/** The part that was looked at last, where a thing has it. */
const partOf = (parts: Part[]) => (parts.includes(part()) ? part() : (parts[0] as Part));

/** What the cluster itself says about a thing, read when it is looked at. */
function Words(props: { c: Connection; of: Thing; what: "describe" | "yaml" }) {
  const [text, { refetch }] = createRead(
    () => JSON.stringify([props.c.name, props.of, props.what]),
    () => ask<{ text: string }>(props.c, "kube.text", { ...props.of, what: props.what }),
  );
  return (
    <Show
      when={text()}
      fallback={
        <Show when={text.error} fallback={<div class="view-empty">Looking…</div>}>
          <Trouble of={text.error} again={() => void refetch()} />
        </Show>
      }
    >
      {(t) => (
        <CodeBox
          label={`${PARTS[props.what]} of ${props.of.name}`}
          kind={props.what === "yaml" ? "yaml" : "text"}
          value={t().text}
        />
      )}
    </Show>
  );
}

/** The frame of all that stands beside a list. */
export function Side(props: {
  c: Connection;
  of: Thing | null;
  title: string;
  parts: Part[];
  said?: Said;
  buttons?: JSX.Element;
  tools?: (part: Part) => JSX.Element;
  children: (part: Part) => JSX.Element;
  menu?: (e: MouseEvent) => void;
  /** What keys do here, and the way back to the list. */
  onKey?: (e: KeyboardEvent) => void;
  close?: () => void;
}) {
  const now = () => partOf(props.parts);
  return (
    <section class="run-main box-side" aria-label={props.title} onKeyDown={(e) => props.onKey?.(e)}>
      <div class="hier-head kube-title">
        <span class="run-name truncate" title={props.title}>
          {props.title}
        </span>
        <span
          class="run-state truncate grow"
          classList={{ bad: props.said?.tone === "bad" }}
          title={props.said?.detail}
        >
          {props.said?.text}
        </span>
        {props.buttons}
        <Show when={props.menu}>
          <button
            type="button"
            class="icon-btn"
            title="More"
            aria-label="More"
            onClick={(e) => props.menu?.(e)}
          >
            <Icon name="more" size={14} />
          </button>
        </Show>
        <Show when={props.close}>
          <button
            type="button"
            class="icon-btn"
            title="Back to the list (Escape)"
            aria-label="Back to the list"
            onClick={() => props.close?.()}
          >
            <Icon name="close" size={13} />
          </button>
        </Show>
      </div>
      <div class="hier-head">
        <span class="kube-parts">
          <For each={props.parts}>
            {(p) => (
              <button
                type="button"
                class="find-toggle"
                classList={{ on: now() === p }}
                aria-pressed={now() === p}
                title={`${PARTS[p]} (${letterOf(p)})`}
                onClick={() => setPart(p)}
              >
                {PARTS[p]}
              </button>
            )}
          </For>
        </span>
        <span class="grow" />
        {props.tools?.(now())}
      </div>
      <Show
        when={(now() === "describe" || now() === "yaml") && props.of}
        fallback={props.children(now())}
      >
        {(of) => <Words c={props.c} of={of()} what={now() as "yaml"} />}
      </Show>
    </section>
  );
}

const sayBox = (b: Box) =>
  b.state === "runs"
    ? `Runs${b.since ? ` ${age(b.since)}` : ""}${b.ready || b.first ? "" : ", not ready"}`
    : b.state === "ended"
      ? `Ended${b.code ? ` with code ${b.code}` : ""}${b.why && b.why !== "Completed" ? `, ${b.why}` : ""}`
      : (b.why ?? "Waits");

function AboutPod(props: { c: Connection; p: Pod; use: Use }) {
  const p = () => props.p;
  const said = () => sayPod(p());
  return (
    <div class="box-about">
      <Facts
        title="Pod"
        of={[
          ["Name", p().name],
          ["State", said().text],
          ["Why", said().detail],
          ["Uses", sayUses(props.use)],
          ["Node", p().node],
          ["Address", p().ip],
          ["Made", when(p().created)],
          ["Restarts", restarts(p()) || ""],
        ]}
      />
      <For each={p().containers}>
        {(b) => (
          <Facts
            title={b.first ? `${b.name}, runs before the others` : b.name}
            of={[
              ["State", sayBox(b)],
              ["Message", b.message],
              ["Image", b.image],
              ["Ports", b.ports?.map((x) => `${x.port}${x.name ? ` ${x.name}` : ""}`).join(", ")],
              ["Debugger", b.debug ? `waits on port ${b.debug}` : ""],
              ["Restarts", b.restarts],
              [
                "Ended last",
                b.last_at &&
                  `${when(b.last_at)}${b.last_why ? `, ${b.last_why}` : ""}${b.last_code ? `, code ${b.last_code}` : ""}`,
              ],
            ]}
          />
        )}
      </For>
    </div>
  );
}

function AboutWork(props: { g: Group }) {
  const w = () => props.g.work;
  return (
    <div class="box-about">
      <Facts
        title={w()?.kind ?? "Pods"}
        of={[
          ["Name", props.g.name],
          ["Namespace", props.g.namespace],
          ["State", w() ? sayWork(w() as never, props.g.pods).text : ""],
          ["Trouble", w()?.trouble],
          ["Images", w()?.images?.join("\n")],
          ["Schedule", w()?.schedule],
          ["Last run", when(w()?.last)],
          ["Chooses pods by", w()?.selector],
          ["Made", when(w()?.created)],
        ]}
      />
    </div>
  );
}

/** One pod, or a workload with all of its pods. */
export function WorkSide(props: {
  c: Connection;
  g: Group;
  pod?: Pod;
  use: Use;
  useOf: (p: Pod) => Use;
  root: string;
  seen: () => boolean;
  menu: (e: MouseEvent) => void;
  /** To one of its pods. */
  go: (id: string) => void;
  onKey: (e: KeyboardEvent) => void;
  close: () => void;
}) {
  const [container, setContainer] = createSignal("");
  const [before, setBefore] = createSignal(false);
  const pods = createMemo(() => (props.pod ? [props.pod] : props.g.pods));
  const id = () => props.pod?.id ?? props.g.id;
  createEffect(
    on(id, () => {
      setContainer("");
      setBefore(false);
    }),
  );
  const boxes = createMemo(() => [
    ...new Set(pods().flatMap((p) => p.containers.map((c) => c.name))),
  ]);
  const ports = () =>
    (pods()[0]?.containers ?? []).filter((b) => !b.first).flatMap((b) => b.ports ?? []);
  const again = () => pods().some((p) => restarts(p) > 0);
  const parts = createMemo((): Part[] => [
    ...(props.pod ? [] : (["pods"] as const)),
    "log",
    ...(props.pod || props.g.work
      ? (["events", "about", "network", "limits", "yaml", "describe"] as const)
      : (["about"] as const)),
  ]);
  const now = () => partOf(parts());
  const log = createKubeLog(
    () => ({
      c: props.c,
      namespace: props.g.namespace,
      name: props.pod?.name ?? props.g.name,
      // The pods of a cron job have nothing in common but it.
      selector: props.pod ? undefined : props.g.work?.selector,
      container: container() || undefined,
      previous: before() && again(),
    }),
    pods,
    () => props.root,
    // Nothing is read for a log that nobody looks at.
    () => props.seen() && now() === "log",
  );
  const said = () =>
    props.pod ? sayPod(props.pod) : props.g.work ? sayWork(props.g.work, props.g.pods) : undefined;
  const thing = (): Thing | null => {
    const kind = props.pod ? "Pod" : props.g.work?.kind;
    return kind
      ? { kind, name: props.pod?.name ?? props.g.name, namespace: props.g.namespace }
      : null;
  };
  return (
    <Side
      c={props.c}
      of={thing()}
      title={props.pod?.name ?? props.g.name}
      onKey={props.onKey}
      close={props.close}
      parts={parts()}
      said={said()}
      menu={props.menu}
      buttons={
        <Show when={props.pod}>
          {(p) => (
            <button
              type="button"
              class="icon-btn"
              title="Open a shell inside"
              aria-label="Open a shell inside"
              disabled={!inside(p())}
              onClick={() => shellIn(props.c, p(), container())}
            >
              <Icon name="terminal" size={14} />
            </button>
          )}
        </Show>
      }
      tools={(part) => (
        <Show when={part === "log"}>
          <Show when={boxes().length > 1}>
            <Select
              label="Container"
              class="kube-box"
              value={container()}
              options={[
                { value: "", label: "All containers" },
                ...boxes().map((b) => ({ value: b, label: b })),
              ]}
              onChange={setContainer}
            />
          </Show>
          <Show when={again()}>
            <button
              type="button"
              class="find-toggle"
              classList={{ on: before() }}
              aria-pressed={before()}
              title="What it said before it was started again"
              onClick={() => setBefore(!before())}
            >
              Before
            </button>
          </Show>
          <log.Tools />
        </Show>
      )}
    >
      {(part) => (
        <Switch>
          <Match when={part === "log"}>
            <Show when={log.empty()}>
              <p class="out-none">{log.empty()}</p>
            </Show>
            <log.Lines />
          </Match>
          <Match when={part === "pods"}>
            <PodTable g={props.g} use={props.useOf} go={props.go} />
          </Match>
          <Match when={part === "about"}>
            <Show when={props.pod} fallback={<AboutWork g={props.g} />}>
              {(p) => <AboutPod c={props.c} p={p()} use={props.use} />}
            </Show>
          </Match>
          <Match when={`${part} ${id()}`} keyed>
            <Show when={thing()}>
              {(t) => (
                <Switch>
                  <Match when={part === "events"}>
                    <EventsOf
                      c={props.c}
                      of={t()}
                      pods={props.pod ? [] : pods()}
                      seen={props.seen}
                    />
                  </Match>
                  <Match when={part === "network"}>
                    <NetworkOf c={props.c} of={t()} ports={ports()} />
                  </Match>
                  <Match when={part === "limits"}>
                    <LimitsOf
                      c={props.c}
                      of={t()}
                      owner={props.pod?.owner}
                      use={props.use}
                      pods={pods().filter(runsNow).length}
                    />
                  </Match>
                </Switch>
              )}
            </Show>
          </Match>
        </Switch>
      )}
    </Side>
  );
}

/** The container one means when one says "inside". */
const inside = (p: Pod, want = "") =>
  p.containers.find((b) => b.state === "runs" && (want ? b.name === want : !b.first));

/** A shell in a container: the good one where there is one. */
export function shellIn(c: Connection, p: Pod, want = "") {
  const b = inside(p, want) ?? inside(p);
  if (!b) return;
  void openShell(
    c,
    `kubectl exec -it ${p.name} -c ${b.name} -- sh -c "command -v bash >/dev/null && exec bash || exec sh"`,
    p.namespace,
    p.name,
  );
}
export const lifetime = (created?: string) =>
  created ? long(Date.now() - Date.parse(created)) : "";
