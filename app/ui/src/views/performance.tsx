/**
 * The Performance window: where a running application spends its time and
 * memory. The JDK's own tools are asked, only when a button here is pressed;
 * what the process uses now is read while the window is on screen.
 */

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
import { askConfirm } from "../core/confirm";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { fileManager, inShell, showFile } from "../core/os";
import {
  ask,
  busy,
  type Kept,
  load,
  openKept,
  type Profile,
  type Spent,
  setShown,
  shown,
} from "../core/perf";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import {
  alive,
  type Config,
  configs,
  message,
  type Running,
  refreshRuns,
  runs,
  shownRun,
  start,
} from "../core/running";
import { bytes } from "../core/units";
import { has } from "../core/wild";
import { copyText } from "../editor/gitActions";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { VirtualList } from "../kit/VirtualList";
import { MemoryPart } from "./perfMemory";
import { ProfilePart } from "./perfProfile";
import { ThreadsPart } from "./perfThreads";

type Tab = "time" | "threads" | "memory" | "kept";
const TABS: [Tab, string][] = [
  ["time", "Profile"],
  ["threads", "Threads"],
  ["memory", "Memory"],
  ["kept", "Kept"],
];
/** So often the use is read, and so many points of it are drawn. */
const EVERY = 2000;
const POINTS = 60;

// They outlive the window.
const [picked, setPicked] = createSignal("");
const [tab, setTab] = createSignal<Tab>("time");
/** When recordings began, by this computer's clock. */
const began = new Map<string, number>();

const usable = () => runs().filter((r) => alive(r) || r.recording_ms != null);
const chosen = (): Running | undefined => {
  const l = usable();
  return l.find((r) => r.run === picked()) ?? l.find((r) => r.run === shownRun()) ?? l[0];
};
const rootOf = (run: string) => configs().find((c) => c.run === run)?.root ?? "";

async function record(r: Running) {
  began.delete(r.run);
  await ask("Starting", () => call("run.record.start", { run: r.run }, 60_000));
  await refreshRuns();
}
async function finish(r: Running) {
  const done = await ask("Reading the recording", () =>
    call<{ file: string; root: string; profile: Profile }>(
      "run.record.stop",
      { run: r.run },
      300_000,
    ),
  );
  began.delete(r.run);
  await refreshRuns();
  if (done) setShown({ name: r.name, thread: "", ...done });
}
async function discard(r: Running) {
  await ask("Stopping", () => call("run.record.discard", { run: r.run }, 60_000));
  began.delete(r.run);
  await refreshRuns();
}
const show = () => openView("performance", { singleton: true, where: "bottom" });

export async function toggleRecording() {
  show();
  setTab("time");
  await refreshRuns().catch(() => undefined);
  const r = chosen();
  if (!r) return;
  if (r.recording_ms != null) await finish(r);
  else await record(r);
}
export async function startRecorded(c: Config) {
  setPicked(c.run);
  setTab("time");
  show();
  await start(c, false, false, undefined, true);
}

