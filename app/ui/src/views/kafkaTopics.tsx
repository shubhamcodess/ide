/** Topics of a cluster at the left, the chosen one beside them: messages, sending, partitions, settings, code. */

import { createEffect, createMemo, createSignal, For, Match, on, Show, Switch } from "solid-js";
import {
  ask,
  type Cluster,
  count,
  locked,
  many,
  mayWrite,
  message,
  type Part,
  part,
  setPart,
  setTopic,
  topic,
} from "../core/kafka";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { has } from "../core/wild";
import { copyText } from "../editor/fileActions";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { Locked, Trouble } from "./kafka";
import { Messages } from "./kafkaMessages";
import { Send } from "./kafkaSend";
import { LinksOf } from "./kafkaStreams";

export interface TopicRow {
  name: string;
  partitions: number;
  replication: number;
  under_replicated: number;
  internal: boolean;
  messages?: number;
}
const PARTS: [Part, string][] = [
  ["messages", "Messages"],
  ["send", "Send"],
  ["partitions", "Partitions"],
  ["settings", "Settings"],
  ["code", "In the code"],
];
const [wide, setWide] = remembered("kafka.topics", 280);
const [internal, setInternal] = remembered("kafka.internal", false);
const ROW = 26;

export function Topics(props: { c: Cluster }) {
  const c = () => props.c;
  const [words, setWords] = createSignal("");
  const [making, setMaking] = createSignal(false);
  let list: HTMLDivElement | undefined;
  const [topics, { refetch }] = createRead(
    () => ({ internal: internal(), of: `${c().name} ${c().bootstrap.join()}` }),
    (q) =>
      ask<{ topics: TopicRow[]; brokers: unknown[] }>(c(), "kafka.topics", {
        internal: q.internal,
      }),
  );
  const rows = createMemo(() => {
    const want = words().toLowerCase().split(/\s+/).filter(Boolean);
    return (topics()?.topics ?? []).filter((t) => want.every((w) => has(t.name.toLowerCase(), w)));
  });
  const chosen = () => topics()?.topics.find((t) => t.name === topic());
  const at = () => rows().findIndex((t) => t.name === topic());
  const go = (to: number) => {
    const row = rows()[Math.max(0, Math.min(rows().length - 1, to))];
    if (!row) return;
    setTopic(row.name);
    revealRow(list, at(), ROW);
  };
  const remove = async (name: string) => {
    const yes = await mayWrite(c(), {
      what: "delete this topic with all its messages",
      action: "Delete the topic",
      word: name,
      danger: true,
    });
    if (!yes) return;
    try {
      await ask(c(), "kafka.topic.delete", { topic: name, ...yes });
      if (topic() === name) setTopic("");
      notify({ kind: "success", text: `${name} is deleted.` });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
    await refetch();
  };
  const menu = (name: string): MenuEntry[] => {
    const show = (p: Part) => () => {
      setTopic(name);
      setPart(p);
    };
    return [
      ...PARTS.map(([id, label]) => ({
        label: id === "send" ? "Send a message" : label,
        run: show(id),
      })),
      "-",
      { label: "Copy name", run: () => void copyText(name, "Name copied") },
      "-",
      {
        label: "Delete…",
        danger: true,
        disabled: c().production || !!locked(c()),
        reason: c().production
          ? "Topics of a production cluster are not deleted from here"
          : locked(c()),
        run: () => void remove(name),
      },
    ];
  };
  return (
    <div class="kafka-body" classList={{ inside: !!topic() || making() }}>
      <div class="kafka-side" style={{ "--wide": `${wide()}px` }}>
        <div class="hier-head">
          <input
            class="input grow"
            value={words()}
            placeholder={
              topics() ? `Find in ${many(topics()?.topics.length ?? 0, "topic")}` : "Find"
            }
            aria-label="Find a topic"
            onInput={(e) => setWords(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && words()) {
                e.stopPropagation();
                setWords("");
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                go(at());
                list?.focus();
              } else if (e.key === "Enter") go(at());
            }}
          />
          <button
            type="button"
            class="icon-btn"
            title="New topic"
            aria-label="New topic"
            onClick={() => setMaking(true)}
          >
            <Icon name="plus" size={14} />
          </button>
          <button
            type="button"
            class="icon-btn"
            title="More for the list"
            aria-label="More for the list"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              openContextMenu(
                r.left,
                r.bottom + 3,
                [
                  { label: "Look again", run: () => void refetch() },
                  {
                    label: "Topics of Kafka itself",
                    checked: internal(),
                    run: () => setInternal(!internal()),
                  },
                ],
                { back: e.currentTarget },
              );
            }}
          >
            <Icon name="more" size={14} />
          </button>
        </div>
        <Switch>
          <Match when={topics.error && !topics()}>
            <Trouble of={topics.error} again={() => void refetch()} />
          </Match>
          <Match when={!topics()}>
            <div class="view-empty">Asking the brokers…</div>
          </Match>
          <Match when={!rows().length}>
            <div class="view-empty">
              {words() ? "Nothing fits." : "No topics yet. Make one with the plus above."}
            </div>
          </Match>
          <Match when={true}>
            <Show when={topics.error}>
              <p class="kafka-note bad">{message(topics.error)}</p>
            </Show>
            <VirtualList
              items={rows()}
              rowHeight={ROW}
              class="grow"
              role="listbox"
              label="Topics"
              ref={(el) => {
                list = el;
              }}
              activeId={at() >= 0 ? `kafka-topic-${at()}` : undefined}
              onKeyDown={(e) => {
                if (e.key === "ArrowDown") go(at() + 1);
                else if (e.key === "ArrowUp") go(at() - 1);
                else if (e.key === "Home") go(0);
                else if (e.key === "End") go(rows().length - 1);
                else return;
                e.preventDefault();
              }}
            >
              {(t, i) => (
                // biome-ignore lint/a11y/useFocusableInteractive lint/a11y/useKeyWithClickEvents: the list has the keyboard
                <div
                  id={`kafka-topic-${i}`}
                  role="option"
                  aria-selected={t.name === topic()}
                  class="row box-row"
                  classList={{ on: t.name === topic() }}
                  title={`${t.name}\n${many(t.partitions, "partition")}, ${
                    t.replication === 1 ? "no copies" : `kept ${t.replication} times`
                  }${t.under_replicated ? `\n${t.under_replicated} without all copies` : ""}`}
                  onClick={() => setTopic(t.name)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenu(e.clientX, e.clientY, menu(t.name));
                  }}
                >
                  <span class="truncate grow">{t.name}</span>
                  <Show when={t.under_replicated}>
                    <span class="s-warn">
                      <Icon name="warning" size={13} />
                    </span>
                  </Show>
                  <span class="meta num">{t.partitions}</span>
                </div>
              )}
            </VirtualList>
          </Match>
        </Switch>
      </div>
      <Grip
        label="Width of the topics"
        size={wide()}
        min={160}
        max={620}
        grows="right"
        set={setWide}
      />
      <div class="kafka-main">
        <Switch
          fallback={
            <div class="view-empty">Choose a topic to see its messages, or to send one.</div>
          }
        >
          <Match when={making()}>
            <NewTopic
              c={c()}
              done={async (name) => {
                setMaking(false);
                if (!name) return;
                await refetch();
                setTopic(name);
              }}
            />
          </Match>
          <Match when={topic()} keyed>
            {(name) => (
              <>
                <div class="hier-head">
                  <button
                    type="button"
                    class="icon-btn kafka-back"
                    title="Back to the topics"
                    aria-label="Back to the topics"
                    onClick={() => setTopic("")}
                  >
                    <Icon name="list" size={14} />
                  </button>
                  <strong class="truncate kafka-title" title={name}>
                    {name}
                  </strong>
                  <span class="kafka-tabs">
                    <For each={PARTS}>
                      {([id, label]) => (
                        <button
                          type="button"
                          class="find-toggle"
                          classList={{ on: part() === id }}
                          aria-pressed={part() === id}
                          onClick={() => setPart(id)}
                        >
                          {label}
                        </button>
                      )}
                    </For>
                  </span>
                  <span class="grow" />
                  <button
                    type="button"
                    class="icon-btn"
                    title="More for this topic"
                    aria-label="More for this topic"
                    onClick={(e) => {
                      const r = e.currentTarget.getBoundingClientRect();
                      openContextMenu(r.left, r.bottom + 3, menu(name).slice(PARTS.length + 1), {
                        back: e.currentTarget,
                      });
                    }}
                  >
                    <Icon name="more" size={14} />
                  </button>
                </div>
                <Switch>
                  <Match when={topics() && !chosen() && !name.startsWith("_")}>
                    <div class="view-empty">{`${c().name} has no topic named ${name}.`}</div>
                  </Match>
                  <Match when={part() === "messages"}>
                    <Messages c={c()} topic={name} partitions={chosen()?.partitions ?? 0} />
                  </Match>
                  <Match when={part() === "send"}>
                    <Send c={c()} topic={name} partitions={chosen()?.partitions ?? 0} />
                  </Match>
                  <Match when={part() === "partitions"}>
                    <Partitions c={c()} topic={name} />
                  </Match>
                  <Match when={part() === "settings"}>
                    <Settings c={c()} topic={name} />
                  </Match>
                  <Match when={part() === "code"}>
                    <LinksOf topic={name} />
                  </Match>
                </Switch>
              </>
            )}
          </Match>
        </Switch>
      </div>
    </div>
  );
}

