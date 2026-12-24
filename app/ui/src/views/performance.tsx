/**
 * The Performance window: where a running application spends its time and
 * memory. The JDK's own tools are asked, only when a button here is pressed.
 */
import { createMemo, createSignal, For, Match, Show, Switch } from "solid-js";
import { askConfirm } from "../core/confirm";
import { notify } from "../core/notify";
import { fileManager, inShell, showFile } from "../core/os";
import { call } from "../core/rpc";
import { alive, message, refreshRuns, runs, shownRun } from "../core/running";
import { bytes, share } from "../core/units";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";

interface Spot {
  class: string;
  method: string;
  line: number;
  source?: string;
}
interface Hot extends Spot {
  own: number;
  total: number;
}
export interface Call extends Hot {
  calls: Call[];
}
interface Profile {
  samples: number;
  hot: Hot[];
  calls: Call[];
  allocated: { class: string; bytes: number; by?: Hot | null }[];
  threads: Record<string, number>;
}
interface Thread {
  name: string;
  state: string;
  daemon: boolean;
  cpu_ms: number;
  frames: (Spot & { file: string })[];
  blocked_by?: string | null;
}
interface Heap {
  classes: { class: string; count: number; bytes: number }[];
  count: number;
  bytes: number;
}
type Tab = "time" | "threads" | "memory";

const short = (c: string) => c.split(".").pop() ?? c;
const open = (s: Spot) => {
  const at = s.source ? relative(s.source) : null;
  if (at) goTo(at.root, at.path, s.line || 1);
};

export interface CallRow {
  key: string;
  depth: number;
  call: Call;
  open: boolean;
}
/** The tree as rows; `flipped` are the ones the person opened or closed. */
export function callRows(calls: Call[], all: number, flipped: ReadonlySet<string>): CallRow[] {
  const out: CallRow[] = [];
  const walk = (list: Call[], depth: number, at: string) => {
    for (const c of list) {
      const key = `${at}/${c.class}.${c.method}`;
      // The way to where the time goes is open at the start.
      const wide = c.total >= all * 0.2 && c.calls.length > 0;
      const isOpen = flipped.has(key) ? !wide : wide;
      out.push({ key, depth, call: c, open: isOpen });
      if (isOpen) walk(c.calls, depth + 1, key);
    }
  };
  walk(calls, 0, "");
  return out;
}

// They outlive the window: a recording goes on while something else is looked at.
const [recording, setRecording] = createSignal<Record<string, number>>({});
const [profiles, setProfiles] = createSignal<Record<string, Profile>>({});
const [picked, setPicked] = createSignal("");

