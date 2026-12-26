/** The messages of a topic: from where, which ones, a list of them and the chosen one laid out. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  on,
  onCleanup,
  Show,
} from "solid-js";
import { askEntry } from "../core/askAgent";
import { pretty } from "../core/httpText";
import { type Cluster, count, many, message, plainly, sayTime, setPart } from "../core/kafka";
import {
  FORMATS,
  filtered,
  idOf,
  KEPT,
  type Msg,
  morefilters,
  type Question,
  type Reader,
  readerOf,
  type Start,
  type Told,
} from "../core/kafkaRead";
import { again } from "../core/kafkaSend";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, showFile } from "../core/os";
import { bytes } from "../core/units";
import { copyText } from "../editor/fileActions";
import { CodeBox } from "../kit/CodeBox";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { revealRow, VirtualList } from "../kit/VirtualList";

const FROM: { value: Start; label: string }[] = [
  { value: "latest", label: "The latest" },
  { value: "beginning", label: "The beginning" },
  { value: "end", label: "New ones only" },
  { value: "offset", label: "An offset" },
  { value: "timestamp", label: "A time" },
];
const LIMITS = [20, 100, 500, 2000, KEPT];
const ROW = 24;
const [wide, setWide] = remembered("kafka.message", 460);
const [more, setMore] = createSignal(false);

/** One line of a value: enough to know it by. */
const oneLine = (v: string | null) => (v === null ? "" : v.slice(0, 400).replace(/\s+/g, " "));

/** How a read went, for the line below the question. */
export function sayTold(t: Told, shown: number, asked: boolean): string {
  const out = [many(shown, "message")];
  if (asked) out.push(`looked through ${count(t.scanned)}`);
  if (t.stopped) out.push("stopped");
  else if (t.full) out.push("ended at 48 MB");
  else if (t.timedOut) out.push("the broker took too long for the rest");
  else if (t.end) out.push("that is all until now");
  if (t.dropped) out.push(`${count(t.dropped)} older ones are not shown any more`);
  return out.join(", ");
}

