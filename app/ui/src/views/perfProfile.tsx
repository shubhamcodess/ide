/** A recording: as a flame graph, by method, as calls, by what it waited for, by memory. */
import { createEffect, createMemo, createSignal, For, Match, on, Show, Switch } from "solid-js";
import { openContextMenu } from "../core/menu";
import {
  around,
  ask,
  type Block,
  busy,
  type Call,
  callRows,
  flame,
  inCode,
  nameOf,
  openKept,
  ownCalls,
  type Profile,
  type Spot,
  sayFacts,
  sayMs,
  sayName,
  sayWait,
  setInCode,
  shown,
  type Wait,
} from "../core/perf";
import { bytes, share } from "../core/units";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { VirtualList } from "../kit/VirtualList";

type Part = "flame" | "hot" | "tree" | "waits" | "memory";
const PARTS: [Part, string][] = [
  ["flame", "Flame graph"],
  ["hot", "Methods"],
  ["tree", "Calls"],
  ["waits", "Waits"],
  ["memory", "Memory asked for"],
];
const [part, setPart] = createSignal<Part>("flame");
const [own, setOwn] = createSignal(true);

export const open = (s: Spot) => {
  const at = s.source ? relative(s.source) : null;
  if (at) goTo(at.root, at.path, s.line || 1);
};
export const short = (c: string) => c.split(".").pop() ?? c;

export function Where(p: { spot: Spot }) {
  const n = () => nameOf(p.spot);
  return (
    <span class="truncate mono" title={`${p.spot.class}.${p.spot.method}`}>
      <Show when={n().at}>
        <span class="meta">{n().at}.</span>
      </Show>
      {n().method}
    </span>
  );
}
export const Bar = (p: { part: number; all: number }) => (
  <span class="perf-bar" aria-hidden="true">
    <span style={{ width: `${p.all ? (p.part / p.all) * 100 : 0}%` }} />
  </span>
);
const spotMenu = (e: MouseEvent, s: Spot) => {
  e.preventDefault();
  openContextMenu(e.clientX, e.clientY, [
    {
      label: "Open the code",
      disabled: !s.source,
      reason: "Not in this project",
      run: () => open(s),
    },
    { label: "Copy the name", run: () => void copyText(`${s.class}.${s.method}`, "the name") },
  ]);
};

