/** What runs in a namespace: workloads with their pods, and what is chosen beside them. */

import { createEffect, createMemo, createSignal, on, onCleanup, onMount, Show } from "solid-js";
import { askEntry } from "../core/askAgent";
import {
  ALL,
  ask,
  attachTo,
  type Connection,
  forward,
  forwardsOf,
  namespaceOf,
  type Overview,
  openShell,
  stopForward,
} from "../core/kube";
import {
  type Group,
  grouped,
  type Pod,
  restarts,
  runsNow,
  type Said,
  sayPod,
  sayWork,
  shortImage,
} from "../core/kubeText";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { settle } from "../core/read";
import { repoHere } from "../core/running";
import { bytes } from "../core/units";
import { has } from "../core/wild";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";
import { createKeys, createSettled, intoList, KeyLine } from "./kubeKeys";
import {
  lifetime,
  Port,
  sayCpu,
  shellIn,
  type Thing,
  Tools,
  type Use,
  useOf,
  WorkSide,
} from "./kubeSide";
import { Trouble } from "./kubeTrouble";

type Row = { id: string; g: Group; pod?: Pod; under?: boolean };
const KIND: Record<string, string> = {
  Deployment: "",
  StatefulSet: "stateful set",
  DaemonSet: "on each node",
  Job: "job",
  CronJob: "by the clock",
};

const PARTKEYS: [string, string][] = [
  ["L", "Log"],
  ["E", "Events"],
  ["D", "Details"],
  ["N", "Network"],
  ["R", "Resources"],
  ["M", "Manifest"],
];

/** The state of a namespace while it is on screen; hidden, nothing is asked. */
export function createOverview(c: () => Connection, namespace: () => string, seen: () => boolean) {
  const [now, setNow] = createSignal<Overview>();
  const [failed, setFailed] = createSignal<unknown>();
  const [turn, setTurn] = createSignal(0);
  createEffect(
    on([() => c().name, namespace, turn], ([, , t], was) => {
      if (was?.[2] === t) setNow(undefined);
      setFailed(undefined);
      let gone = false;
      let wait = 0;
      let rev = 0;
      const look = async () => {
        let pause = 400;
        if (seen()) {
          try {
            // It answers when something changed, or after some seconds.
            const r = await ask<Overview & { same?: boolean }>(c(), "kube.overview", {
              namespace: namespace(),
              rev,
            });
            if (gone) return;
            if (!r.same) {
              rev = r.rev;
              setNow((last) => settle(last, r));
              setFailed(r.error ?? undefined);
            }
          } catch (e) {
            if (gone) return;
            setFailed(e);
            pause = 5000;
          }
        }
        if (!gone) wait = window.setTimeout(look, pause);
      };
      void look();
      onCleanup(() => {
        gone = true;
        clearTimeout(wait);
      });
    }),
  );
  return { now, failed, again: () => setTurn((n) => n + 1) };
}

const portsOf = (p: Pod | undefined) =>
  (p?.containers ?? []).filter((b) => !b.first).flatMap((b) => b.ports ?? []);

type By = "name" | "ports" | "memory" | "cpu" | "again" | "age" | "state";
/** The bad ones first, when one sorts by it. */
const WORST = { bad: 0, wait: 1, good: 2, off: 3 };