export function Messages(props: { c: Cluster; topic: string; partitions: number }) {
  const r = readerOf(props.c, props.topic);
  let box!: HTMLDivElement;
  let list: HTMLDivElement | undefined;
  r.seen = () => !!box.offsetParent && document.visibilityState === "visible";
  onCleanup(() => {
    // Elsewhere nobody sees what is new: it is read on when one comes back and asks.
    if (r.reading() === "follow") r.stop();
  });
  // The first look shows something without being asked.
  if (!r.told() && !r.reading() && !r.error()) void r.read();

  const at = createMemo(() => r.rows().findIndex((m) => idOf(m) === r.chosen()));
  const chosen = () => r.rows()[at()];
  const go = (to: number) => {
    const m = r.rows()[Math.max(0, Math.min(r.rows().length - 1, to))];
    if (!m) return;
    r.choose(idOf(m));
    revealRow(list, at(), ROW);
  };
  // What is latest stands at the end, and the end stays in view until one scrolls up.
  let ends = true;
  createEffect(
    on(r.rows, () => {
      const down = r.q.from === "latest" || r.reading() === "follow";
      if (down && ends && !r.chosen()) queueMicrotask(() => list?.scrollTo(0, list.scrollHeight));
    }),
  );
  const run = () => {
    ends = true;
    if (r.reading()) r.stop();
    else void r.read();
  };
  const set = <K extends keyof Question>(k: K, v: Question[K]) =>
    r.setQ({ [k]: v } as unknown as Question);
  const save = async () => {
    try {
      const e = await r.export();
      if (typeof e === "string") return notify({ kind: "error", text: e });
      notify({
        kind: "success",
        text: `${many(e.messages, "message")} went to ${e.file}`,
        actions: [
          { label: "Copy the path", run: () => void copyText(e.file, "Path copied") },
          ...(inShell() ? [{ label: "Show the file", run: () => void showFile(e.file) }] : []),
        ],
      });
    } catch (e) {
      notify({ kind: "error", text: plainly(e).text });
    }
  };
  const asJson = (list: Msg[]) =>
    list
      .map((m) =>
        JSON.stringify({
          partition: m.partition,
          offset: m.offset,
          timestamp: m.timestamp,
          key: m.key,
          value: m.value,
          headers: m.headers,
        }),
      )
      .join("\n");
  const menu = (m: Msg): MenuEntry[] => [
    {
      label: "Copy the value",
      disabled: m.value === null,
      run: () => void copyText(laid(m.value, m.value_format), "Value copied"),
    },
    {
      label: "Copy the key",
      disabled: m.key === null,
      run: () => void copyText(m.key ?? "", "Key copied"),
    },
    { label: "Copy all of it as JSON", run: () => void copyText(asJson([m]), "Message copied") },
    "-",
    {
      label: "Read from here on",
      run: () => {
        r.setQ({ from: "offset", at: String(m.offset), partition: String(m.partition) });
        void r.read();
      },
    },
    {
      label: "Read from this time on",
      disabled: m.timestamp === null,
      run: () => {
        r.setQ({ from: "timestamp", at: new Date(m.timestamp ?? 0).toISOString(), partition: "" });
        void r.read();
      },
    },
    ...askEntry("Ask an agent about it", () => ({
      piece: { title: `Message ${m.offset} of ${props.topic}`, text: asJson([m]) },
    })),
    "-",
    {
      label: "Send it again, changed…",
      run: () => {
        again(props.c, props.topic, m);
        setPart("send");
      },
    },
  ];
  const Field = (p: {
    label: string;
    k: "key" | "value" | "header" | "path" | "equals";
    place?: string;
  }) => (
    <label class="kafka-field">
      <span class="meta">{p.label}</span>
      <input
        class="input mono"
        value={r.q[p.k]}
        placeholder={p.place}
        spellcheck={false}
        onInput={(e) => set(p.k, e.currentTarget.value)}
      />
    </label>
  );
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: Enter in a field presses the button
    <div
      class="kafka-messages"
      ref={box}
      onKeyDown={(e) => {
        if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
          e.preventDefault();
          if (!r.reading()) run();
        }
      }}
    >
      <div class="hier-head kafka-ask-line">
        <Select
          label="From"
          value={r.q.from}
          options={FROM}
          onChange={(v) => {
            r.setQ({ from: v as Start, at: "" });
          }}
        />
        <Show when={r.q.from === "offset" || r.q.from === "timestamp"}>
          <input
            class="input mono kafka-at"
            aria-label={r.q.from === "offset" ? "Offset" : "Time"}
            placeholder={r.q.from === "offset" ? "Offset" : "15m, 09:30 or a date"}
            title={
              r.q.from === "offset"
                ? undefined
                : "How long ago: 90s, 15m, 2h, 3d.\nToday: 09:30.\nA date: 2026-01-31 09:30."
            }
            value={r.q.at}
            spellcheck={false}
            onInput={(e) => set("at", e.currentTarget.value)}
          />
        </Show>
        <Select
          label="Partition"
          value={r.q.partition}
          options={[
            { value: "", label: "All partitions" },
            ...Array.from({ length: props.partitions }, (_, i) => ({
              value: String(i),
              label: `Partition ${i}`,
            })),
          ]}
          onChange={(v) => set("partition", v)}
        />
        <Show when={r.q.from !== "end"}>
          <Select
            label="At most"
            value={String(r.q.limit)}
            options={LIMITS.map((n) => ({ value: String(n), label: count(n) }))}
            onChange={(v) => set("limit", Number(v))}
          />
        </Show>
        <div class="fbox grow">
          <input
            value={r.q.text}
            placeholder="Find in key, value and headers"
            aria-label="Find in key, value and headers"
            spellcheck={false}
            onInput={(e) => set("text", e.currentTarget.value)}
          />
          <button
            type="button"
            class="find-toggle"
            classList={{ on: r.q.same_case }}
            aria-pressed={r.q.same_case}
            title="Upper and lower case count"
            aria-label="Upper and lower case count"
            onClick={() => set("same_case", !r.q.same_case)}
          >
            Aa
          </button>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: r.q.regex }}
            aria-pressed={r.q.regex}
            title="Regular expression"
            aria-label="Regular expression"
            onClick={() => set("regex", !r.q.regex)}
          >
            .*
          </button>
        </div>
        <button
          type="button"
          class="icon-btn"
          classList={{ on: more() || morefilters(r.q) }}
          title="More filters, and how to read the bytes"
          aria-label="More filters"
          aria-expanded={more()}
          onClick={() => setMore(!more())}
        >
          <Icon name="filter" size={14} />
        </button>
        <button type="button" class={`btn req-send ${r.reading() ? "" : "primary"}`} onClick={run}>
          {r.reading() ? "Stop" : "Read"}
        </button>
      </div>
      <Show when={more()}>
        <div class="kafka-filters">
          <Field label="Key" k="key" />
          <Field label="Value" k="value" />
          <Field label="Header" k="header" place="name or name=value" />
          <Field label="Field" k="path" place="customer.id" />
          <Field label="is" k="equals" place="anything" />
          <span class="kafka-field">
            <span class="meta">Key as</span>
            <Select
              label="Key as"
              value={r.q.key_format}
              options={FORMATS}
              onChange={(v) => set("key_format", v)}
            />
          </span>
          <span class="kafka-field">
            <span class="meta">Value as</span>
            <Select
              label="Value as"
              value={r.q.value_format}
              options={FORMATS}
              onChange={(v) => set("value_format", v)}
            />
          </span>
          <Show when={morefilters(r.q)}>
            <button
              type="button"
              class="btn ghost sm"
              onClick={() =>
                r.setQ({
                  key: "",
                  value: "",
                  header: "",
                  path: "",
                  equals: "",
                  key_format: "auto",
                  value_format: "auto",
                })
              }
            >
              Clear
            </button>
          </Show>
        </div>
      </Show>
      <div class="kafka-told">
        <span
          class="truncate grow"
          classList={{ bad: !!r.error(), meta: !r.error() }}
          role="status"
          title={r.error() ? plainly(r.error()).detail || r.error() : undefined}
        >
          <How of={r} />
        </span>
        <Show when={!r.reading() && r.told() && !r.error()}>
          <Show when={!r.told()?.end && r.q.from !== "latest"}>
            <button type="button" class="btn ghost sm" onClick={() => void r.read(true)}>
              Read on
            </button>
          </Show>
          <button
            type="button"
            class="btn ghost sm"
            onClick={() => {
              ends = true;
              void r.follow();
            }}
          >
            Follow
          </button>
          <Show when={r.rows().length}>
            <button
              type="button"
              class="btn ghost sm"
              onClick={(e) => {
                const b = e.currentTarget.getBoundingClientRect();
                openContextMenu(
                  b.left,
                  b.bottom + 3,
                  [
                    {
                      label: `Copy the ${r.rows().length} shown as JSON`,
                      run: () =>
                        void copyText(
                          asJson(r.rows()),
                          `${many(r.rows().length, "message")} copied`,
                        ),
                    },
                    {
                      label: "Read them again into a file, to send later…",
                      run: () => void save(),
                    },
                  ],
                  { back: e.currentTarget },
                );
              }}
            >
              Export
            </button>
          </Show>
        </Show>
      </div>
      <div class="kafka-both">
        <div class="kafka-rows">
          <Show
            when={r.rows().length}
            fallback={<div class="view-empty">{none(r, props.partitions)}</div>}
          >
            <div class="kafka-row kafka-names meta" aria-hidden="true">
              <span class="kafka-time">Time</span>
              <span class="kafka-num">Part.</span>
              <span class="kafka-num wide">Offset</span>
              <span class="kafka-key">Key</span>
              <span class="grow">Value</span>
            </div>
            <VirtualList
              items={r.rows()}
              rowHeight={ROW}
              class="grow"
              role="listbox"
              label="Messages"
              ref={(el) => {
                list = el;
                el.addEventListener(
                  "scroll",
                  () => {
                    ends = el.scrollTop + el.clientHeight >= el.scrollHeight - ROW;
                  },
                  { passive: true },
                );
              }}
              activeId={at() >= 0 ? `kafka-msg-${at()}` : undefined}
              onKeyDown={(e) => {
                const page = Math.max(1, Math.floor((list?.clientHeight ?? 0) / ROW) - 1);
                const by = { ArrowDown: 1, ArrowUp: -1, PageDown: page, PageUp: -page }[e.key];
                if (by) go(at() < 0 ? (by > 0 ? 0 : r.rows().length - 1) : at() + by);
                else if (e.key === "Home") go(0);
                else if (e.key === "End") go(r.rows().length - 1);
                else if (e.key === "Escape" && r.chosen()) {
                  e.stopPropagation();
                  r.choose("");
                } else return;
                e.preventDefault();
              }}
            >
              {(m, i) => (
                // biome-ignore lint/a11y/useFocusableInteractive lint/a11y/useKeyWithClickEvents: the list has the keyboard
                <div
                  id={`kafka-msg-${i}`}
                  role="option"
                  aria-selected={idOf(m) === r.chosen()}
                  class="kafka-row"
                  classList={{ on: idOf(m) === r.chosen() }}
                  onClick={() => r.choose(r.chosen() === idOf(m) ? "" : idOf(m))}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenu(e.clientX, e.clientY, menu(m));
                  }}
                >
                  <span class="kafka-time num meta truncate">{sayTime(m.timestamp)}</span>
                  <span class="kafka-num num meta">{m.partition}</span>
                  <span class="kafka-num wide num meta">{m.offset}</span>
                  <span class="kafka-key mono truncate" classList={{ fg3: m.key === null }}>
                    {m.key === null ? "none" : oneLine(m.key)}
                  </span>
                  <span class="mono truncate grow" classList={{ fg3: m.value === null }}>
                    {m.value === null ? "no value (deletes the key)" : oneLine(m.value)}
                  </span>
                </div>
              )}
            </VirtualList>
          </Show>
        </div>
        <Show when={chosen()}>
          {(m) => (
            <>
              <Grip
                label="Width of the message"
                size={wide()}
                min={240}
                max={1000}
                grows="left"
                set={setWide}
              />
              <One m={m()} menu={menu} close={() => r.choose("")} />
            </>
          )}
        </Show>
      </div>
    </div>
  );
}

