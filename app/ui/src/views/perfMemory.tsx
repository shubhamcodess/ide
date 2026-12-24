/** What lives on the heap by class, and what became more since an earlier count. */
import { createMemo, createSignal, Match, Show, Switch } from "solid-js";
import { askConfirm } from "../core/confirm";
import { notify } from "../core/notify";
import { fileManager, inShell } from "../core/os";
import { ask, busy, compareHeaps, type Heap, type HeapRow } from "../core/perf";
import { call } from "../core/rpc";
import { alive, type Running } from "../core/running";
import { bytes } from "../core/units";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { VirtualList } from "../kit/VirtualList";
import { reveal } from "./performance";
import { Bar } from "./perfProfile";

interface Count extends Heap {
  at: number;
}
/** Counts of each run, the newest last. */
const [counts, setCounts] = createSignal<Record<string, Count[]>>({});
const KEPT = 8;
const JDK = /^(java|javax|jdk|sun|com\.sun|kotlin|byte|char|int|long|short|boolean|float|double)\b/;

export function MemoryPart(props: { run: Running | undefined; fits: (...s: string[]) => boolean }) {
  const [sort, setSort] = createSignal<"bytes" | "more">("bytes");
  const [against, setAgainst] = createSignal(0);
  const [plain, setPlain] = createSignal(true);
  // Started again it is another process: older counts say nothing of it.
  const key = () => `${props.run?.run}#${props.run?.pid}`;
  const mine = () => counts()[key()] ?? [];
  const now = () => mine().at(-1);
  const before = () =>
    mine().find((c) => c.at === against()) ?? (mine().length > 1 ? mine()[0] : undefined);
  const count = async () => {
    const r = props.run;
    if (!r) return;
    const k = key();
    const h = await ask("Counting", () => call<Heap>("run.heap", { run: r.run }, 120_000));
    if (!h) return;
    const list = [...(counts()[k] ?? []), { ...h, at: Date.now() }];
    // The first one stays: against it a leak shows best.
    if (list.length > KEPT) list.splice(1, 1);
    setCounts({ ...counts(), [k]: list });
    if (list.length === 2) setSort("more");
  };
  const dump = async () => {
    const r = props.run;
    if (
      !r ||
      !(await askConfirm({
        title: `Write the memory of ${r.name} to a file?`,
        body: `It stands still for a moment. The file holds everything in its memory, passwords too, and can be as large as ${bytes((r.rss_mb ?? 0) * 1e6) || "its heap"}.`,
        action: "Write the file",
      }))
    )
      return;
    const d = await ask("Writing", () =>
      call<{ file: string; bytes: number }>("run.heap.dump", { run: r.run }, 600_000),
    );
    if (!d) return;
    notify({
      kind: "success",
      text: `${bytes(d.bytes)} were written. The file is under Kept.`,
      actions: [
        {
          label: inShell() ? `Show in ${fileManager()}` : "Copy path",
          run: () => reveal(d.file),
        },
      ],
    });
  };
  const rows = createMemo(() => {
    const n = now();
    if (!n) return [];
    const by = sort() === "more" && before() ? "more" : "bytes";
    return compareHeaps(n, before() ?? null)
      .filter((c) => (plain() || !JDK.test(c.class)) && props.fits(c.class))
      .sort((a, b) => b[by] - a[by]);
  });
  const signed = (n: number, say: (n: number) => string) =>
    n === 0 ? "same" : `${n > 0 ? "+" : "−"}${say(Math.abs(n))}`;
  const time = (at: number) => new Date(at).toLocaleTimeString();

  return (
    <>
      <div class="hier-head">
        <button
          type="button"
          class="btn"
          disabled={!alive(props.run) || !!busy()}
          title="It stands still for a moment: its garbage is collected first"
          onClick={() => void count()}
        >
          {busy() || (now() ? "Count again" : "Count the objects")}
        </button>
        <Show when={now()}>
          {(n) => (
            <span class="meta num">
              {bytes(n().bytes)} in {n().count.toLocaleString()} objects
            </span>
          )}
        </Show>
        <Show when={before()}>
          {(b) => (
            <>
              <Select
                label="Compare with"
                value={String(b().at)}
                options={mine()
                  .slice(0, -1)
                  .map((c) => ({
                    value: String(c.at),
                    label: `Since ${time(c.at)}`,
                    meta: bytes(c.bytes),
                  }))}
                onChange={(v) => setAgainst(Number(v))}
              />
              <button
                type="button"
                class="find-toggle"
                classList={{ on: sort() === "more" }}
                aria-pressed={sort() === "more"}
                title="What became more is first: with each count larger, it may be a leak"
                onClick={() => setSort(sort() === "more" ? "bytes" : "more")}
              >
                Growth first
              </button>
            </>
          )}
        </Show>
        <Show when={now()}>
          <button
            type="button"
            class="icon-btn"
            classList={{ on: !plain() }}
            aria-pressed={!plain()}
            aria-label="Without the JDK's own classes"
            title="Without the JDK's own classes, as strings and lists"
            onClick={() => setPlain(!plain())}
          >
            <Icon name="filter" size={13} />
          </button>
        </Show>
        <span class="grow" />
        <button
          type="button"
          class="find-toggle"
          disabled={!alive(props.run) || !!busy()}
          onClick={() => void dump()}
        >
          Write a heap dump…
        </button>
      </div>
      <Switch>
        <Match when={!now()}>
          <div class="view-empty">
            {alive(props.run)
              ? "How many objects of each class live, and how much they take. Count twice, with work in between, to see what grows."
              : "Run an application first."}
          </div>
        </Match>
        <Match when={rows().length}>
          <VirtualList items={rows()} rowHeight={26} class="grow" label="Objects by class">
            {(c: HeapRow) => (
              <div class="row perf-row">
                <Bar part={c.bytes} all={now()?.bytes ?? 0} />
                <span class="num perf-num">{bytes(c.bytes)}</span>
                <Show when={before()}>
                  <span
                    class="num perf-num"
                    classList={{ meta: c.more <= 0 }}
                    title={`${signed(c.moreCount, (n) => n.toLocaleString())} objects`}
                  >
                    {signed(c.more, bytes)}
                  </span>
                </Show>
                <span class="num perf-num wide meta">{c.count.toLocaleString()} ×</span>
                <span class="truncate mono">{c.class}</span>
              </div>
            )}
          </VirtualList>
        </Match>
        <Match when={true}>
          <div class="view-empty">No class of that name.</div>
        </Match>
      </Switch>
    </>
  );
}
