/**
 * The Kafka window: clusters, their topics and consumer groups, the shape of
 * Streams applications and where topics stand in the code. One line on top says
 * which cluster is meant and what it allows; in production all of it is tinted,
 * so that nobody writes there without having seen it. Nothing is asked while
 * the window is hidden.
 */
import { createEffect, createSignal, For, Match, on, onMount, Show, Switch } from "solid-js";
import {
  type Asking,
  asking,
  type Cluster,
  canUnlock,
  choose,
  clusters,
  current,
  locked,
  message,
  place,
  plainly,
  refreshClusters,
  sayWrites,
  setTab,
  type Tab,
  tab,
} from "../core/kafka";
import { openContextMenu } from "../core/menu";
import { Icon } from "../kit/icons";
import { Clusters, clusterMenu, editCluster } from "./kafkaClusters";
import { Groups } from "./kafkaGroups";
import { Links, Streams } from "./kafkaStreams";
import { Topics } from "./kafkaTopics";
import "./kafka.css";

const TABS: [Tab, string][] = [
  ["topics", "Topics"],
  ["groups", "Consumer groups"],
  ["streams", "Streams"],
  ["code", "In the code"],
  ["clusters", "Clusters"],
];

/** The colour somebody gave a cluster; it is never the only sign. */
export const Mark = (p: { c: Pick<Cluster, "color"> }) => (
  <span class="kafka-mark" style={p.c.color ? { background: p.c.color } : {}} />
);

/** What went wrong, what to do, and the client's own words below. */
export function Trouble(props: { of: unknown; again?: () => void }) {
  const said = () => plainly(props.of);
  return (
    <div class="kafka-trouble" role="alert">
      <p class="bad selectable">{said().text}</p>
      <Show when={said().detail}>
        <p class="meta selectable">{said().detail}</p>
      </Show>
      <Show when={props.again}>
        <button type="button" class="btn sm" onClick={() => props.again?.()}>
          Try again
        </button>
      </Show>
    </div>
  );
}

/** Beside what writes: why it cannot, and the way to change that. */
export function Locked(props: { c: Cluster }) {
  return (
    <Show when={locked(props.c)}>
      <span class="kafka-locked">
        <Icon name="lock" size={13} />
        <span class="truncate" title={locked(props.c)}>
          {locked(props.c)}
        </span>
        <Show when={canUnlock(props.c)}>
          <button type="button" class="btn ghost sm" onClick={() => editCluster(props.c)}>
            Allow writing…
          </button>
        </Show>
      </span>
    </Show>
  );
}

/** The question before a write. It stands in the window, below the cluster's name. */
function Ask(props: { of: Asking }) {
  const [typed, setTyped] = createSignal("");
  const ready = () => !props.of.word || typed() === props.of.word;
  return (
    <form
      class="kafka-ask"
      classList={{ production: props.of.cluster.production }}
      style={{ "--mark": props.of.cluster.color ?? "var(--c-warn)" }}
      onSubmit={(e) => {
        e.preventDefault();
        if (ready()) props.of.answer(true);
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.stopPropagation();
        props.of.answer(false);
      }}
    >
      <Mark c={props.of.cluster} />
      <strong>
        {props.of.cluster.name}
        {props.of.cluster.production ? ", production" : ""}
      </strong>
      <Show when={props.of.word} fallback={<span class="grow">{`Really ${props.of.what}?`}</span>}>
        <span>
          Type <span class="mono selectable">{props.of.word}</span> to {props.of.what}
        </span>
        <input
          class="input mono grow"
          aria-label={`Type ${props.of.word} to confirm`}
          value={typed()}
          spellcheck={false}
          autocomplete="off"
          ref={(el) => queueMicrotask(() => el.focus())}
          onInput={(e) => setTyped(e.currentTarget.value)}
        />
      </Show>
      <button
        type="submit"
        class={`btn ${props.of.danger ? "danger" : "primary"}`}
        disabled={!ready()}
        ref={(el) => !props.of.word && queueMicrotask(() => el.focus())}
      >
        {props.of.action}
      </button>
      <button type="button" class="btn" onClick={() => props.of.answer(false)}>
        Cancel
      </button>
    </form>
  );
}

export function Kafka() {
  const [failed, setFailed] = createSignal("");
  const look = async () => {
    try {
      await refreshClusters();
      setFailed("");
    } catch (e) {
      setFailed(message(e));
    }
  };
  onMount(() => {
    createEffect(on(place, () => void look()));
  });
  // Another cluster, or another part: a question that stood there is off.
  createEffect(on([() => current()?.name, tab], () => asking()?.answer(false), { defer: true }));
  const needs = () => tab() === "topics" || tab() === "groups";
  const choice = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        ...(clusters() ?? []).map((c) => ({
          label: c.name,
          meta: c.production ? "production" : sayWrites(c),
          checked: c.name === current()?.name,
          run: () => choose(c.name),
        })),
        "-",
        { label: "Add a cluster…", run: () => editCluster() },
      ],
      { width: r.width, back: el },
    );
  };
  return (
    <div class="tests-view kafka-view">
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
                aria-label={`Cluster: ${c().name}`}
                onClick={(e) => choice(e.currentTarget)}
              >
                <Mark c={c()} />
                <span class="truncate grow">{c().name}</span>
                <Icon name="chevron" size={12} />
              </button>
              <Show when={c().production}>
                <strong class="kafka-prod">Production</strong>
              </Show>
              <span class="meta kafka-may">{sayWrites(c())}</span>
            </>
          )}
        </Show>
        <span class="kafka-tabs">
          <For each={TABS}>
            {([id, label]) => (
              <button
                type="button"
                class="find-toggle"
                classList={{ on: tab() === id }}
                aria-pressed={tab() === id}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            )}
          </For>
        </span>
        <span class="grow" />
        <Show when={current()}>
          {(c) => (
            <button
              type="button"
              class="icon-btn"
              title="More for this cluster"
              aria-label="More for this cluster"
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                openContextMenu(r.left, r.bottom + 3, clusterMenu(c()), { back: e.currentTarget });
              }}
            >
              <Icon name="more" size={14} />
            </button>
          )}
        </Show>
      </div>
      <Show when={asking()} keyed>
        {(q) => <Ask of={q} />}
      </Show>
      <Switch>
        <Match when={failed()}>
          <Trouble of={failed()} again={() => void look()} />
        </Match>
        <Match when={!clusters()}>
          <div class="view-empty">Looking…</div>
        </Match>
        <Match when={tab() === "clusters" || (needs() && !current())}>
          <Clusters />
        </Match>
        <Match when={tab() === "streams"}>
          <Streams />
        </Match>
        <Match when={tab() === "code"}>
          <Links />
        </Match>
        <Match when={current()?.name} keyed>
          <Show when={tab() === "topics"} fallback={<Groups c={current() as Cluster} />}>
            <Topics c={current() as Cluster} />
          </Show>
        </Match>
      </Switch>
    </div>
  );
}
