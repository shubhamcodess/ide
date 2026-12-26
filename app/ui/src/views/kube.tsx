/**
 * The Kubernetes window: clusters under a name, what runs in a namespace, and
 * the way to it (log, port, shell, debugger). It only reads; what changes a
 * cluster is typed into a terminal that is set to it. In production the line on
 * top is tinted. Nothing is asked while the window is hidden.
 */
import { createEffect, createSignal, For, Match, onCleanup, onMount, Show, Switch } from "solid-js";
import { openAddress } from "../core/address";
import {
  ALL,
  choose,
  connect,
  connections,
  current,
  forwards,
  namespaceOf,
  openShell,
  pickNamespace,
  refreshConnections,
  refreshForwards,
  setTab,
  stopForward,
  type Tab,
  tab,
} from "../core/kube";
import { openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { repoHere } from "../core/running";
import { Icon } from "../kit/icons";
import { addConnection, Connections, connectionMenu, Mark } from "./kubeConnections";
import { setSlot, stopEntry } from "./kubeSide";
import { Things } from "./kubeThings";
import { Trouble } from "./kubeTrouble";
import { Workloads } from "./kubeWork";
import type { ViewProps } from "./registry";
// Its head, its forms and its notes look as in the Kafka window.
import "./kafka.css";
import "./kube.css";

const TABS: [Tab, string][] = [
  ["work", "Workloads"],
  ["pods", "Pods"],
  ["network", "Network"],
  ["config", "Config"],
  ["limits", "Quotas"],
  ["events", "Events"],
  ["connections", "Connections"],
];

export function Kube(props: ViewProps) {
  let view: HTMLDivElement | undefined;
  const seen = () => !!view?.offsetParent && document.visibilityState === "visible";
  const [failed, setFailed] = createSignal<unknown>();
  const [tool, { refetch: lookTool }] = createRead(
    () => "tool",
    () => call<{ path: string | null; version?: string; why?: string }>("kube.tool", {}, 30_000),
  );
  const look = async () => {
    try {
      await refreshConnections();
      setFailed(undefined);
    } catch (e) {
      setFailed(e);
    }
  };
  onMount(() => {
    void look();
    let wait = 0;
    const turn = async () => {
      if (seen()) await refreshForwards().catch(() => undefined);
      wait = window.setTimeout(turn, 3000);
    };
    void turn();
    onCleanup(() => clearTimeout(wait));
  });
  createEffect(() => {
    // Nothing to look at yet: the way to get there.
    if (connections()?.length === 0) setTab("connections");
  });
  const root = () => repoHere()?.root ?? props.ws.root ?? "";
  const choice = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        ...(connections() ?? []).map((c) => ({
          label: c.name,
          meta: c.production ? "production" : namespaceOf(c) === ALL ? "all" : namespaceOf(c),
          checked: c.name === current()?.name,
          run: () => choose(c.name),
        })),
        "-",
        { label: "Find a connection…", run: () => void connect() },
        { label: "Add a connection…", run: () => addConnection() },
      ],
      { width: r.width, back: el },
    );
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: keys of all that is in it
    <div
      class="tests-view kafka-view kube-view"
      ref={view}
      onKeyDown={(e) => {
        const to = TABS[Number(e.key) - 1];
        if (!to || e.metaKey || e.ctrlKey || e.altKey) return;
        // Not while one types.
        if ((e.target as HTMLElement).closest("input, textarea, select, .xterm")) return;
        e.preventDefault();
        setTab(to[0]);
      }}
    >
      <div
        class="hier-head kafka-head"
        classList={{ production: !!current()?.production }}
        style={{ "--mark": current()?.color ?? "transparent" }}
      >
        <Show when={current()}>
          {(c) => (
            <>
              <button
                type="button"
                class="select kafka-which"
                aria-haspopup="menu"
                aria-label={`Connection: ${c().name}`}
                title={c().server}
                onClick={(e) => choice(e.currentTarget)}
              >
                <Mark c={c()} />
                <span class="truncate grow">{c().name}</span>
                <Icon name="chevron" size={12} />
              </button>
              <Show when={c().production}>
                <strong class="kafka-prod">Production</strong>
              </Show>
              <button
                type="button"
                class="select kube-namespace"
                aria-label={`Namespace: ${namespaceOf(c())}`}
                title="Choose the namespace"
                onClick={() => void pickNamespace(c())}
              >
                <span class="truncate grow">
                  {namespaceOf(c()) === ALL ? "All namespaces" : namespaceOf(c())}
                </span>
                <Icon name="chevron" size={12} />
              </button>
            </>
          )}
        </Show>
        <span class="kafka-tabs">
          <For each={TABS}>
            {([id, label], i) => (
              <button
                type="button"
                class="find-toggle"
                classList={{ on: tab() === id }}
                aria-pressed={tab() === id}
                title={`${label} (${i() + 1})`}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            )}
          </For>
        </span>
        <span class="kube-tools" ref={setSlot} />
        <Show when={current()}>
          {(c) => (
            <>
              <button
                type="button"
                class="icon-btn"
                title="Terminal with kubectl for this cluster"
                aria-label="Terminal with kubectl for this cluster"
                onClick={() => void openShell(c())}
              >
                <Icon name="terminal" size={14} />
              </button>
              <button
                type="button"
                class="icon-btn"
                title="More for this connection"
                aria-label="More for this connection"
                onClick={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  openContextMenu(r.left, r.bottom + 3, connectionMenu(c()), {
                    back: e.currentTarget,
                  });
                }}
              >
                <Icon name="more" size={14} />
              </button>
            </>
          )}
        </Show>
      </div>
      <Show when={forwards().length}>
        <section class="kube-forwards" aria-label="Ports on this computer">
          <For each={forwards()}>
            {(f) => (
              <span
                class="kube-forward"
                classList={{ bad: f.is === "ended", wait: f.is === "again" }}
                title={[
                  `${f.connection}, ${f.namespace === ALL ? "" : f.namespace || "its own namespace"}`,
                  f.is === "again" ? "Connects again…" : "",
                  f.why,
                ]
                  .filter(Boolean)
                  .join("\n")}
              >
                <button
                  type="button"
                  class="run-port"
                  aria-haspopup="menu"
                  disabled={f.is === "ended"}
                  onClick={(e) =>
                    void openAddress(e.currentTarget, { port: f.local }, stopEntry(f.id))
                  }
                >
                  {`localhost:${f.local}`}
                </button>
                <span class="truncate">{`${f.name}:${f.port}`}</span>
                <Show when={f.production}>
                  <span class="kafka-prod">Production</span>
                </Show>
                <button
                  type="button"
                  class="icon-btn"
                  title="Stop"
                  aria-label={`Stop localhost:${f.local}`}
                  onClick={() => void stopForward(f.id)}
                >
                  <Icon name="close" size={12} />
                </button>
              </span>
            )}
          </For>
        </section>
      </Show>
      <Switch>
        <Match when={tool() && !tool()?.path}>
          <NoTool why={tool()?.why ?? ""} again={() => void lookTool()} />
        </Match>
        <Match when={failed()}>
          <Trouble of={failed()} again={() => void look()} />
        </Match>
        <Match when={!connections()}>
          <div class="view-empty">Looking…</div>
        </Match>
        <Match when={tab() === "connections" || !current()}>
          <Connections />
        </Match>
        <Match when={current()?.missing && current()}>
          {(c) => (
            <div class="kafka-trouble" role="alert">
              <p class="bad">The kubeconfig of {c().name} is gone, or its context is.</p>
              <button type="button" class="btn sm" onClick={() => setTab("connections")}>
                Connections
              </button>
            </div>
          )}
        </Match>
        <Match when={(tab() === "work" || tab() === "pods") && current()}>
          {(c) => <Workloads c={c()} root={root()} seen={seen} flat={tab() === "pods"} />}
        </Match>
        <Match when={tab()} keyed>
          {(t) => (
            <Show when={current()}>
              {(c) => <Things c={c()} part={t as "network"} seen={seen} />}
            </Show>
          )}
        </Match>
      </Switch>
    </div>
  );
}