interface PartRow {
  partition: number;
  leader: number;
  replicas: number[];
  isr: number[];
  low: number;
  high: number;
  messages: number;
}
function Partitions(props: { c: Cluster; topic: string }) {
  const [of, { refetch }] = createRead(
    () => props.topic,
    (topic) =>
      ask<{ partitions: PartRow[]; messages: number }>(props.c, "kafka.topic.describe", { topic }),
  );
  return (
    <Show
      when={of()}
      fallback={
        of.error ? (
          <Trouble of={of.error} again={() => void refetch()} />
        ) : (
          <div class="view-empty">Asking the brokers…</div>
        )
      }
    >
      {(t) => (
        <div class="scroll kafka-table selectable">
          <table>
            <thead>
              <tr>
                <th>Partition</th>
                <th>Messages</th>
                <th>First offset</th>
                <th>Next offset</th>
                <th>Led by broker</th>
                <th>Copies on</th>
                <th>Up to date on</th>
              </tr>
            </thead>
            <tbody>
              <For each={t().partitions}>
                {(p) => (
                  <tr>
                    <td>{p.partition}</td>
                    <td>{count(p.messages)}</td>
                    <td>{p.low}</td>
                    <td>{p.high}</td>
                    <td classList={{ bad: p.leader < 0 }}>{p.leader < 0 ? "none" : p.leader}</td>
                    <td>{p.replicas.join(", ")}</td>
                    <td classList={{ "s-warn": p.isr.length < p.replicas.length }}>
                      {p.isr.join(", ")}
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
          <p class="meta kafka-note">
            {`At most ${many(t().messages, "message")} in all. Compacted topics hold fewer.`}
          </p>
        </div>
      )}
    </Show>
  );
}

interface Config {
  name: string;
  value: string | null;
  default: boolean;
  sensitive: boolean;
}
function Settings(props: { c: Cluster; topic: string }) {
  const [words, setWords] = createSignal("");
  const [of, { refetch }] = createRead(
    () => props.topic,
    (topic) => ask<{ configs: Config[] }>(props.c, "kafka.topic.configs", { topic }),
  );
  const rows = () =>
    (of()?.configs ?? []).filter((x) =>
      has(`${x.name} ${x.value ?? ""}`.toLowerCase(), words().toLowerCase()),
    );
  return (
    <Show
      when={of()}
      fallback={
        of.error ? (
          <Trouble of={of.error} again={() => void refetch()} />
        ) : (
          <div class="view-empty">Asking the brokers…</div>
        )
      }
    >
      <div class="hier-head">
        <input
          class="input grow"
          value={words()}
          placeholder="Find a setting"
          aria-label="Find a setting"
          onInput={(e) => setWords(e.currentTarget.value)}
        />
      </div>
      <div class="scroll kafka-table selectable">
        <table>
          <tbody>
            <For each={rows()}>
              {(x) => (
                <tr classList={{ quiet: x.default }}>
                  <td class="mono">{x.name}</td>
                  <td class="mono grow">{x.sensitive ? "hidden" : (x.value ?? "")}</td>
                  <td>{x.default ? "" : "set for this topic or by the broker"}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </Show>
  );
}

function NewTopic(props: { c: Cluster; done: (made?: string) => void }) {
  const [name, setName] = createSignal("");
  const [parts, setParts] = createSignal("3");
  const [copies, setCopies] = createSignal(props.c.local ? "1" : "3");
  const [more, setMore] = createSignal("");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  createEffect(on([name, parts, copies, more], () => setError(""), { defer: true }));
  const make = async () => {
    if (!/^[A-Za-z0-9._-]{1,249}$/.test(name().trim()))
      return setError("The name may have letters, digits, dots, dashes and underscores.");
    const [partitions, replication] = [Number(parts()), Number(copies())];
    if (!Number.isInteger(partitions) || partitions < 1) return setError("Partitions is a number.");
    if (!Number.isInteger(replication) || replication < 1) return setError("Copies is a number.");
    const lines = more()
      .split("\n")
      .filter((l) => l.trim());
    const odd = lines.find((l) => !/^\s*[\w.]+\s*=/.test(l));
    if (odd) return setError(`“${odd.trim()}” should be like retention.ms=86400000.`);
    const configs = Object.fromEntries(
      lines.map((l) => [l.slice(0, l.indexOf("=")).trim(), l.slice(l.indexOf("=") + 1).trim()]),
    );
    const yes = await mayWrite(props.c, {
      what: `make the topic ${name().trim()}`,
      action: "Make the topic",
    });
    if (!yes) return;
    setBusy(true);
    try {
      await ask(props.c, "kafka.topic.create", {
        topic: name().trim(),
        partitions,
        replication,
        configs,
        ...yes,
      });
      props.done(name().trim());
    } catch (e) {
      setError(message(e).replace(/`/g, ""));
      setBusy(false);
    }
  };
  const Line = (p: {
    label: string;
    value: string;
    set: (v: string) => void;
    hint?: string;
    first?: boolean;
  }) => (
    <div class="signin-row">
      <span class="fg2 signin-label">{p.label}</span>
      <div class="grow">
        <input
          class="input mono"
          aria-label={p.label}
          value={p.value}
          spellcheck={false}
          ref={(el) => p.first && queueMicrotask(() => el.focus())}
          onInput={(e) => p.set(e.currentTarget.value)}
        />
        <Show when={p.hint}>
          <p class="meta">{p.hint}</p>
        </Show>
      </div>
    </div>
  );
  return (
    <form
      class="run-form"
      onSubmit={(e) => {
        e.preventDefault();
        void make();
      }}
    >
      <div class="scroll org-form">
        <h3>New topic</h3>
        <Line label="Name" value={name()} set={setName} first />
        <Line
          label="Partitions"
          value={parts()}
          set={setParts}
          hint="So many consumers of one group can read at the same time."
        />
        <Line
          label="Copies"
          value={copies()}
          set={setCopies}
          hint="On so many brokers; there have to be that many."
        />
        <div class="signin-row">
          <span class="fg2 signin-label">Settings</span>
          <div class="grow">
            <textarea
              class="input mono"
              rows={3}
              aria-label="Settings of the topic"
              placeholder={"retention.ms=86400000\ncleanup.policy=compact"}
              spellcheck={false}
              value={more()}
              onInput={(e) => setMore(e.currentTarget.value)}
            />
          </div>
        </div>
      </div>
      <Show when={error()}>
        <p class="kafka-said bad selectable" role="alert">
          {error()}
        </p>
      </Show>
      <footer class="run-form-end">
        <button type="submit" class="btn primary" disabled={busy() || !!locked(props.c)}>
          {busy() ? "Making it…" : "Make the topic"}
        </button>
        <button type="button" class="btn" onClick={() => props.done()}>
          Cancel
        </button>
        <Locked c={props.c} />
      </footer>
    </form>
  );
}