export function ProfilePart(props: { fits: (...s: (string | null | undefined)[]) => boolean }) {
  const [flipped, setFlipped] = createSignal<ReadonlySet<string>>(new Set());
  const [zoom, setZoom] = createSignal("");
  const [at, setAt] = createSignal<Spot | null>(null);
  const p = () => shown()?.profile;
  const all = () => p()?.samples ?? 0;
  // Nothing of one's own in it: then the libraries are what there is to see.
  const someOwn = createMemo(() => !!p()?.hot.some((h) => h.source));
  const only = () => own() && someOwn();
  const calls = createMemo(() => (only() ? ownCalls(p()?.calls ?? []) : (p()?.calls ?? [])));
  createEffect(
    on([() => shown()?.file, () => shown()?.thread, only], () => {
      setFlipped(new Set<string>());
      setZoom("");
      setAt(null);
    }),
  );
  const hot = createMemo(() =>
    (p()?.hot ?? [])
      .filter((h) => (!only() || h.source) && props.fits(h.class, h.method, sayName(h)))
      // One's own method is rarely the innermost: what it causes counts.
      .sort((a, b) => (only() ? b.total - a.total : b.own - a.own || b.total - a.total)),
  );
  const waits = createMemo(() =>
    (p()?.waits ?? [])
      .filter(
        (w) =>
          (!only() || w.by?.source) && props.fits(sayWait(w), w.by && sayName(w.by), w.through),
      )
      .sort((a, b) => Number(a.kind === "sleep") - Number(b.kind === "sleep")),
  );
  const allWait = createMemo(() => waits().reduce((n, w) => Math.max(n, w.ms), 0));
  const allocated = createMemo(() =>
    (p()?.allocated ?? []).filter(
      (a) => (!only() || a.by?.source) && props.fits(a.class, a.by && sayName(a.by)),
    ),
  );
  const allBytes = createMemo(() => (p()?.allocated ?? []).reduce((n, a) => n + a.bytes, 0));
  const threads = createMemo(() => {
    const t = Object.entries(p()?.threads ?? {}).sort((a, b) => b[1] - a[1]);
    const sum = t.reduce((n, [, c]) => n + c, 0);
    return [
      { value: "", label: "All threads" },
      ...t.map(([name, n]) => ({ value: name, label: name, meta: share(n, sum) })),
    ];
  });
  const filterThread = (thread: string) => {
    const s = shown();
    if (s) void ask("Reading", () => openKept(s, s.root, thread));
  };

  return (
    <>
      <div class="hier-head">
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
        <button
          type="button"
          class="icon-btn"
          classList={{ on: only() }}
          aria-pressed={only()}
          disabled={!someOwn()}
          aria-label="Only my code"
          title={
            someOwn()
              ? "Only my code: leaves out the frameworks between my methods"
              : "No code of this project is in it"
          }
          onClick={() => setOwn(!own())}
        >
          <Icon name="user" size={13} />
        </button>
        <button
          type="button"
          class="icon-btn"
          classList={{ on: inCode() }}
          aria-pressed={inCode()}
          aria-label="Numbers in the code"
          title="Numbers behind the lines of my code"
          onClick={() => setInCode(!inCode())}
        >
          <Icon name="markup" size={13} />
        </button>
        <Select
          label="Thread"
          value={shown()?.thread ?? ""}
          options={threads()}
          onChange={filterThread}
        />
        <span class="truncate meta perf-facts" title={shown()?.file}>
          {busy() || (p() ? `${shown()?.name}: ${sayFacts((p() as Profile).facts, bytes)}` : "")}
        </span>
      </div>
      <Switch>
        <Match when={part() === "waits"}>
          <Show
            when={waits().length}
            fallback={
              <div class="view-empty">
                {p()?.waits.length
                  ? "Nothing here for this choice. Show all code, or clear the filter."
                  : "It waited for nothing longer than about 10 ms at a time."}
              </div>
            }
          >
            <VirtualList items={waits()} rowHeight={26} class="grow" label="Waits">
              {(w: Wait) => (
                <button
                  type="button"
                  class="row perf-row"
                  classList={{ ours: !!w.by?.source }}
                  onClick={() => w.by && open(w.by)}
                  onContextMenu={(e) => w.by && spotMenu(e, w.by)}
                >
                  <Bar part={w.ms} all={allWait()} />
                  <span class="num perf-num">{sayMs(w.ms)}</span>
                  <span class="num perf-num wide meta">
                    {w.count === 1 ? "once" : `${w.count}×, longest ${sayMs(w.longest_ms)}`}
                  </span>
                  <span class="truncate">{sayWait(w)}</span>
                  <Show when={w.by}>
                    {(b) => (
                      <>
                        <span class="meta">in</span>
                        <Where spot={b()} />
                      </>
                    )}
                  </Show>
                  <Show when={w.through}>
                    {(t) => <span class="meta truncate">through {short(t())}</span>}
                  </Show>
                </button>
              )}
            </VirtualList>
          </Show>
        </Match>
        <Match when={part() === "memory"}>
          <VirtualList items={allocated()} rowHeight={26} class="grow" label="Memory asked for">
            {(a) => (
              <button
                type="button"
                class="row perf-row"
                classList={{ ours: !!a.by?.source }}
                onClick={() => a.by && open(a.by)}
                onContextMenu={(e) => a.by && spotMenu(e, a.by)}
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
        <Match when={!all()}>
          <div class="view-empty">
            It did no work while it was recorded: it only waited.{" "}
            <button type="button" class="perf-link" onClick={() => setPart("waits")}>
              See for what
            </button>
          </div>
        </Match>
        <Match when={part() === "flame"}>
          <Flame
            calls={calls()}
            samples={all()}
            zoom={zoom()}
            setZoom={setZoom}
            fits={props.fits}
          />
        </Match>
        <Match when={part() === "hot"}>
          <div class="tests-body">
            <VirtualList items={hot()} rowHeight={26} class="grow" label="Methods">
              {(h) => (
                <button
                  type="button"
                  class="row perf-row"
                  classList={{ ours: !!h.source, on: at() === h }}
                  onClick={() => setAt(h)}
                  onDblClick={() => open(h)}
                  onContextMenu={(e) => spotMenu(e, h)}
                >
                  <Bar part={only() ? h.total : h.own} all={all()} />
                  <span class="num perf-num" title="With what it calls">
                    {share(h.total, all())}
                  </span>
                  <span class="num perf-num meta" title="In the method itself">
                    {share(h.own, all())}
                  </span>
                  <Where spot={h} />
                </button>
              )}
            </VirtualList>
            <Show when={at()}>
              {(s) => (
                <Around
                  spot={s()}
                  calls={calls()}
                  samples={all()}
                  go={setAt}
                  close={() => setAt(null)}
                />
              )}
            </Show>
          </div>
        </Match>
        <Match when={part() === "tree"}>
          <VirtualList
            items={callRows(calls(), all(), flipped()).filter(
              (r) => props.fits() || props.fits(r.call.class, r.call.method, sayName(r.call)),
            )}
            rowHeight={26}
            class="grow"
            role="tree"
            label="Calls"
          >
            {(r) => {
              const flip = () => {
                const next = new Set(flipped());
                if (!next.delete(r.key)) next.add(r.key);
                setFlipped(next);
              };
              return (
                <div
                  role="treeitem"
                  tabIndex={0}
                  aria-level={r.depth + 1}
                  aria-expanded={r.call.calls.length ? r.open : undefined}
                  class="row perf-row"
                  classList={{ ours: !!r.call.source }}
                  onClick={flip}
                  onDblClick={() => open(r.call)}
                  onContextMenu={(e) => spotMenu(e, r.call)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") open(r.call);
                    else if (e.key === (r.open ? "ArrowLeft" : "ArrowRight")) flip();
                  }}
                >
                  <Bar part={r.call.total} all={all()} />
                  <span class="num perf-num">{share(r.call.total, all())}</span>
                  <span style={{ width: `${Math.min(r.depth, 40) * 10}px`, flex: "none" }} />
                  <span class="perf-fold">
                    <Show when={r.call.calls.length}>
                      <Icon name="chevron" size={11} class={r.open ? "" : "rot"} />
                    </Show>
                  </span>
                  <Where spot={r.call} />
                </div>
              );
            }}
          </VirtualList>
        </Match>
      </Switch>
    </>
  );
}

function Around(props: {
  spot: Spot;
  calls: Call[];
  samples: number;
  go: (s: Spot) => void;
  close: () => void;
}) {
  const a = createMemo(() => around(props.calls, props.spot));
  const List = (p: { title: string; of: Call[]; none: string }) => (
    <>
      <div class="perf-head">{p.title}</div>
      <For each={p.of} fallback={<div class="perf-none meta">{p.none}</div>}>
        {(c) => (
          <button
            type="button"
            class="row perf-row"
            classList={{ ours: !!c.source }}
            onClick={() => props.go(c)}
            onDblClick={() => open(c)}
            onContextMenu={(e) => spotMenu(e, c)}
          >
            <span class="num perf-num">{share(c.total, props.samples)}</span>
            <Where spot={c} />
          </button>
        )}
      </For>
    </>
  );
  return (
    <div class="perf-side">
      <div class="perf-spot">
        <Where spot={props.spot} />
        <span class="grow" />
        <Show when={props.spot.source}>
          <button type="button" class="perf-link" onClick={() => open(props.spot)}>
            Open the code
          </button>
        </Show>
        <button type="button" class="icon-btn" aria-label="Close" onClick={props.close}>
          <Icon name="close" size={12} />
        </button>
      </div>
      <List title="Called by" of={a().callers} none="Nothing: a thread begins here." />
      <List title="Calls" of={a().callees} none="Nothing that took time." />
    </div>
  );
}

const ROW = 20;
function Flame(props: {
  calls: Call[];
  samples: number;
  zoom: string;
  setZoom: (k: string) => void;
  fits: (...s: (string | null | undefined)[]) => boolean;
}) {
  let box: HTMLDivElement | undefined;
  const [over, setOver] = createSignal<Block | null>(null);
  const [here, setHere] = createSignal("");
  const blocks = createMemo(() => flame(props.calls, props.zoom));
  const deep = createMemo(() => blocks().reduce((n, b) => Math.max(n, b.depth + 1), 0));
  const said = () => over() ?? blocks().find((b) => b.key === here()) ?? null;
  const looking = () => !props.fits();
  const move = (e: KeyboardEvent) => {
    const all = blocks();
    const now = all.find((b) => b.key === here());
    if (e.key === "Escape" && props.zoom) {
      e.stopPropagation();
      props.setZoom("");
      return;
    }
    if (e.key === "Enter" && now)
      return e.metaKey || e.ctrlKey ? open(now.call) : props.setZoom(now.key);
    const side = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
    const down = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
    if (!side && !down) return;
    e.preventDefault();
    const row = all.filter((b) => b.depth === (now?.depth ?? 0) + down);
    const next = !now
      ? all[0]
      : side
        ? row[row.indexOf(now) + side]
        : down < 0
          ? row.find((b) => b.from <= now.from && b.from + b.wide >= now.from + now.wide - 1e-9)
          : row.find((b) => b.key.startsWith(`${now.key}/`));
    if (!next) return;
    setHere(next.key);
    const y = next.depth * ROW;
    if (box && (y < box.scrollTop || y > box.scrollTop + box.clientHeight - ROW))
      box.scrollTop = y - ROW;
  };
  return (
    <>
      {/* biome-ignore lint/a11y/useSemanticElements: a group of blocks, no form */}
      <div
        class="perf-flame"
        ref={box}
        role="group"
        aria-label="Flame graph"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: the arrows walk through it
        tabIndex={0}
        onKeyDown={move}
        onMouseLeave={() => setOver(null)}
      >
        <div style={{ height: `${deep() * ROW}px` }}>
          <For each={blocks()}>
            {(b) => (
              // biome-ignore lint/a11y/noStaticElementInteractions lint/a11y/useKeyWithClickEvents: keys are heard by the graph
              <div
                class="perf-block"
                classList={{
                  ours: !!b.call.source,
                  above: b.above,
                  here: here() === b.key,
                  dim: looking() && !props.fits(b.call.class, b.call.method, sayName(b.call)),
                }}
                style={{
                  left: `${b.from * 100}%`,
                  width: `${b.wide * 100}%`,
                  top: `${b.depth * ROW}px`,
                }}
                onMouseEnter={() => setOver(b)}
                onClick={(e) => {
                  setHere(b.key);
                  if (e.metaKey || e.ctrlKey) open(b.call);
                  else props.setZoom(b.key === props.zoom ? "" : b.key);
                }}
                onDblClick={() => open(b.call)}
                onContextMenu={(e) => spotMenu(e, b.call)}
              >
                <Show when={b.wide > 0.02}>{sayName(b.call)}</Show>
              </div>
            )}
          </For>
        </div>
      </div>
      <div class="perf-said">
        <Show
          when={said()}
          fallback={
            <span class="meta">
              The wider, the more time. A click makes one fill the width, a double click opens its
              code.
            </span>
          }
        >
          {(b) => (
            <>
              <span class="num">{share(b().call.total, props.samples)}</span>
              <span class="meta num">{share(b().call.own, props.samples)} itself</span>
              <Where spot={b().call} />
              <span class="meta truncate">{b().call.class}</span>
            </>
          )}
        </Show>
        <span class="grow" />
        <Show when={props.zoom}>
          <button type="button" class="perf-link" onClick={() => props.setZoom("")}>
            Whole graph
          </button>
        </Show>
      </div>
    </>
  );
}
