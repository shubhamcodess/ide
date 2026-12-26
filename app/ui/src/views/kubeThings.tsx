/** Services and addresses, config maps and secrets, and what the cluster reports. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { ALL, ask, type Connection, namespaceOf, openShell } from "../core/kube";
import { age } from "../core/kubeText";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { createRead } from "../core/read";
import { copyText } from "../editor/fileActions";
import { CodeBox } from "../kit/CodeBox";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { VirtualList } from "../kit/VirtualList";
import { Facts } from "./containerSide";
import { lifetime, Port, Side, Tools } from "./kubeSide";
import { Trouble } from "./kubeTrouble";

interface Item {
  kind: "Service" | "Ingress" | "ConfigMap" | "Secret" | "Event";
  name: string;
  namespace: string;
  created?: string;
  type?: string;
  ip?: string;
  ports?: { port: number; name: string; to?: number | string }[];
  outside?: string[];
  rules?: { host: string; url: string; path: string; to: string }[];
  keys?: string[];
  at?: string;
  warns?: boolean;
  why?: string;
  message?: string;
  times?: number;
  of?: { kind: string; name: string };
  id?: string;
}
export type PartName = "network" | "config" | "events";
const EMPTY: Record<PartName, string> = {
  network: "No services or addresses here.",
  config: "No config maps or secrets here.",
  events: "Nothing was reported in the last hour or so.",
};
/** Events come and go; the rest stands still. */
const LOOK_MS: Record<PartName, number> = { network: 30_000, config: 60_000, events: 8_000 };
const KIND = { Service: "service", Ingress: "address", ConfigMap: "config map", Secret: "secret" };
const idOf = (t: Item) => t.id ?? `${t.namespace}/${t.kind}/${t.name}`;

