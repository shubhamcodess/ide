/** Consumer groups: who reads, how far behind they are, and moving where they go on. */

import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import {
  ask,
  type Cluster,
  count,
  group,
  locked,
  many,
  mayWrite,
  openTopic,
  plainly,
  sayGroup,
  setGroup,
  timeOf,
} from "../core/kafka";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { has } from "../core/wild";
import { copyText } from "../editor/fileActions";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { Locked, Trouble } from "./kafka";

interface Member {
  id: string;
  client_id: string;
  host: string;
}
interface GroupRow {
  group: string;
  state: string;
  protocol: string;
  members: Member[];
}
interface PartLag {
  partition: number;
  committed: number | null;
  low: number;
  high: number;
  lag: number | null;
}
interface Lag {
  group: string;
  total_lag: number;
  state?: string;
  members?: Member[];
  state_note?: string;
  topics: { topic: string; lag: number; partitions: PartLag[] }[];
}
const [wide, setWide] = remembered("kafka.groups", 280);
const ROW = 26;
const LOOK_MS = 10_000;

export function Groups(props: { c: Cluster }) {
  const c = () => props.c;
  const [words, setWords] = createSignal("");
  const [moving, setMoving] = createSignal<string | null>(null);
  let view!: HTMLDivElement;
  let list: HTMLDivElement | undefined;
  const [groups, { refetch }] = createRead(
    () => `${c().name} ${c().bootstrap.join()}`,
    () => ask<{ groups: GroupRow[] }>(c(), "kafka.groups"),
  );
  const rows = createMemo(() => {
    const want = words().toLowerCase().split(/\s+/).filter(Boolean);
    return (groups()?.groups ?? [])
      .filter((g) => want.every((w) => has(g.group.toLowerCase(), w)))
      .sort((a, b) => a.group.localeCompare(b.group));
  });
  const at = () => rows().findIndex((g) => g.group === group());
  const go = (to: number) => {
    const row = rows()[Math.max(0, Math.min(rows().length - 1, to))];
    if (!row) return;
    setGroup(row.group);
    revealRow(list, at(), ROW);
  };
  const [lag, { refetch: lookAgain }] = createRead(
    () => (group() ? { group: group(), of: c().name } : null),
    (q) => ask<Lag>(c(), "kafka.group.lag", { group: q.group }),
  );
  createEffect(on(group, () => setMoving(null), { defer: true }));
  onMount(() => {
    let gone = false;
    let waits = 0;
    const seen = () => !!view.offsetParent && document.visibilityState === "visible";
    const turn = async () => {
      if (seen() && group() && !lag.loading) await lookAgain().catch(() => undefined);
      if (!gone) waits = window.setTimeout(turn, LOOK_MS);
    };
    waits = window.setTimeout(turn, LOOK_MS);
    onCleanup(() => {
      gone = true;
      window.clearTimeout(waits);
    });
  });
  /** What was typed, when the list does not have it: some may read a group but not list all. */
  const typed = () => {
    const w = words().trim();
    return w && !/\s/.test(w) && !rows().some((g) => g.group === w) ? w : "";
  };
  const both = () => void Promise.all([refetch(), group() ? lookAgain() : undefined]);
  const menu = (g: string): MenuEntry[] => [
    { label: "Look again", run: both },
    { label: "Copy name", run: () => void copyText(g, "Name copied") },
  ];
  return (
    <div class="kafka-body" classList={{ inside: !!group() }} ref={view}>
      <div class="kafka-side" style={{ "--wide": `${wide()}px` }}>
        <div class="hier-head">
          <input
            class="input grow"
            value={words()}
            placeholder={
              groups() ? `Find in ${many(groups()?.groups.length ?? 0, "group")}` : "Find"
            }
            aria-label="Find a consumer group"
            spellcheck={false}
            onInput={(e) => setWords(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && words()) {
                e.stopPropagation();
                setWords("");
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                go(at());
                list?.focus();
              } else if (e.key === "Enter") {
                if (rows().length) go(at());
                else if (typed()) setGroup(typed());
              }
            }}
          />
          <button
            type="button"
            class="icon-btn"
            title="Look again"
            aria-label="Look for groups again"
            onClick={both}
          >
            <Icon name="reload" size={14} />
          </button>
        </div>
        <Show when={typed()}>
          {(name) => (
            <button type="button" class="row box-row" onClick={() => setGroup(name())}>
              <span class="truncate">{`Open the group ${name()}`}</span>
            </button>
          )}
        </Show>
        <Switch>
          <Match when={groups.error && !groups()}>
            <Trouble of={groups.error} again={() => void refetch()} />
            <p class="meta kafka-note">
              With the right to one group only, type its name above and press Enter.
            </p>
          </Match>
          <Match when={!groups()}>
            <div class="view-empty">Asking the brokers…</div>
          </Match>
          <Match when={!rows().length}>
            <div class="view-empty">
              {words() ? "Nothing fits." : "No consumer groups. One appears once a consumer reads."}
            </div>
          </Match>
          <Match when={true}>
            <VirtualList
              items={rows()}
              rowHeight={ROW}
              class="grow"
              role="listbox"
              label="Consumer groups"
              ref={(el) => {
                list = el;
              }}
              activeId={at() >= 0 ? `kafka-group-${at()}` : undefined}
              onKeyDown={(e) => {
                if (e.key === "ArrowDown") go(at() + 1);
                else if (e.key === "ArrowUp") go(at() - 1);
                else if (e.key === "Home") go(0);
                else if (e.key === "End") go(rows().length - 1);
                else return;
                e.preventDefault();
              }}
            >
              {(g, i) => (
                // biome-ignore lint/a11y/useFocusableInteractive lint/a11y/useKeyWithClickEvents: the list has the keyboard
                <div
                  id={`kafka-group-${i}`}
                  role="option"
                  aria-selected={g.group === group()}
                  class="row box-row"
                  classList={{ on: g.group === group() }}
                  title={g.group}
                  onClick={() => setGroup(g.group)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenu(e.clientX, e.clientY, menu(g.group));
                  }}
                >
                  <span class="truncate grow">{g.group}</span>
                  <span class="meta">
                    {g.members.length ? many(g.members.length, "member") : sayGroup(g.state)}
                  </span>
                </div>
              )}
            </VirtualList>
          </Match>
        </Switch>
      </div>
      <Grip
        label="Width of the groups"
        size={wide()}
        min={160}
        max={620}
        grows="right"
        set={setWide}
      />
      <div class="kafka-main">
        <Show
          when={group()}
          fallback={
            <div class="view-empty">Choose a group to see who reads and how far behind it is.</div>
          }
        >
          <div class="hier-head">
            <button
              type="button"
              class="icon-btn kafka-back"
              title="Back to the groups"
              aria-label="Back to the groups"
              onClick={() => setGroup("")}
            >
              <Icon name="list" size={14} />
            </button>
            <strong class="truncate kafka-title" title={group()}>
              {group()}
            </strong>
            <Show when={lag()?.group === group() && lag()}>
              {(l) => (
                <span class="meta truncate" role="status">
                  {[
                    sayGroup(l().state),
                    l().total_lag
                      ? `${many(l().total_lag, "message")} behind`
                      : l().topics.length
                        ? "nothing left to read"
                        : "",
                  ]
                    .filter(Boolean)
                    .join(", ")}
                </span>
              )}
            </Show>
            <span class="grow" />
            <button
              type="button"
              class="icon-btn"
              title="More for this group"
              aria-label="More for this group"
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                openContextMenu(r.left, r.bottom + 3, menu(group()), { back: e.currentTarget });
              }}
            >
              <Icon name="more" size={14} />
            </button>
          </div>
          <Switch>
            <Match when={lag.error}>
              <Trouble of={lag.error} again={() => void lookAgain()} />
            </Match>
            <Match when={lag()?.group !== group()}>
              <div class="view-empty">Asking the brokers…</div>
            </Match>
            <Match when={moving() !== null}>
              <Reset
                c={c()}
                of={lag() as Lag}
                topic={moving() ?? ""}
                done={() => {
                  setMoving(null);
                  void lookAgain();
                }}
              />
            </Match>
            <Match when={lag()}>
              {(l) => <Reads c={c()} of={l()} move={(topic) => setMoving(topic)} />}
            </Match>
          </Switch>
        </Show>
      </div>
    </div>
  );
}