/** Two small curves: the last two minutes of processor and memory. */
function Now(props: { run: Running | undefined; seen: () => boolean }) {
  const [points, setPoints] = createSignal<{ cpu: number; mb: number }[]>([]);
  let last: Spent | null = null;
  // The list of runs is read anew at each event; the process stays the same.
  const process = createMemo(() => `${props.run?.run}#${props.run?.pid}`);
  createEffect(
    on(process, () => {
      last = null;
      setPoints([]);
    }),
  );
  onMount(() => {
    let gone = false;
    let wait = 0;
    const turn = async () => {
      const r = props.run;
      if (r && alive(r) && props.seen()) {
        const now = await call<Spent | null>("run.usage", { run: r.run }).catch(() => null);
        if (gone) return;
        if (now && props.run?.run === r.run) {
          const was = last;
          last = now;
          // After a pause the mean of it would look like one moment.
          if (was && now.at_ms - was.at_ms < EVERY * 3)
            setPoints((p) => [...p.slice(1 - POINTS), { cpu: load(was, now), mb: now.rss_mb }]);
        }
      }
      if (!gone) wait = window.setTimeout(turn, EVERY);
    };
    void turn();
    onCleanup(() => {
      gone = true;
      clearTimeout(wait);
    });
  });
  const line = (v: number[], most: number) =>
    v
      .map(
        (y, i) => `${((POINTS - v.length + i) / (POINTS - 1)) * 64},${15 - (y / (most || 1)) * 13}`,
      )
      .join(" ");
  const Curve = (p: {
    label: string;
    value: string;
    of: number[];
    most: number;
    about: string;
  }) => (
    <span class="perf-now" title={p.about}>
      <span class="meta">{p.label}</span>
      <svg width="64" height="16" viewBox="0 0 64 16" aria-hidden="true">
        <polyline points={line(p.of, p.most)} />
      </svg>
      <span class="num">{p.value}</span>
    </span>
  );
  const at = () => points().at(-1);
  const cpus = () => points().map((p) => p.cpu);
  const mbs = () => points().map((p) => p.mb);
  return (
    <Show when={at()}>
      {(p) => (
        <>
          <Curve
            label="CPU"
            value={`${p().cpu < 10 ? p().cpu.toFixed(1) : Math.round(p().cpu)}%`}
            of={cpus()}
            most={Math.max(5, ...cpus())}
            about={`Of the whole computer. At most ${Math.round(Math.max(...cpus()))}% while you looked`}
          />
          <Curve
            label="Memory"
            value={bytes(p().mb * 1024 * 1024)}
            of={mbs()}
            most={Math.max(...mbs()) * 1.1}
            about={`Of the whole process, not only its heap. At most ${bytes(Math.max(...mbs()) * 1024 * 1024)} while you looked`}
          />
        </>
      )}
    </Show>
  );
}

function Clock(props: { run: Running }) {
  const [now, setNow] = createSignal(Date.now());
  const id = window.setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(id));
  const since = () => {
    const { run, recording_ms } = props.run;
    if (!began.has(run)) began.set(run, Date.now() - (recording_ms ?? 0));
    return began.get(run) ?? now();
  };
  const s = () => Math.max(0, Math.round((now() - since()) / 1000));
  return (
    <span class="num">
      {Math.floor(s() / 60)}:{String(s() % 60).padStart(2, "0")}
    </span>
  );
}

export function Performance() {
  void refreshRuns().catch(() => undefined);
  let view: HTMLDivElement | undefined;
  const [words, setWords] = createSignal("");
  const run = chosen;
  const seen = () => !!view?.offsetParent && document.visibilityState === "visible";
  const recorded = () => run()?.recording_ms != null;
  const fits = (...s: (string | null | undefined)[]) =>
    !words().trim() || has(s.join(" ").toLowerCase(), words().trim().toLowerCase());

  return (
    <div class="tests-view perf-view" ref={view}>
      <div class="hier-head">
        <Select
          label="Application"
          value={run()?.run ?? ""}
          options={usable().map((r) => ({
            value: r.run,
            label: r.name,
            meta: alive(r) ? undefined : "ended",
          }))}
          empty="Nothing runs"
          onChange={setPicked}
        />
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
        <Show when={run()} keyed={false}>
          {(r) => (
            <Show
              when={recorded()}
              fallback={
                <button
                  type="button"
                  class="btn"
                  disabled={!!busy()}
                  title="Costs the application about 1% of its speed"
                  onClick={() => {
                    setTab("time");
                    void record(r());
                  }}
                >
                  <Icon name="record" size={13} /> {busy() || "Record"}
                </button>
              }
            >
              <button
                type="button"
                class="btn"
                disabled={!!busy()}
                onClick={() => {
                  setTab("time");
                  void finish(r());
                }}
              >
                <Icon name="stop" size={13} class="stop" />{" "}
                {busy() || (alive(r()) ? "Stop and show" : "Show the recording")}
                <Show when={!busy() && alive(r())}>
                  {" "}
                  <Clock run={r()} />
                </Show>
              </button>
              <button
                type="button"
                class="icon-btn"
                aria-label="Throw the recording away"
                title="Throw the recording away"
                disabled={!!busy()}
                onClick={() => void discard(r())}
              >
                <Icon name="close" size={13} />
              </button>
            </Show>
          )}
        </Show>
        <Now run={run()} seen={seen} />
        <span class="grow" />
        <input
          class="input perf-find"
          value={words()}
          placeholder="Filter"
          aria-label="Filter"
          onInput={(e) => setWords(e.currentTarget.value)}
        />
      </div>
      <Switch>
        <Match when={tab() === "time"}>
          <Show
            when={shown()}
            fallback={
              <div class="view-empty">
                {!run()
                  ? "Run an application first, or open a recording under Kept."
                  : recorded()
                    ? alive(run())
                      ? "Recording. Use the application now, then stop to see where the time went."
                      : "It ended while it was recorded. What was recorded until then can be shown."
                    : "Record while the application does the slow thing: what took the time, and what it waited for, is shown with the code."}
              </div>
            }
          >
            <ProfilePart fits={fits} />
          </Show>
        </Match>
        <Match when={tab() === "threads"}>
          <ThreadsPart run={run()} fits={fits} />
        </Match>
        <Match when={tab() === "memory"}>
          <MemoryPart run={run()} fits={fits} />
        </Match>
        <Match when={tab() === "kept"}>
          <KeptPart
            fits={fits}
            root={(k) => {
              // A file name holds less than a name can.
              const clean = (n: string) => n.replace(/[^A-Za-z0-9]/g, "-");
              const c = configs().find((x) => clean(x.name) === k.name);
              return c?.root ?? rootOf(run()?.run ?? "");
            }}
            opened={() => setTab("time")}
          />
        </Match>
      </Switch>
    </div>
  );
}