function How(props: { of: Reader }): JSX.Element {
  const r = props.of;
  return (
    <Show when={!r.error()} fallback={plainly(r.error()).text}>
      <Show
        when={r.reading()}
        fallback={
          <Show when={r.told()}>{(t) => sayTold(t(), r.rows().length, filtered(r.q))}</Show>
        }
      >
        {r.reading() === "follow"
          ? `Waiting for new messages. ${many(r.rows().length, "message")} until now.`
          : "Reading…"}
      </Show>
    </Show>
  );
}
/** Why there is nothing in the list. */
function none(r: Reader, partitions: number): string {
  if (r.error()) return plainly(r.error()).detail || "Nothing was read.";
  if (r.reading() === "follow") return "What is sent from now on comes here.";
  if (r.reading()) return "Reading…";
  if (!r.told()) return partitions ? "Press Read to see messages." : "";
  if (!filtered(r.q))
    return r.q.from === "latest" || r.q.from === "beginning"
      ? "No messages in this topic yet."
      : "No messages from there on.";
  return r.q.from === "latest"
    ? `None of the latest ${count(r.q.limit)} of each partition fits. Read from the beginning or from a time to look further.`
    : "None fits.";
}

const JSONLIKE = /^(json|avro|json-schema)$/;
const laid = (text: string | null, format: string) =>
  text === null ? "" : JSONLIKE.test(format) ? pretty(text) : text;
