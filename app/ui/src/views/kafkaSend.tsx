/** Writing a message, sending a saved one, and sending an export again. */
import { createSignal, onMount, Show } from "solid-js";
import { askConfirm } from "../core/confirm";
import { headersIn, notJson } from "../core/httpText";
import { ask, type Cluster, count, locked, many, mayWrite, plainly, setPart } from "../core/kafka";
import { FORMATS, readerOf } from "../core/kafkaRead";
import {
  change,
  draftOf,
  drop,
  fresh,
  fromSaved,
  keep,
  messageOf,
  NOTHING,
  refreshSaved,
  same,
  saved,
} from "../core/kafkaSend";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, pickFile } from "../core/os";
import { openPicker } from "../core/palette";
import { lastPart } from "../core/places";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { message } from "../core/running";
import { bytes } from "../core/units";
import { CodeBox } from "../kit/CodeBox";
import { Icon } from "../kit/icons";
import { Combo, Select } from "../kit/Select";
import { Locked } from "./kafka";
import { Pairs } from "./requestParts";

interface Sent {
  sent: number;
  failed: number;
  results: { partition?: number; offset?: number; error?: string }[];
}
const AS = [
  ...FORMATS.filter((f) => f.value !== "auto"),
  { value: NOTHING, label: "No value (deletes the key)" },
];
const KEY_AS = FORMATS.filter((f) => f.value !== "auto");
const PLACEHOLDERS: [string, string][] = [
  ["{{uuid}}", "a new id"],
  ["{{now}}", "the time, as text"],
  ["{{now_ms}}", "the time, in milliseconds"],
  ["{{seq}}", "1, 2, 3 …"],
  ["{{random_int:1:100}}", "a number from 1 to 100"],
];
const [replaying, setReplaying] = createSignal(false);

/** What came of it, with the way to the message. */
function Result(props: { c: Cluster; topic: string; of: Sent }) {
  const first = () => props.of.results.find((r) => r.offset !== undefined && r.offset >= 0);
  const wrong = () => props.of.results.find((r) => r.error)?.error;
  const show = () => {
    const at = first();
    const r = readerOf(props.c, props.topic);
    if (r.reading()) r.stop();
    if (at)
      r.setQ({
        from: "offset",
        at: String(at.offset),
        partition: String(at.partition),
        text: "",
        key: "",
        value: "",
        header: "",
        path: "",
      });
    setPart("messages");
    void r.read();
  };
  return (
    <>
      <span role="status" classList={{ bad: props.of.failed > 0 }} class="selectable">
        {`${many(props.of.sent, "message")} sent`}
        {props.of.sent === 1 && first()
          ? `: partition ${first()?.partition}, offset ${first()?.offset}`
          : ""}
        {props.of.failed ? `, ${count(props.of.failed)} failed: ${wrong()}` : ""}
      </span>
      <Show when={first()}>
        <button type="button" class="btn ghost sm" onClick={show}>
          Show it
        </button>
      </Show>
    </>
  );
}

export function Send(props: { c: Cluster; topic: string; partitions: number }) {
  return (
    <Show when={!replaying()} fallback={<Replay {...props} done={() => setReplaying(false)} />}>
      <Write {...props} />
    </Show>
  );
}