/** Its topics with every partition, and its members below. */
function Reads(props: { c: Cluster; of: Lag; move: (topic: string) => void }) {
  return (
    <div class="scroll kafka-table selectable">
      <Show when={props.of.state_note}>
        <p class="meta kafka-note">{`Who reads is not known: ${plainly(props.of.state_note).text}`}</p>
      </Show>
      <Show
        when={props.of.topics.length}
        fallback={<div class="view-empty">It has not kept a place in any topic yet.</div>}
      >
        <For each={props.of.topics}>
          {(t) => (
            <section class="kafka-lag">
              <div class="kafka-line">
                <button
                  type="button"
                  class="link truncate"
                  title="Show the messages of this topic"
                  onClick={() => openTopic(t.topic)}
                >
                  {t.topic}
                </button>
                <span class="meta grow">
                  {t.lag ? `${many(t.lag, "message")} behind` : "nothing left to read"}
                </span>
                <button type="button" class="btn sm" onClick={() => props.move(t.topic)}>
                  Move the place…
                </button>
              </div>
              <table>
                <thead>
                  <tr>
                    <th>Partition</th>
                    <th>Behind</th>
                    <th>Goes on at</th>
                    <th>First offset</th>
                    <th>Next offset</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={t.partitions}>
                    {(p) => (
                      <tr>
                        <td>{p.partition}</td>
                        <td>{p.lag == null ? "" : count(p.lag)}</td>
                        <td
                          classList={{ "s-warn": p.committed != null && p.committed < p.low }}
                          title={
                            p.committed != null && p.committed < p.low
                              ? "The messages from there to the first offset are deleted already."
                              : undefined
                          }
                        >
                          {p.committed ?? "not read yet"}
                        </td>
                        <td>{p.low}</td>
                        <td>{p.high}</td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </section>
          )}
        </For>
      </Show>
      <Show when={props.of.members?.length}>
        <section class="kafka-lag">
          <div class="kafka-line">
            <strong>{many(props.of.members?.length ?? 0, "member")}</strong>
          </div>
          <table>
            <thead>
              <tr>
                <th>Client</th>
                <th>Computer</th>
                <th class="kafka-id">Id</th>
              </tr>
            </thead>
            <tbody>
              <For each={props.of.members}>
                {(m) => (
                  <tr>
                    <td>{m.client_id}</td>
                    <td>{m.host.replace(/^\//, "")}</td>
                    <td class="mono kafka-id">{m.id}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </section>
      </Show>
    </div>
  );
}

const TO = [
  { value: "earliest", label: "The beginning" },
  { value: "latest", label: "The end" },
  { value: "timestamp", label: "A time" },
  { value: "offset", label: "An offset" },
  { value: "shift", label: "So many messages on or back" },
];
interface Moved {
  applied: boolean;
  partitions: { partition: number; from: number | null; to: number; lag_after: number }[];
}
/** The question for the daemon; a text says what is wrong with it. */
export function moveOf(
  to: string,
  value: string,
  partitions: string,
): { to: string; value?: number; partitions?: number[] } | string {
  const out: { to: string; value?: number; partitions?: number[] } = { to };
  const v = value.trim().replace(/[ ,_](?=\d{3})/g, "");
  if (to === "timestamp") {
    const at = timeOf(value);
    if (at === null) return "Type how long ago, like 2h, or a date like 2026-01-31 09:30.";
    out.value = at;
  } else if (to === "offset") {
    if (!/^\d+$/.test(v)) return "Type the offset, a number.";
    out.value = Number(v);
  } else if (to === "shift") {
    if (!/^[+-]?\d+$/.test(v) || !Number(v))
      return "Type how many messages: 100 goes on, -100 goes back.";
    out.value = Number(v);
  }
  const only = partitions.trim();
  if (only) {
    const list = only.split(/[\s,]+/);
    if (!list.every((p) => /^\d+$/.test(p))) return "Partitions are numbers, like 0, 2.";
    out.partitions = list.map(Number);
  }
  return out;
}

/** First what would change, then the change. Another question takes the answer away. */
function Reset(props: { c: Cluster; of: Lag; topic: string; done: () => void }) {
  const [to, setTo] = createSignal("earliest");
  const [value, setValue] = createSignal("");
  const [only, setOnly] = createSignal("");
  const [seen, setSeen] = createSignal<Moved | null>(null);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  createEffect(
    on(
      [to, value, only],
      () => {
        setSeen(null);
        setError("");
      },
      { defer: true },
    ),
  );
  const runs = () => props.of.members?.length ?? 0;
  const run = async (apply: boolean) => {
    const q = moveOf(to(), value(), only());
    if (typeof q === "string") return setError(q);
    setError("");
    // A time such as “2h ago” is the one that was looked at, not a later one.
    const exact = apply && seen() ? { ...q, ...fixed } : q;
    const yes = apply
      ? await mayWrite(props.c, {
          what: `move where ${props.of.group} goes on in ${props.topic}`,
          action: "Move it",
        })
      : {};
    if (!yes) return;
    setBusy(true);
    try {
      const r = await ask<Moved>(props.c, "kafka.group.reset", {
        group: props.of.group,
        topic: props.topic,
        ...exact,
        apply,
        ...yes,
      });
      if (apply) {
        notify({ kind: "success", text: `${props.of.group} goes on from the new place.` });
        props.done();
        return;
      }
      fixed = q.value === undefined ? {} : { value: q.value };
      setSeen(r);
    } catch (e) {
      const why = plainly(e);
      setError([why.text, why.detail].filter(Boolean).join(" "));
    } finally {
      setBusy(false);
    }
  };
  let fixed: { value?: number } = {};
  const changes = () => (seen()?.partitions ?? []).filter((p) => p.from !== p.to).length;
  return (
    <form
      class="run-form"
      onSubmit={(e) => {
        e.preventDefault();
        void run(false);
      }}
    >
      <div class="scroll org-form">
        <h3>{`Where ${props.of.group} goes on in ${props.topic}`}</h3>
        <Show when={runs()}>
          <p class="s-warn">
            {`${many(runs(), "member")} of the group ${runs() === 1 ? "is" : "are"} running. Kafka moves the place only when none is: stop the service first. You can see already what would change.`}
          </p>
        </Show>
        <div class="signin-row">
          <span class="fg2 signin-label">Go on at</span>
          <div class="grow">
            <Select
              label="Go on at"
              value={to()}
              options={TO}
              onChange={(v) => {
                setTo(v);
                setValue("");
              }}
            />
          </div>
        </div>
        <Show when={!/^(earliest|latest)$/.test(to())}>
          <div class="signin-row">
            <span class="fg2 signin-label">
              {to() === "timestamp" ? "Time" : to() === "offset" ? "Offset" : "Messages"}
            </span>
            <div class="grow">
              <input
                class="input mono"
                aria-label={
                  to() === "timestamp" ? "Time" : to() === "offset" ? "Offset" : "Messages"
                }
                placeholder={
                  to() === "timestamp"
                    ? "2h, 09:30 or 2026-01-31 09:30"
                    : to() === "offset"
                      ? "0"
                      : "-100"
                }
                value={value()}
                spellcheck={false}
                onInput={(e) => setValue(e.currentTarget.value)}
              />
            </div>
          </div>
        </Show>
        <div class="signin-row">
          <span class="fg2 signin-label">Partitions</span>
          <div class="grow">
            <input
              class="input mono"
              aria-label="Partitions"
              placeholder="All"
              value={only()}
              spellcheck={false}
              onInput={(e) => setOnly(e.currentTarget.value)}
            />
          </div>
        </div>
        <Show when={seen()}>
          {(s) => (
            <div class="kafka-table">
              <table aria-label="What would change">
                <thead>
                  <tr>
                    <th>Partition</th>
                    <th>Goes on at</th>
                    <th>Then at</th>
                    <th>Left to read then</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={s().partitions}>
                    {(p) => (
                      <tr classList={{ quiet: p.from === p.to }}>
                        <td>{p.partition}</td>
                        <td>{p.from ?? "not read yet"}</td>
                        <td>{p.to}</td>
                        <td>{count(p.lag_after)}</td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
              <p class="meta kafka-note">
                {changes() ? "Nothing is changed yet." : "That is where it stands already."}
              </p>
            </div>
          )}
        </Show>
      </div>
      <Show when={error()}>
        <p class="kafka-said bad selectable" role="alert">
          {error()}
        </p>
      </Show>
      <footer class="run-form-end">
        <Show
          when={seen() && changes()}
          fallback={
            <button type="submit" class="btn primary" disabled={busy()}>
              {busy() ? "Looking…" : "See what changes"}
            </button>
          }
        >
          <button
            type="button"
            class="btn primary"
            disabled={busy() || !!runs() || !!locked(props.c)}
            onClick={() => void run(true)}
          >
            {busy() ? "Moving…" : "Move it"}
          </button>
        </Show>
        <button type="button" class="btn" onClick={() => props.done()}>
          Cancel
        </button>
        <Locked c={props.c} />
      </footer>
    </form>
  );
}