export function Things(props: { c: Connection; part: PartName; seen: () => boolean }) {
  const [words, setWords] = createSignal("");
  const [warns, setWarns] = createSignal(false);
  const [at, setAt] = createSignal("");
  const [read, { refetch }] = createRead(
    () => JSON.stringify([props.c.name, namespaceOf(props.c), props.part]),
    () => ask<{ things: Item[]; notes: string[] }>(props.c, "kube.things", { part: props.part }),
  );
  // What was read for another place is not shown for this one.
  const [shown, setShown] = createSignal("");
  const key = () => `${props.c.name}\n${namespaceOf(props.c)}\n${props.part}`;
  createEffect(on(read, (r) => r && !read.error && setShown(key())));
  createEffect(on(key, () => setAt(""), { defer: true }));
  onMount(() => {
    let wait = 0;
    const turn = async () => {
      if (props.seen() && !read.loading) await refetch();
      wait = window.setTimeout(turn, LOOK_MS[props.part]);
    };
    wait = window.setTimeout(turn, LOOK_MS[props.part]);
    onCleanup(() => clearTimeout(wait));
  });
  const rows = createMemo(() => {
    const want = words().trim().toLowerCase();
    return (read()?.things ?? []).filter(
      (t) =>
        (!warns() || t.warns) &&
        (!want ||
          [
            t.name,
            t.namespace,
            t.why,
            t.message,
            t.of?.name,
            ...(t.keys ?? []),
            ...(t.rules ?? []).map((r) => r.host),
          ].some((x) => x?.toLowerCase().includes(want))),
    );
  });
  const chosen = () => read()?.things.find((t) => idOf(t) === at());
  const ready = () => shown() === key();

  const Line = (p: { t: Item }) => {
    const t = () => p.t;
    if (props.part === "events")
      return (
        <>
          <span class="run-dot" classList={{ bad: t().warns }} />
          <span class="meta kube-ago">{age(t().at)}</span>
          <span class="truncate box-name" title={`${t().of?.kind} ${t().of?.name}`}>
            {t().of?.name}
          </span>
          <span class="meta truncate" classList={{ bad: t().warns }}>
            {t().why}
          </span>
          <span class="meta truncate grow" title={t().message}>
            {t().message}
          </span>
          <span class="meta num">{(t().times ?? 0) > 1 ? `${t().times} ×` : ""}</span>
        </>
      );
    return (
      <>
        <span class="truncate box-name box-project" title={t().name}>
          {t().name}
        </span>
        <Show when={namespaceOf(props.c) === ALL}>
          <span class="meta truncate kube-kind">{t().namespace}</span>
        </Show>
        <span class="meta kube-kind">{KIND[t().kind as "Service"]}</span>
        <span class="meta truncate grow">
          {t().kind === "Service"
            ? t().outside?.join(", ") || (t().type === "ClusterIP" ? "" : t().type)
            : t().kind === "Ingress"
              ? [...new Set(t().rules?.map((r) => r.host || "any host"))].join(", ")
              : t().keys?.join(", ") || "empty"}
        </span>
        <span class="kube-ports">
          <Show when={t().kind === "Service"}>
            <For each={t().ports}>
              {(x) => <Port c={props.c} of={t()} port={x.port} name={x.name} />}
            </For>
          </Show>
        </span>
        <span class="meta num box-wide kube-age">{lifetime(t().created)}</span>
      </>
    );
  };

  return (
    <>
      <Tools>
        <input
          class="input kube-filter"
          value={words()}
          placeholder="Filter"
          aria-label="Filter"
          onInput={(e) => setWords(e.currentTarget.value)}
        />
        <Show when={props.part === "events"}>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: warns() }}
            aria-pressed={warns()}
            onClick={() => setWarns(!warns())}
          >
            Warnings
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="Look again"
          aria-label="Look again"
          onClick={() => void refetch()}
        >
          <Icon name="reload" size={14} />
        </button>
      </Tools>
      <Show when={read.error}>
        {(e) => (
          <Trouble of={e()} again={() => void refetch()} fix={() => void openShell(props.c)} />
        )}
      </Show>
      <For each={ready() ? read()?.notes : []}>
        {(n) => (
          <p class="kafka-note meta" title={n}>
            {/secrets/.test(n)
              ? "You may not see the secrets here."
              : "You may not see everything here."}
          </p>
        )}
      </For>
      <Show
        when={ready()}
        fallback={
          <Show when={!read.error}>
            <div class="view-empty">Asking {props.c.name}…</div>
          </Show>
        }
      >
        <div class="tests-body">
          <Show
            when={rows().length}
            fallback={
              <div class="view-empty">
                {words() || warns() ? "Nothing fits." : EMPTY[props.part]}
              </div>
            }
          >
            <VirtualList
              items={rows()}
              rowHeight={26}
              class={chosen() ? "tests-list box-list kube-list" : "grow box-list kube-list"}
              role="listbox"
              label={props.part}
            >
              {(t) => (
                <div
                  role="option"
                  tabIndex={0}
                  aria-selected={idOf(t) === at()}
                  class="row box-row"
                  classList={{ on: idOf(t) === at() }}
                  onClick={() => setAt(at() === idOf(t) ? "" : idOf(t))}
                  onKeyDown={(e) => {
                    if (e.target !== e.currentTarget) return;
                    if (e.key === "Enter") setAt(at() === idOf(t) ? "" : idOf(t));
                    else if (e.key === "ArrowDown" || e.key === "ArrowUp")
                      (
                        (e.key === "ArrowDown"
                          ? e.currentTarget.nextElementSibling
                          : e.currentTarget.previousElementSibling) as HTMLElement | null
                      )?.focus();
                    else return;
                    e.preventDefault();
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenu(e.clientX, e.clientY, [
                      {
                        label: "Copy name",
                        run: () => void copyText(t.of?.name ?? t.name, "Name copied"),
                      },
                      ...(t.message
                        ? [
                            {
                              label: "Copy message",
                              run: () => void copyText(t.message ?? "", "Message copied"),
                            },
                          ]
                        : []),
                    ]);
                  }}
                >
                  <Line t={t} />
                </div>
              )}
            </VirtualList>
          </Show>
          <Show when={chosen()}>
            {(t) => (
              <Side
                c={props.c}
                of={t().kind === "Event" ? null : t()}
                title={t().of?.name ?? t().name}
                parts={
                  t().kind === "Event"
                    ? ["about"]
                    : t().kind === "Secret"
                      ? ["about", "describe"]
                      : ["about", "describe", "yaml"]
                }
              >
                {() => <About c={props.c} t={t()} />}
              </Side>
            )}
          </Show>
        </div>
      </Show>
    </>
  );
}

function About(props: { c: Connection; t: Item }) {
  const t = () => props.t;
  const made = () => t().created && new Date(t().created ?? "").toLocaleString();
  return (
    <Show when={t().kind !== "ConfigMap"} fallback={<ConfigMap c={props.c} t={t()} />}>
      <Show when={t().kind !== "Secret"} fallback={<Secret c={props.c} t={t()} />}>
        <div class="box-about">
          <Show when={t().kind === "Event"}>
            <Facts
              title={t().why ?? "Event"}
              of={[
                ["About", `${t().of?.kind} ${t().of?.name}`],
                ["Namespace", t().namespace],
                ["Last", t().at && new Date(t().at ?? "").toLocaleString()],
                ["Times", t().times],
                ["Message", t().message],
              ]}
            />
          </Show>
          <Show when={t().kind === "Service"}>
            <Facts
              title="Service"
              of={[
                ["Name", t().name],
                ["Namespace", t().namespace],
                ["Kind", t().type],
                ["In the cluster", `${t().name}.${t().namespace}.svc`],
                ["Address", t().ip],
                ["From outside", t().outside?.join("\n")],
                [
                  "Ports",
                  t()
                    .ports?.map(
                      (p) =>
                        `${p.port}${p.name ? ` ${p.name}` : ""}${p.to && p.to !== p.port ? `, leads to ${p.to}` : ""}`,
                    )
                    .join("\n"),
                ],
                ["Made", made()],
              ]}
            />
          </Show>
          <Show when={t().kind === "Ingress"}>
            <h3 class="section-label">Addresses</h3>
            <div class="facts">
              <For each={t().rules}>
                {(r) => (
                  <>
                    <Show when={r.url} fallback={<span class="mono">{r.path || "/"}</span>}>
                      <button
                        type="button"
                        class="run-port mono kube-link"
                        title="Open in the browser"
                        onClick={() => void openWeb(r.url)}
                      >
                        {r.url}
                      </button>
                    </Show>
                    <span class="mono">{r.to}</span>
                  </>
                )}
              </For>
            </div>
          </Show>
        </div>
      </Show>
    </Show>
  );
}