/** Nothing works without the program everybody uses for it. */
function NoTool(props: { why: string; again: () => void }) {
  const [path, setPath] = createSignal("");
  const install = /Mac/.test(navigator.platform)
    ? "brew install kubectl"
    : /Win/.test(navigator.platform)
      ? "winget install -e --id Kubernetes.kubectl"
      : "";
  return (
    <form
      class="view-empty box-none"
      onSubmit={async (e) => {
        e.preventDefault();
        await call("settings.set", { key: "kube.kubectl", value: path().trim() || null });
        props.again();
      }}
    >
      <p>
        This window works with kubectl, the program that everybody uses for Kubernetes. It was not
        found on this computer.
      </p>
      <Show when={install}>
        <p>
          Install it with <code class="mono selectable">{install}</code>, or say where it is:
        </p>
      </Show>
      <div class="kafka-file">
        <input
          class="input mono grow"
          aria-label="Where kubectl is"
          placeholder="/usr/local/bin/kubectl"
          spellcheck={false}
          value={path()}
          onInput={(e) => setPath(e.currentTarget.value)}
        />
        <button type="submit" class="btn primary">
          {path().trim() ? "Use this one" : "Look again"}
        </button>
      </div>
      <p class="meta">{props.why}</p>
    </form>
  );
}