const SAID: Record<string, string> = {
  json: "JSON",
  string: "text",
  avro: "Avro",
  "json-schema": "JSON Schema",
  bytes: "bytes, as base64",
  protobuf: "Protobuf, as base64",
  null: "",
};

const [side, setSide] = createSignal<"value" | "key" | "headers">("value");
function One(props: { m: Msg; menu: (m: Msg) => MenuEntry[]; close: () => void }) {
  const m = () => props.m;
  const isKey = () => side() === "key";
  const text = createMemo(() =>
    isKey() ? laid(m().key, m().key_format) : laid(m().value, m().value_format),
  );
  const format = () => (isKey() ? m().key_format : m().value_format);
  const schema = () => (isKey() ? m().key_schema_id : m().schema_id);
  const what = () =>
    [SAID[format()] ?? format(), schema() ? `schema ${schema()}` : "", bytes(m().size)]
      .filter(Boolean)
      .join(", ");
  return (
    <div class="kafka-one" style={{ "--wide": `${wide()}px` }}>
      <div class="hier-head">
        <For
          each={
            [
              ["value", "Value"],
              ["key", "Key"],
              ["headers", `Headers ${m().headers.length}`],
            ] as const
          }
        >
          {([id, label]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: side() === id }}
              aria-pressed={side() === id}
              onClick={() => setSide(id)}
            >
              {label}
            </button>
          )}
        </For>
        <span class="meta truncate grow">{side() === "headers" ? "" : what()}</span>
        <button
          type="button"
          class="icon-btn"
          title="Copy what is shown"
          aria-label="Copy what is shown"
          onClick={() =>
            void copyText(
              side() === "headers"
                ? m()
                    .headers.map((h) => `${h.key}: ${h.value}`)
                    .join("\n")
                : text(),
              "Copied",
            )
          }
        >
          <Icon name="copy" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="More for this message"
          aria-label="More for this message"
          onClick={(e) => {
            const b = e.currentTarget.getBoundingClientRect();
            openContextMenu(b.left, b.bottom + 3, props.menu(m()), { back: e.currentTarget });
          }}
        >
          <Icon name="more" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Close"
          aria-label="Close the message"
          onClick={() => props.close()}
        >
          <Icon name="close" size={13} />
        </button>
      </div>
      <Show when={m().note}>
        <p class="kafka-note s-warn selectable">{message(m().note)}</p>
      </Show>
      <Show
        when={side() !== "headers"}
        fallback={
          <div class="scroll selectable">
            <Show
              when={m().headers.length}
              fallback={<div class="view-empty">It has no headers.</div>}
            >
              <div class="env-table req-pairs kafka-headers">
                <For each={m().headers}>
                  {(h) => (
                    <div class="env-row">
                      <span class="mono req-name">{h.key}</span>
                      <span class="mono req-value">{h.value}</span>
                    </div>
                  )}
                </For>
              </div>
            </Show>
          </div>
        }
      >
        <Show
          when={(isKey() ? m().key : m().value) !== null}
          fallback={
            <div class="view-empty">
              {isKey()
                ? "It has no key."
                : "It has no value: for a compacted topic that deletes the key."}
            </div>
          }
        >
          <CodeBox
            label={isKey() ? "Key" : "Value"}
            value={text()}
            kind={JSONLIKE.test(format()) ? "json" : "text"}
          />
        </Show>
      </Show>
    </div>
  );
}