const kindOf = (key: string) =>
  /\.ya?ml$/.test(key)
    ? "yaml"
    : /\.json$/.test(key)
      ? "json"
      : /\.xml$/.test(key)
        ? "xml"
        : "text";

/** Files of a config map are read one at a time, single values all at once. */
function ConfigMap(props: { c: Connection; t: Item }) {
  const [data] = createRead(
    () => idOf(props.t),
    () => ask<{ data: Record<string, string> | null }>(props.c, "kube.data", { ...props.t }),
  );
  const all = () => Object.entries(data()?.data ?? {});
  const files = () => all().filter(([, v]) => v.includes("\n"));
  const values = () => all().filter(([, v]) => !v.includes("\n"));
  const [at, setAt] = createSignal("");
  const file = () => files().find(([k]) => k === at()) ?? files()[0];
  return (
    <Show
      when={data()}
      fallback={
        <Show when={data.error} fallback={<div class="view-empty">Looking…</div>}>
          <Trouble of={data.error} />
        </Show>
      }
    >
      <div class="kube-config">
        <Show when={values().length}>
          <div class="box-about">
            <Facts title="Values" of={values().map(([k, v]) => [k, v || "(empty)"])} />
          </div>
        </Show>
        <Show when={file()}>
          {(f) => (
            <>
              <div class="hier-head">
                <Select
                  label="File"
                  value={f()[0]}
                  options={files().map(([k]) => ({ value: k, label: k }))}
                  onChange={setAt}
                />
                <span class="grow" />
                <button
                  type="button"
                  class="icon-btn"
                  title="Copy"
                  aria-label={`Copy ${f()[0]}`}
                  onClick={() => void copyText(f()[1], "Copied")}
                >
                  <Icon name="copy" size={13} />
                </button>
              </div>
              <CodeBox label={f()[0]} kind={kindOf(f()[0])} value={f()[1]} />
            </>
          )}
        </Show>
        <Show when={!all().length}>
          <div class="view-empty">It holds no text.</div>
        </Show>
      </div>
    </Show>
  );
}

/** A value leaves the cluster when somebody asks for it, and is forgotten with the view. */
function Secret(props: { c: Connection; t: Item }) {
  const [open, setOpen] = createSignal<Record<string, string>>({});
  createEffect(
    on(
      () => idOf(props.t),
      () => setOpen({}),
    ),
  );
  const get = async (key: string) => {
    try {
      const r = await ask<{ value: string }>(props.c, "kube.data", { ...props.t, key });
      return r.value;
    } catch (e) {
      notify({ kind: "error", text: (await import("../core/kube")).said(e) });
      return null;
    }
  };
  return (
    <div class="box-about">
      <Facts
        title="Secret"
        of={[
          ["Name", props.t.name],
          ["Namespace", props.t.namespace],
          ["Kind", props.t.type],
        ]}
      />
      <h3 class="section-label">Values</h3>
      <For each={props.t.keys} fallback={<p class="meta kafka-note">It holds none.</p>}>
        {(k) => (
          <div class="row kube-secret">
            <span class="mono truncate kube-key" title={k}>
              {k}
            </span>
            <span class="mono grow kube-value" classList={{ selectable: k in open() }}>
              {k in open() ? open()[k] || "(empty)" : "••••••••"}
            </span>
            <button
              type="button"
              class="btn ghost sm"
              onClick={async () => {
                if (k in open()) {
                  const { [k]: _, ...rest } = open();
                  return setOpen(rest);
                }
                const v = await get(k);
                if (v !== null) setOpen({ ...open(), [k]: v });
              }}
            >
              {k in open() ? "Hide" : "Show"}
            </button>
            <button
              type="button"
              class="btn ghost sm"
              onClick={async () => {
                const v = open()[k] ?? (await get(k));
                if (v !== null) void copyText(v, "Value copied");
              }}
            >
              Copy
            </button>
          </div>
        )}
      </For>
    </div>
  );
}