export function Performance() {
  void refreshRuns().catch(() => undefined);
  const [tab, setTab] = createSignal<Tab>("time");
  const [part, setPart] = createSignal<"hot" | "tree" | "memory">("hot");
  const [own, setOwn] = createSignal(false);
  const [busy, setBusy] = createSignal("");
  const [threads, setThreads] = createSignal<{ threads: Thread[]; deadlock: boolean } | null>(null);
  const [heap, setHeap] = createSignal<Heap | null>(null);
  const [words, setWords] = createSignal("");
  const [flipped, setFlipped] = createSignal<ReadonlySet<string>>(new Set());
  const [thread, setThread] = createSignal("");

  const live = () => runs().filter(alive);
  const run = () => {
    const l = live();
    return l.find((r) => r.run === picked()) ?? l.find((r) => r.run === shownRun()) ?? l[0];
  };
  const key = () => run()?.run ?? picked();
  const profile = () => profiles()[key()];
  const fits = (...s: (string | undefined)[]) =>
    !words().trim() || s.join(" ").toLowerCase().includes(words().trim().toLowerCase());

  const ask = async <T,>(what: string, command: string, timeout = 60_000): Promise<T | null> => {
    const r = run();
    if (!r) return null;
    setBusy(what);
    try {
      return await call<T>(command, { run: r.run }, timeout);
    } catch (e) {
      notify({ kind: "error", text: message(e) });
      return null;
    } finally {
      setBusy("");
    }
  };
  const record = async () => {
    const r = run();
    if (!r) return;
    if (!recording()[r.run]) {
      if (await ask("Starting", "run.record.start"))
        setRecording({ ...recording(), [r.run]: Date.now() });
      return;
    }
    const done = await ask<{ profile: Profile }>(
      "Reading the recording",
      "run.record.stop",
      300_000,
    );
    const { [r.run]: _, ...rest } = recording();
    setRecording(rest);
    if (done) {
      setFlipped(new Set<string>());
      setProfiles({ ...profiles(), [r.run]: done.profile });
    }
  };
  const readThreads = async () => setThreads((await ask("Reading", "run.threads")) ?? threads());
  const readHeap = async () => setHeap((await ask("Counting", "run.heap", 120_000)) ?? heap());
  const dump = async () => {
    const r = run();
    if (
      !r ||
      !(await askConfirm({
        title: `Write the memory of ${r.name} to a file?`,
        body: `It stands still for a moment. The file holds everything in its memory, passwords too, and can be as large as ${bytes((r.rss_mb ?? 0) * 1e6) || "its heap"}.`,
        action: "Write the file",
      }))
    )
      return;
    const d = await ask<{ file: string; bytes: number }>("Writing", "run.heap.dump", 600_000);
    if (!d) return;
    notify({
      kind: "success",
      text: `${bytes(d.bytes)} were written: ${d.file}`,
      actions: [
        inShell()
          ? { label: `Show in ${fileManager()}`, run: () => void showFile(d.file) }
          : { label: "Copy path", run: () => void copyText(d.file, "Path copied") },
      ],
    });
  };

  const hot = createMemo(() =>
    (profile()?.hot ?? []).filter((h) => (!own() || h.source) && fits(h.class, h.method)),
  );
  const tree = createMemo(() => {
    const p = profile();
    return p ? callRows(p.calls, p.samples, flipped()) : [];
  });
  const allocated = createMemo(() =>
    (profile()?.allocated ?? []).filter((a) => fits(a.class, a.by?.class, a.by?.method)),
  );
  const allBytes = createMemo(() => (profile()?.allocated ?? []).reduce((n, a) => n + a.bytes, 0));
  const listed = createMemo(() =>
    (threads()?.threads ?? [])
      .filter((t) => t.frames.length && fits(t.name, t.state))
      .sort(
        (a, b) =>
          Number(!!b.blocked_by) - Number(!!a.blocked_by) ||
          Number(b.frames.some((f) => f.source)) - Number(a.frames.some((f) => f.source)) ||
          b.cpu_ms - a.cpu_ms,
      ),
  );
  const shown = () => listed().find((t) => t.name === thread()) ?? listed()[0];

  const Where = (p: { spot: Spot }) => (
    <span class="truncate mono" title={`${p.spot.class}.${p.spot.method}`}>
      <span class="meta">{short(p.spot.class)}.</span>
      {p.spot.method}
    </span>
  );
  const Bar = (p: { part: number; all: number }) => (
    <span class="perf-bar" aria-hidden="true">
      <span style={{ width: `${p.all ? (p.part / p.all) * 100 : 0}%` }} />
    </span>
  );

  return (
    <div class="tests-view">
      <div class="hier-head">
        <select
          class="input"
          aria-label="Application"
          value={key()}
          onChange={(e) => {
            setPicked(e.currentTarget.value);
            setThreads(null);
            setHeap(null);
          }}
        >
          <For each={live()} fallback={<option value="">Nothing runs</option>}>
            {(r) => <option value={r.run}>{r.name}</option>}
          </For>
        </select>
        <For
          each={
            [
              ["time", "Profile"],
              ["threads", "Threads"],
              ["memory", "Memory"],
            ] as [Tab, string][]
          }
        >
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
        <span class="tool-gap" />
        <Switch>
          <Match when={tab() === "time"}>
            <button
              type="button"
              class="btn"
              disabled={!run() || !!busy()}
              onClick={() => void record()}
            >
              {busy() || (recording()[key()] ? "Stop and show" : "Record")}
            </button>
            <Show when={profile()}>
              <For
                each={
                  [
                    ["hot", "Busiest methods"],
                    ["tree", "Calls"],
                    ["memory", "Memory asked for"],
                  ] as const
                }
              >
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
              <Show when={part() === "hot"}>
                <button
                  type="button"
                  class="find-toggle"
                  classList={{ on: own() }}
                  aria-pressed={own()}
                  onClick={() => setOwn(!own())}
                >
                  Only my code
                </button>
              </Show>
            </Show>
          </Match>
          <Match when={tab() === "threads"}>
            <button
              type="button"
              class="btn"
              disabled={!run() || !!busy()}
              onClick={() => void readThreads()}
            >
              {busy() || (threads() ? "Read again" : "Read the threads")}
            </button>
          </Match>
          <Match when={tab() === "memory"}>
            <button
              type="button"
              class="btn"
              disabled={!run() || !!busy()}
              onClick={() => void readHeap()}
            >
              {busy() || (heap() ? "Count again" : "Count the objects")}
            </button>
            <button
              type="button"
              class="find-toggle"
              disabled={!run() || !!busy()}
              onClick={() => void dump()}
            >
              Write a heap dump…
            </button>
          </Match>
        </Switch>
        <input
          class="input grow"
          value={words()}
          placeholder="Filter"
          aria-label="Filter"
          onInput={(e) => setWords(e.currentTarget.value)}
        />
      </div>
      <Switch>
        <Match when={!run() && !profile()}>
          <div class="view-empty">Run an application first. What it does is then shown here.</div>
        </Match>
        <Match when={tab() === "time" && recording()[key()]}>
          <div class="view-empty">
            Recording. Use the application now, then press “Stop and show”.
          </div>
        </Match>
        <Match when={tab() === "time" && !profile()}>
          <div class="view-empty">
            Record while the application does the slow thing: the methods that took the time are
            shown, with their code. It costs the application about 1% of its speed.
          </div>
        </Match>
        <Match when={tab() === "time" && profile()?.samples === 0 && part() !== "memory"}>
          <div class="view-empty">It did nothing while it was recorded: it only waited.</div>
        </Match>
        <Match when={tab() === "time" && part() === "hot"}>
          <VirtualList items={hot()} rowHeight={26} class="grow" label="Busiest methods">
            {(h) => (
              <button
                type="button"
                class="row perf-row"
                classList={{ ours: !!h.source }}
                onClick={() => open(h)}
              >
                <Bar part={h.own} all={profile()?.samples ?? 0} />
                <span class="num perf-num">{share(h.own, profile()?.samples ?? 0)}</span>
                <span class="num perf-num meta" title="With what it calls">
                  {share(h.total, profile()?.samples ?? 0)}
                </span>
                <Where spot={h} />
              </button>
            )}
          </VirtualList>
        </Match>
        <Match when={tab() === "time" && part() === "tree"}>
          <VirtualList items={tree()} rowHeight={26} class="grow" role="tree" label="Calls">
            {(r) => (
              <div
                role="treeitem"
                tabIndex={0}
                aria-level={r.depth + 1}
                aria-expanded={r.call.calls.length ? r.open : undefined}
                class="row perf-row"
                classList={{ ours: !!r.call.source }}
                onClick={() => {
                  const next = new Set(flipped());
                  if (!next.delete(r.key)) next.add(r.key);
                  setFlipped(next);
                }}
                onDblClick={() => open(r.call)}
                onKeyDown={(e) => e.key === "Enter" && open(r.call)}
              >
                <Bar part={r.call.total} all={profile()?.samples ?? 0} />
                <span class="num perf-num">{share(r.call.total, profile()?.samples ?? 0)}</span>
                <span style={{ width: `${Math.min(r.depth, 40) * 10}px`, flex: "none" }} />
                <span class="perf-fold">
                  <Show when={r.call.calls.length}>
                    <Icon name="chevron" size={11} class={r.open ? "" : "rot"} />
                  </Show>
                </span>
                <Where spot={r.call} />
                <Show when={r.call.source}>
                  <button
                    type="button"
                    class="link"
                    onClick={(e) => {
                      e.stopPropagation();
                      open(r.call);
                    }}
                  >
                    code
                  </button>
                </Show>
              </div>
            )}
          </VirtualList>
        </Match>
        <Match when={tab() === "time" && part() === "memory"}>
          <VirtualList items={allocated()} rowHeight={26} class="grow" label="Memory asked for">
            {(a) => (
              <button
                type="button"
                class="row perf-row"
                classList={{ ours: !!a.by?.source }}
                onClick={() => a.by && open(a.by)}
              >
                <Bar part={a.bytes} all={allBytes()} />
                <span class="num perf-num">{bytes(a.bytes)}</span>
                <span class="truncate mono" title={a.class}>
                  {short(a.class)}
                </span>
                <Show when={a.by}>
                  {(b) => (
                    <>
                      <span class="meta">mostly in</span>
                      <Where spot={b()} />
                    </>
                  )}
                </Show>
              </button>
            )}
          </VirtualList>
        </Match>
        <Match when={tab() === "threads"}>
          <Show
            when={threads()}
            fallback={
              <div class="view-empty">
                What every thread does at this moment, and which one waits for which.
              </div>
            }
          >
            <Show when={threads()?.deadlock}>
              <pre class="run-failure">
                Some threads wait for each other and will never go on (deadlock).
              </pre>
            </Show>
            <div class="tests-body">
              <VirtualList items={listed()} rowHeight={26} class="tests-list" label="Threads">
                {(t) => (
                  <button
                    type="button"
                    class="row tests-row perf-thread"
                    classList={{ on: shown() === t }}
                    onClick={() => setThread(t.name)}
                  >
                    <span
                      class="run-dot"
                      classList={{ live: t.state === "RUNNABLE", stuck: !!t.blocked_by }}
                    />
                    <span class="truncate grow">{t.name}</span>
                    <span class="meta">{STATE[t.state] ?? t.state.toLowerCase()}</span>
                    <span class="meta num">{t.cpu_ms} ms</span>
                  </button>
                )}
              </VirtualList>
              <div class="tests-says selectable">
                <Show when={shown()?.blocked_by}>
                  <div class="tests-message">
                    It waits for a lock that “{shown()?.blocked_by}” holds.
                  </div>
                </Show>
                <For each={shown()?.frames}>
                  {(f) => (
                    <div class="mono perf-frame">
                      <Show
                        when={f.source}
                        fallback={
                          <span class="meta">
                            {f.class}.{f.method} ({f.file}
                            {f.line ? `:${f.line}` : ""})
                          </span>
                        }
                      >
                        {f.class}.{f.method} (
                        <button type="button" class="link" onClick={() => open(f)}>
                          {f.file}:{f.line}
                        </button>
                        )
                      </Show>
                    </div>
                  )}
                </For>
              </div>
            </div>
          </Show>
        </Match>
        <Match when={tab() === "memory"}>
          <Show
            when={heap()}
            fallback={
              <div class="view-empty">
                How many objects of each class live, and how much they take. The application stands
                still for a moment, as its garbage is collected first.
              </div>
            }
          >
            {(h) => (
              <VirtualList
                items={h().classes.filter((c) => fits(c.class))}
                rowHeight={26}
                class="grow"
                label="Objects by class"
              >
                {(c) => (
                  <div class="row perf-row">
                    <Bar part={c.bytes} all={h().bytes} />
                    <span class="num perf-num">{bytes(c.bytes)}</span>
                    <span class="num perf-num meta">{c.count.toLocaleString()}</span>
                    <span class="truncate mono">{c.class}</span>
                  </div>
                )}
              </VirtualList>
            )}
          </Show>
        </Match>
      </Switch>
    </div>
  );
}

const STATE: Record<string, string> = {
  RUNNABLE: "runs",
  WAITING: "waits",
  TIMED_WAITING: "sleeps",
  BLOCKED: "blocked",
};