function Write(props: { c: Cluster; topic: string; partitions: number }) {
  const d = () => draftOf(props.c, props.topic);
  const put = (x: Parameters<typeof change>[2]) => {
    change(props.c, props.topic, x);
    setDone(null);
    setError("");
  };
  const [busy, setBusy] = createSignal(false);
  const [done, setDone] = createSignal<Sent | null>(null);
  const [error, setError] = createSignal("");
  onMount(() => void refreshSaved().catch((e) => setError(message(e))));
  const here = () => saved().filter((s) => s.topic === props.topic);
  const mine = () => saved().find((s) => s.name === d().saved);
  /** Placeholders without quotes are no JSON until they are filled in. */
  const odd = () =>
    d().value_format === "json" && d().value.trim() && !/\{\{/.test(d().value)
      ? notJson(d().value)
      : "";

  const send = async () => {
    if (busy() || locked(props.c)) return;
    const m = messageOf(d());
    if (typeof m === "string") return setError(m);
    if (odd()) return setError(odd());
    const n = Number(d().count);
    if (!Number.isInteger(n) || n < 1 || n > 10_000)
      return setError("Send between 1 and 10,000 at once.");
    setError("");
    setDone(null);
    const yes = await mayWrite(props.c, {
      what: `send ${many(n, "message")} to ${props.topic}`,
      action: "Send",
    });
    if (!yes) return;
    setBusy(true);
    try {
      setDone(
        await ask<Sent>(
          props.c,
          "kafka.produce",
          { topic: props.topic, ...m, count: n, ...yes },
          120_000,
        ),
      );
    } catch (e) {
      const why = plainly(e);
      setError([why.text, why.detail].filter(Boolean).join(" "));
    } finally {
      setBusy(false);
    }
  };
  const store = async (name: string) => {
    try {
      await keep(name, props.topic, props.c.name, d());
      change(props.c, props.topic, { saved: name });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };
  const name = (title: string, initial: string, run: (v: string) => void) =>
    openPicker({
      title,
      placeholder: "Name",
      initial,
      asTyped: true,
      items: (q) => {
        const v = q.trim();
        const other = v !== d().saved && saved().some((s) => s.name === v);
        return [
          {
            id: "go",
            label: !v ? "Type a name" : other ? `${v} is taken already` : `Save as “${v}”`,
            disabled: !v || other,
            run: () => run(v),
          },
        ];
      },
    });
  const load = (which: string) => {
    if (!which) return fresh(props.c, props.topic);
    const s = saved().find((x) => x.name === which);
    if (s) put(fromSaved(s));
  };
  const options = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    const now = d().saved;
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        {
          label: "Save as another…",
          run: () => name("Save the message", "", (v) => void store(v)),
        },
        {
          label: "Rename…",
          disabled: !mine(),
          run: () =>
            name("Rename the message", now, async (v) => {
              await store(v);
              if (v !== now) await drop(now);
            }),
        },
        {
          label: "Remove the saved one…",
          danger: true,
          disabled: !mine(),
          run: async () => {
            const yes = await askConfirm({
              title: `Remove ${now}?`,
              body: "The saved message goes. What is written here stays.",
              action: "Remove",
            });
            if (!yes) return;
            await drop(now).catch((e) => notify({ kind: "error", text: message(e) }));
            change(props.c, props.topic, { saved: "" });
          },
        },
        "-",
        { label: "Send an export again…", run: () => setReplaying(true) },
      ],
      { back: el },
    );
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: a key for the button below
    <div
      class="kafka-send"
      onKeyDown={(e) => {
        if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey)) return;
        e.preventDefault();
        e.stopPropagation();
        void send();
      }}
    >
      <div class="hier-head">
        <Select
          label="Message"
          class="kafka-saved"
          value={mine() ? d().saved : ""}
          options={[
            { value: "", label: "A new message" },
            ...here().map((s) => ({ value: s.name, label: s.name })),
          ]}
          onChange={load}
        />
        <button
          type="button"
          class="btn"
          disabled={!!mine() && same(d(), mine())}
          onClick={() =>
            mine() ? void store(d().saved) : name("Save the message", "", (v) => void store(v))
          }
        >
          {mine() ? "Save" : "Save…"}
        </button>
        <button
          type="button"
          class="icon-btn"
          title="More for this message"
          aria-label="More for the message to send"
          onClick={(e) => options(e.currentTarget)}
        >
          <Icon name="more" size={14} />
        </button>
        <span class="grow" />
        <Locked c={props.c} />
        <label class="kafka-count">
          <span class="meta">Times</span>
          <input
            class="input num"
            inputmode="numeric"
            aria-label="How many times"
            value={d().count}
            onInput={(e) => put({ count: e.currentTarget.value })}
          />
        </label>
        <button
          type="button"
          class="btn primary req-send"
          disabled={busy() || !!locked(props.c)}
          onClick={() => void send()}
        >
          {busy() ? "Sending…" : "Send"}
        </button>
      </div>
      <Show when={error() || done()}>
        <div class="kafka-told">
          <Show
            when={!error()}
            fallback={
              <span class="bad selectable" role="alert">
                {error()}
              </span>
            }
          >
            <Result c={props.c} topic={props.topic} of={done() as Sent} />
          </Show>
        </div>
      </Show>
      <div class="kafka-write">
        <div class="kafka-write-side scroll">
          <div class="kafka-line">
            <span class="meta">Key</span>
            <Select
              label="Key as"
              value={d().key_format === NOTHING ? "string" : d().key_format}
              options={KEY_AS}
              onChange={(v) => put({ key_format: v })}
            />
          </div>
          <input
            class="input mono"
            aria-label="Key"
            placeholder="No key"
            spellcheck={false}
            value={d().key}
            onInput={(e) =>
              put({
                key: e.currentTarget.value,
                ...(d().key_format === NOTHING ? { key_format: "string" } : {}),
              })
            }
          />
          <div class="kafka-line">
            <span class="meta">Partition</span>
            <Select
              label="Partition"
              value={d().partition}
              options={[
                { value: "", label: d().key ? "By the key" : "Any" },
                ...Array.from({ length: props.partitions }, (_, i) => ({
                  value: String(i),
                  label: String(i),
                })),
              ]}
              onChange={(v) => put({ partition: v })}
            />
          </div>
          <span class="meta">Headers</span>
          <Pairs
            what="Header"
            rows={d().headers}
            set={(headers) => put({ headers })}
            pasted={headersIn}
          />
        </div>
        <div class="kafka-write-value">
          <div class="kafka-line">
            <span class="meta">Value</span>
            <Select
              label="Value as"
              value={d().value_format}
              options={AS}
              onChange={(v) => put({ value_format: v })}
            />
            <span class="grow" />
            <button
              type="button"
              class="btn ghost sm"
              title="Filled in for each message when it is sent"
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                openContextMenu(
                  r.left,
                  r.bottom + 3,
                  PLACEHOLDERS.map(([code, meta]) => ({
                    label: code,
                    code,
                    meta,
                    run: () => put({ value: withPlaceholder(d().value, code) }),
                  })),
                  { back: e.currentTarget },
                );
              }}
            >
              Placeholders
            </button>
          </div>
          <Show
            when={d().value_format !== NOTHING}
            fallback={
              <div class="view-empty">
                Only the key is sent. In a compacted topic that deletes what was kept for it.
              </div>
            }
          >
            <CodeBox
              label="Value to send"
              value={d().value}
              kind={/^(string|bytes)$/.test(d().value_format) ? "text" : "json"}
              onInput={(value) => value !== d().value && put({ value })}
            />
          </Show>
          <Show when={odd()}>
            <p class="kafka-note s-warn">{odd()}</p>
          </Show>
        </div>
      </div>
    </div>
  );
}
/** Into the first empty string, else at the end. */
export function withPlaceholder(text: string, code: string): string {
  const at = text.indexOf('""');
  if (at >= 0) return `${text.slice(0, at + 1)}${code}${text.slice(at + 1)}`;
  return /^\s*\{\s*\}\s*$/.test(text) ? `{\n  "id": "${code}"\n}` : text + code;
}