/** Workloads with their pods below them, or, `flat`, all pods as one table. */
export function Workloads(props: {
  c: Connection;
  root: string;
  seen: () => boolean;
  flat?: boolean;
}) {
  const namespace = () => namespaceOf(props.c);
  const all = () => namespace() === ALL;
  const state = createOverview(() => props.c, namespace, props.seen);
  const [words, setWords] = createSignal("");
  const [bad, setBad] = createSignal(false);
  const [opened, setOpened] = createSignal<ReadonlySet<string>>(new Set());
  const [at, setAt] = createSignal("");
  const [open, setOpen] = createSignal(false);
  const [sort, setSort] = createSignal<{ by: By; down: boolean }>({ by: "name", down: false });
  // How long things run is said anew by itself.
  const [clock, setClock] = createSignal(Date.now());
  onMount(() => {
    const t = window.setInterval(() => props.seen() && setClock(Date.now()), 10_000);
    onCleanup(() => clearInterval(t));
  });
  createEffect(
    on(
      [() => props.c.name, namespace, () => props.flat],
      () => {
        setAt("");
        setOpen(false);
        keys.focus();
      },
      { defer: true },
    ),
  );

  const groups = createMemo(() => grouped(state.now()?.work ?? [], state.now()?.pods ?? []));
  const saidOf = (g: Group): Said => {
    if (g.work) return sayWork(g.work, g.pods, clock());
    const worst = g.pods.map((p) => sayPod(p, clock())).find((s) => s.tone === "bad");
    return worst ?? { text: "", tone: g.pods.some(runsNow) ? "good" : "off" };
  };
  // A pod that fails counts although enough others of its workload are ready.
  const fails = (g: Group) =>
    saidOf(g).tone === "bad" || g.pods.some((p) => sayPod(p, clock()).tone === "bad");
  const failing = createMemo(() => groups().filter(fails).length);
  /** What a row is sorted by, for a pod or a workload with all of its pods. */
  const worth = (pods: Pod[], name: string, tone: Said["tone"], created?: string) => {
    const sum = (n: 0 | 1) =>
      pods.reduce((t, p) => t + (useOf(state.now(), all(), p)?.[n] ?? 0), 0);
    switch (sort().by) {
      case "memory":
        return sum(1);
      case "cpu":
        return sum(0);
      case "again":
        return pods.reduce((t, p) => t + restarts(p), 0);
      case "age":
        return -(Date.parse(created ?? "") || 0);
      case "state":
        return WORST[tone];
      default:
        return name;
    }
  };
  const inOrder = <T,>(list: T[], of: (t: T) => string | number): T[] => {
    // By name they come already.
    if (sort().by === "name" && !sort().down) return list;
    const way = sort().down ? -1 : 1;
    return list
      .map((t) => ({ t, w: of(t) }))
      .sort((a, b) => (a.w < b.w ? -way : a.w > b.w ? way : 0))
      .map((x) => x.t);
  };
  const ofPod = (p: Pod) => worth([p], p.name, sayPod(p, clock()).tone, p.created);
  const rows = createMemo((last: Row[] | undefined): Row[] => {
    const want = words().trim().toLowerCase();
    const any = (...s: (string | undefined)[]) => s.some((x) => has(x?.toLowerCase(), want));
    const old = new Map(last?.map((r) => [r.id, r]));
    // The same row stays the same element, so that nothing flickers.
    const row = (r: Row): Row => {
      const was = old.get(r.id);
      return was && was.g === r.g && was.pod === r.pod ? was : r;
    };
    if (props.flat) {
      const pods = groups()
        .flatMap((g) => g.pods.map((pod) => ({ g, pod })))
        .filter(
          ({ pod: p }) =>
            (!bad() || sayPod(p, clock()).tone === "bad") &&
            (!want || any(p.name, p.node, p.ip, p.namespace, ...p.containers.map((b) => b.image))),
        );
      const named =
        sort().by === "name" ? pods.sort((a, b) => (a.pod.name < b.pod.name ? -1 : 1)) : pods;
      return inOrder(named, (r) => ofPod(r.pod)).map(({ g, pod }) => row({ id: pod.id, g, pod }));
    }
    const list = inOrder(groups(), (g) => worth(g.pods, g.name, saidOf(g).tone, g.work?.created));
    return list.flatMap((g) => {
      if (bad() && !fails(g)) return [];
      const own = !want || any(g.name, g.namespace, ...(g.work?.images ?? []));
      const pods = g.pods.filter((p) => own || any(p.name, p.node));
      if (!own && !pods.length) return [];
      const show = opened().has(g.id) || (!!want && !own);
      return [
        row({ id: g.id, g }),
        ...(show ? inOrder(pods, ofPod).map((p) => row({ id: p.id, g, pod: p, under: true })) : []),
      ];
    });
  }, undefined);
  /** What is chosen, also while its row is folded away. */
  const settled = createSettled(at);
  onCleanup(settled.end);
  createEffect(on(at, settled.soon));
  const chosen = createMemo((): { g: Group; pod?: Pod } | undefined => {
    if (!open()) return undefined;
    for (const g of groups()) {
      if (g.id === settled.still()) return { g };
      const pod = g.pods.find((p) => p.id === settled.still());
      if (pod) return { g, pod };
    }
    return undefined;
  });
  const uses = (g: Group): Use =>
    g.pods.reduce<Use>((sum, p) => {
      const u = useOf(state.now(), all(), p);
      return u ? [(sum?.[0] ?? 0) + u[0], (sum?.[1] ?? 0) + u[1]] : sum;
    }, undefined);
  const fold = (id: string) =>
    setOpened((s) => {
      const next = new Set(s);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  /** By a click: what is chosen already goes again. */
  const pick = (id: string) => {
    setOpen(!(open() && at() === id));
    setAt(id);
    settled.now(id);
    keys.focus();
  };
  /** To a pod from the table of its workload, with its row in sight. */
  const toPod = (id: string) => {
    const g = groups().find((x) => x.pods.some((p) => p.id === id));
    if (g && !props.flat) setOpened((s) => new Set(s).add(g.id));
    setAt(id);
    settled.now(id);
    keys.focus();
  };
  const keys = createKeys<Row>({
    rows,
    id: (r) => r.id,
    at,
    go: setAt,
    open,
    setOpen: (x) => {
      settled.now(at());
      setOpen(x);
    },
    deeper: (r) => {
      if (r.pod || !r.g.pods.length) return false;
      if (opened().has(r.id)) setAt((rows()[keys.index() + 1] as Row).id);
      else fold(r.id);
      return true;
    },
    back: (r) => {
      if (r.under) setAt(r.g.id);
      else if (!r.pod && opened().has(r.id)) fold(r.id);
      else return false;
      return true;
    },
    more: (key, r) => {
      const pod = r.pod ?? r.g.pods.find(runsNow);
      if (key === "s" && pod && runsNow(pod)) shellIn(props.c, pod);
      else if (key === "." || key === "contextmenu") {
        const b = document.getElementById(`kube-row-${keys.index()}`)?.getBoundingClientRect();
        if (b) menu(b.left + 40, b.bottom, r);
      } else return false;
      return true;
    },
  });

  const thing = (r: { g: Group; pod?: Pod }): Thing => ({
    kind: r.pod ? "Pod" : (r.g.work?.kind ?? "Pod"),
    name: r.pod?.name ?? r.g.name,
    namespace: r.g.namespace,
  });
  const menu = (x: number, y: number, r: { g: Group; pod?: Pod }) => {
    const p = r.pod;
    const t = thing(r);
    // A job is over before anybody asks it something.
    const reach = p ?? (/^(Deployment|StatefulSet)$/.test(t.kind) ? r.g.pods[0] : undefined);
    const known = forwardsOf(t);
    const items: MenuEntry[] = [
      ...(p
        ? [
            {
              label: "Open a shell inside",
              disabled: !runsNow(p),
              reason: "It does not run",
              run: () => shellIn(props.c, p),
            },
            {
              label: "Attach the debugger",
              disabled: !runsNow(p),
              reason: "It does not run",
              run: () => void attachTo(props.c, p, props.root),
            },
          ]
        : []),
      ...(!p && r.g.pods.length === 1 && runsNow(r.g.pods[0] as Pod)
        ? [
            {
              label: "Attach the debugger",
              run: () => void attachTo(props.c, r.g.pods[0] as Pod, props.root),
            },
          ]
        : []),
      "-",
      ...portsOf(reach).map((x): MenuEntry => {
        const f = known.find((k) => k.port === x.port);
        return f
          ? {
              label: `Stop forwarding port ${x.port}`,
              meta: `localhost:${f.local}`,
              run: () => void stopForward(f.id),
            }
          : {
              label: `Bring port ${x.port} to this computer`,
              meta: x.name,
              run: () => void forward(props.c, t, x.port),
            };
      }),
      "-",
      {
        label: "Terminal in this namespace",
        run: () => void openShell(props.c, "", r.g.namespace),
      },
      { label: "Copy name", run: () => void copyText(t.name, "Name copied") },
      ...askEntry("Ask an agent about it", () => ({
        root: props.root,
        piece: {
          title: `${p ? "Pod" : (r.g.work?.kind ?? "Pod")} ${t.name}`,
          text: JSON.stringify(p ?? { ...r.g.work, pods: r.g.pods }, null, 2),
        },
      })),
      ...(r.g.work?.images?.[0]
        ? [
            {
              label: "Copy image",
              run: () => void copyText(r.g.work?.images?.join("\n") ?? "", "Image copied"),
            },
          ]
        : []),
    ];
    openContextMenu(x, y, items);
  };

  const Dot = (p: { said: Said; under?: boolean }) => (
    <span
      class="run-dot"
      classList={{
        live: p.said.tone === "good",
        bad: p.said.tone === "bad",
        wait: p.said.tone === "wait",
      }}
      style={p.under ? { "margin-left": "38px" } : {}}
    />
  );
  const Line = (p: { r: Row }) => {
    const said = () => (p.r.pod ? sayPod(p.r.pod, clock()) : saidOf(p.r.g));
    const use = () => (p.r.pod ? useOf(state.now(), all(), p.r.pod) : uses(p.r.g));
    const again = () =>
      p.r.pod ? restarts(p.r.pod) : p.r.g.pods.reduce((n, x) => n + restarts(x), 0);
    const reach = () =>
      p.r.pod ??
      (/^(Deployment|StatefulSet)$/.test(p.r.g.work?.kind ?? "") ? p.r.g.pods[0] : undefined);
    return (
      <>
        <Show when={!p.r.pod}>
          <button
            type="button"
            class="icon-btn box-fold"
            classList={{ "kube-none": !p.r.g.pods.length }}
            aria-label={opened().has(p.r.id) ? "Hide the pods" : "Show the pods"}
            aria-expanded={opened().has(p.r.id)}
            tabIndex={-1}
            onClick={(e) => {
              e.stopPropagation();
              fold(p.r.id);
            }}
          >
            <span class="cover-twist" classList={{ shut: !opened().has(p.r.id) }}>
              <Icon name="chevron" size={12} />
            </span>
          </button>
        </Show>
        <Dot said={said()} under={p.r.under} />
        <span
          class="truncate box-name"
          classList={{ "box-project": !p.r.pod }}
          title={p.r.pod?.name ?? p.r.g.name}
        >
          {p.r.pod?.name ?? p.r.g.name}
        </span>
        <Show when={all()}>
          <span class="meta truncate kube-kind">{p.r.under ? "" : p.r.g.namespace}</span>
        </Show>
        <Show when={!props.flat}>
          <span class="meta box-wide kube-kind">
            {p.r.under ? "" : KIND[p.r.g.work?.kind ?? ""]}
          </span>
        </Show>
        <span
          class="meta truncate grow box-wide"
          title={p.r.pod ? p.r.pod.node : p.r.g.work?.images?.join("\n")}
        >
          {p.r.pod ? p.r.pod.node : p.r.g.work?.images?.map(shortImage).join(", ")}
        </span>
        <span class="grow box-thin" />
        <span class="kube-ports">
          {reach() && runsNow(reach() as Pod)
            ? portsOf(reach()).map((x) => (
                <Port c={props.c} of={thing(p.r)} port={x.port} name={x.name} />
              ))
            : null}
        </span>
        <span class="meta num box-wide box-use">{use() ? bytes(use()?.[1]) : ""}</span>
        <span class="meta num box-wide box-cpu" title="Of one processor core">
          {sayCpu(use())}
        </span>
        <span class="meta num box-wide kube-again" title={again() ? "Restarts" : ""}>
          {again() ? `${again()} ×` : ""}
        </span>
        <span class="meta num box-wide kube-age">
          {lifetime(p.r.pod?.created ?? p.r.g.work?.created)}
        </span>
        <span
          class="meta truncate box-when"
          classList={{ bad: said().tone === "bad" }}
          title={said().detail}
        >
          {said().text}
        </span>
      </>
    );
  };

  const Head = (p: { by: By; label: string; class: string }) => (
    <button
      type="button"
      class={`meta kube-sort ${p.class}`}
      title={`Sort by ${p.label.toLowerCase()}`}
      aria-pressed={sort().by === p.by}
      onClick={() => {
        // Of numbers one wants the largest first.
        const down = /memory|cpu|again/.test(p.by);
        setSort((s) => ({ by: p.by, down: s.by === p.by ? !s.down : down }));
        keys.focus();
      }}
    >
      {p.label}
      <Show when={sort().by === p.by && (p.by !== "name" || sort().down)}>
        {sort().down ? " ↓" : " ↑"}
      </Show>
    </button>
  );

  return (
    <>
      <Tools>
        <input
          class="input kube-filter"
          value={words()}
          placeholder="Filter by name, image or node"
          aria-label="Filter"
          onInput={(e) => setWords(e.currentTarget.value)}
          onKeyDown={intoList(keys, () => setWords(""))}
        />
        <Show when={failing() || bad()}>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: bad(), "kube-bad": !!failing() }}
            aria-pressed={bad()}
            title="Only what does not run as it should"
            onClick={() => setBad(!bad())}
          >
            {`In trouble: ${failing()}`}
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="Look again"
          aria-label="Look again"
          onClick={() => state.again()}
        >
          <Icon name="reload" size={14} />
        </button>
      </Tools>
      <Show when={state.failed()}>
        {(e) => (
          <Trouble of={e()} again={() => state.again()} fix={() => void openShell(props.c)} />
        )}
      </Show>
      <Show when={state.now()?.notes.length}>
        <p class="kafka-note meta" title={state.now()?.notes.join("\n")}>
          You may not see everything here:{" "}
          {state
            .now()
            ?.notes.map((n) => /\): (\S+?)(?:\.\S+)? is forbidden/.exec(n)?.[1] ?? "some kinds")
            .join(", ")}
          .
        </p>
      </Show>
      <Show
        when={state.now()?.pods && (!state.failed() || rows().length)}
        fallback={
          <Show when={!state.failed()}>
            <div class="view-empty">Asking {props.c.name}…</div>
          </Show>
        }
      >
        <div class="tests-body">
          <Show
            when={rows().length}
            fallback={
              <div class="view-empty">
                {words() || bad()
                  ? "Nothing fits."
                  : all()
                    ? "Nothing runs in this cluster."
                    : `Nothing runs in ${namespace()}.`}
              </div>
            }
          >
            <div
              class={`${chosen() ? "tests-list" : "grow"} kube-left${props.flat ? " kube-flat" : ""}`}
            >
              <Show when={!chosen()}>
                <div class="row box-row kube-head">
                  <Head by="name" label={props.flat ? "Pod" : "Workload"} class="box-name" />
                  <Show when={all()}>
                    <span class="meta kube-kind">Namespace</span>
                  </Show>
                  <Show when={!props.flat}>
                    <span class="kube-kind" />
                  </Show>
                  <span class="meta grow">{props.flat ? "Node" : "Image"}</span>
                  <span class="meta kube-ports">Ports</span>
                  <Head by="memory" label="Memory" class="num box-use" />
                  <Head by="cpu" label="CPU" class="num box-cpu" />
                  <Head by="again" label="Restarts" class="num kube-again" />
                  <Head by="age" label="Age" class="num kube-age" />
                  <Head by="state" label="State" class="box-when" />
                </div>
              </Show>
              <VirtualList
                items={rows()}
                rowHeight={26}
                class={chosen() ? "tests-list box-list kube-list" : "grow box-list kube-list"}
                role="listbox"
                label={props.flat ? "Pods" : "Workloads"}
                ref={keys.list.ref}
                activeId={keys.list.activeId}
                onKeyDown={keys.list.onKeyDown}
              >
                {(r, i) => (
                  // biome-ignore lint/a11y/useKeyWithClickEvents lint/a11y/useFocusableInteractive: the list has the keys
                  <div
                    role="option"
                    id={`kube-row-${i}`}
                    aria-selected={r.id === at()}
                    class="row box-row"
                    classList={{ on: r.id === at() }}
                    onClick={() => pick(r.id)}
                    onDblClick={() => !r.pod && fold(r.id)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      setAt(r.id);
                      menu(e.clientX, e.clientY, r);
                    }}
                  >
                    <Line r={r} />
                  </div>
                )}
              </VirtualList>
            </div>
          </Show>
          <Show when={chosen()}>
            {(x) => (
              <WorkSide
                c={props.c}
                g={x().g}
                pod={x().pod}
                useOf={(p) => useOf(state.now(), all(), p)}
                go={toPod}
                onKey={keys.side}
                close={() => {
                  setOpen(false);
                  keys.focus();
                }}
                use={x().pod ? useOf(state.now(), all(), x().pod as Pod) : uses(x().g)}
                root={props.root || repoHere()?.root || ""}
                seen={props.seen}
                menu={(e) => {
                  const b = (e.currentTarget as HTMLElement).getBoundingClientRect();
                  menu(b.left, b.bottom + 3, x());
                }}
              />
            )}
          </Show>
        </div>
        <KeyLine
          of={
            props.flat
              ? [
                  ["↑↓", "Move"],
                  ["→", "Open"],
                  ["Esc", "Back"],
                  ...PARTKEYS,
                  ["S", "Shell"],
                  ["/", "Filter"],
                ]
              : [
                  ["↑↓", "Move"],
                  ["→", "Into it"],
                  ["←", "Out"],
                  ["Enter", "Open"],
                  ["P", "Pods"],
                  ...PARTKEYS,
                  ["S", "Shell"],
                  ["/", "Filter"],
                ]
          }
        />
      </Show>
    </>
  );
}