function KeptPart(props: {
  fits: (...s: string[]) => boolean;
  root: (k: Kept) => string;
  opened: () => void;
}) {
  const [kept, { refetch }] = createRead(() =>
    call<{ kept: Kept[] }>("run.recordings", {}).then((r) => r.kept),
  );
  const open = async (k: Kept) => {
    if (k.heap) return void reveal(k.file);
    if (await ask("Reading the recording", () => openKept(k, props.root(k)))) props.opened();
  };
  const remove = async (k: Kept) => {
    const sure = await askConfirm({
      title: `Remove this ${k.heap ? "heap" : "recording"} of ${k.name}?`,
      body: `${bytes(k.bytes)}, from ${new Date(k.at_ms).toLocaleString()}. It cannot be brought back.`,
      action: "Remove",
    });
    if (!sure) return;
    await call("run.recordings.remove", { file: k.file }).catch((e) =>
      notify({ kind: "error", text: message(e) }),
    );
    await refetch();
  };
  const listed = () =>
    (kept() ?? []).filter((k) => props.fits(k.name, k.heap ? "heap" : "recording"));
  return (
    <Show
      when={listed().length}
      fallback={
        <div class="view-empty">
          {kept.loading
            ? "Reading…"
            : kept()?.length
              ? "Nothing of that name."
              : "The last ten recordings are kept here, and each heap until you remove it."}
        </div>
      }
    >
      <VirtualList items={listed()} rowHeight={26} class="grow" label="Kept recordings and heaps">
        {(k) => (
          <div class="row perf-row ours">
            <Icon name={k.heap ? "memory" : "record"} size={13} />
            <button
              type="button"
              class="perf-kept truncate"
              classList={{ now: shown()?.file === k.file }}
              title={k.heap ? `Show in ${fileManager()}` : "Show this recording"}
              onClick={() => void open(k)}
            >
              {k.name}
            </button>
            <span class="meta">{k.heap ? "Heap" : "Recording"}</span>
            <span class="meta num">{new Date(k.at_ms).toLocaleString()}</span>
            <span class="meta num">{bytes(k.bytes)}</span>
            <span class="grow" />
            <button
              type="button"
              class="icon-btn"
              aria-label={inShell() ? `Show in ${fileManager()}` : "Copy path"}
              title={inShell() ? `Show in ${fileManager()}` : "Copy path"}
              onClick={() => reveal(k.file)}
            >
              <Icon name={inShell() ? "folder" : "copy"} size={13} />
            </button>
            <button
              type="button"
              class="icon-btn"
              aria-label="Remove"
              title="Remove"
              onClick={() => void remove(k)}
            >
              <Icon name="trash" size={13} />
            </button>
          </div>
        )}
      </VirtualList>
    </Show>
  );
}
export const reveal = (file: string) =>
  inShell() ? void showFile(file) : void copyText(file, "the path");