function Replay(props: { c: Cluster; topic: string; done: () => void }) {
  const [file, setFile] = createSignal("");
  const [same, setSame] = createSignal(false);
  const [limit, setLimit] = createSignal("10000");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [sent, setSent] = createSignal<Sent | null>(null);
  const [exports] = createRead(() =>
    call<{ exports: { file: string; bytes: number; at_ms: number }[] }>("kafka.exports", {}),
  );
  const go = async () => {
    const n = Number(limit());
    if (!Number.isInteger(n) || n < 1) return setError("At most is a number.");
    setError("");
    setSent(null);
    const yes = await mayWrite(props.c, {
      what: `send the messages of ${lastPart(file())} to ${props.topic}`,
      action: "Send them",
    });
    if (!yes) return;
    setBusy(true);
    try {
      setSent(
        await ask<Sent>(
          props.c,
          "kafka.replay",
          { topic: props.topic, file: file().trim(), keep_partitions: same(), limit: n, ...yes },
          600_000,
        ),
      );
    } catch (e) {
      const why = plainly(e);
      setError([why.text, why.detail].filter(Boolean).join(" "));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      class="run-form"
      onSubmit={(e) => {
        e.preventDefault();
        void go();
      }}
    >
      <div class="scroll org-form">
        <h3>Send an export again</h3>
        <div class="signin-row">
          <span class="fg2 signin-label">File</span>
          <div class="grow">
            <div class="kafka-file">
              <div class="grow">
                <Combo
                  label="File with messages"
                  value={file()}
                  place="A file from Export, one message in a line"
                  onInput={setFile}
                  options={() =>
                    (exports()?.exports ?? []).map((x) => ({
                      value: x.file,
                      label: lastPart(x.file).replace(/-\d+\.jsonl$/, ""),
                      meta: `${new Date(x.at_ms).toLocaleString()}, ${bytes(x.bytes)}`,
                    }))
                  }
                />
              </div>
              <Show when={inShell()}>
                <button
                  type="button"
                  class="btn"
                  onClick={() => void pickFile().then((f) => f && setFile(f))}
                >
                  Choose…
                </button>
              </Show>
            </div>
            <p class="meta">Each message goes out byte for byte as it was read.</p>
          </div>
        </div>
        <div class="signin-row">
          <span class="fg2 signin-label">At most</span>
          <div class="grow">
            <input
              class="input num"
              aria-label="At most"
              value={limit()}
              onInput={(e) => setLimit(e.currentTarget.value)}
            />
          </div>
        </div>
        <div class="signin-row">
          <span class="signin-label" />
          <label class="run-check">
            <input
              type="checkbox"
              checked={same()}
              onChange={(e) => setSame(e.currentTarget.checked)}
            />
            <span>Into the same partitions as before</span>
          </label>
        </div>
      </div>
      <Show when={error()}>
        <p class="kafka-said bad selectable" role="alert">
          {error()}
        </p>
      </Show>
      <Show when={sent()}>
        {(s) => (
          <p class="kafka-said">
            <Result c={props.c} topic={props.topic} of={s()} />
          </p>
        )}
      </Show>
      <footer class="run-form-end">
        <button
          type="submit"
          class="btn primary"
          disabled={busy() || !file().trim() || !!locked(props.c)}
        >
          {busy() ? "Sending…" : "Send them"}
        </button>
        <button type="button" class="btn" onClick={() => props.done()}>
          Back
        </button>
        <Locked c={props.c} />
      </footer>
    </form>
  );
}
