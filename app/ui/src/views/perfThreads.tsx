/** What the threads of an application do at this moment, those that do the same together. */
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { ask, busy, groupThreads, nameOf, type Thread, threadText } from "../core/perf";
import { call } from "../core/rpc";
import { alive, type Running } from "../core/running";
import { copyText } from "../editor/gitActions";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";
import { open } from "./perfProfile";

const STATE: Record<string, string> = {
  RUNNABLE: "running",
  WAITING: "waiting",
  TIMED_WAITING: "waiting for a time",
  BLOCKED: "blocked",
};
interface Read {
  run: string;
  at: number;
  threads: Thread[];
  deadlock: boolean;
}
// What was read stays while something else is looked at.
const [read, setRead] = createSignal<Read | null>(null);

export function ThreadsPart(props: {
  run: Running | undefined;
  fits: (...s: string[]) => boolean;
}) {
  const [state, setState] = createSignal("");
  const [ownOnly, setOwnOnly] = createSignal(false);
  const [picked, setPicked] = createSignal("");
  const again = async () => {
    const r = props.run;
    if (!r || !alive(r)) return;
    const t = await ask("Reading", () =>
      call<Omit<Read, "run" | "at">>("run.threads", { run: r.run }, 60_000),
    );
    if (t) setRead({ run: r.run, at: Date.now(), ...t });
  };
  createEffect(
    on(
      () => props.run?.run,
      (run) => {
        if (run && read()?.run !== run) void again();
      },
    ),
  );
  const now = () => (read()?.run === props.run?.run ? read() : null);
  // Those without a frame are the JVM's own.
  const all = createMemo(() => (now()?.threads ?? []).filter((t) => t.frames.length));
  const count = (s: string) => all().filter((t) => t.state === s).length;
  const isOwn = (t: Thread) => t.frames.some((f) => f.source);
  const listed = createMemo(() =>
    groupThreads(
      all().filter(
        (t) =>
          (!state() || t.state === state()) &&
          (!ownOnly() || isOwn(t)) &&
          props.fits(t.name, ...t.frames.map((f) => `${f.class}.${f.method}`)),
      ),
    ).sort((a, b) => {
      const [x, y] = [a.threads[0] as Thread, b.threads[0] as Thread];
      return (
        Number(!!y.blocked_by) - Number(!!x.blocked_by) ||
        Number(isOwn(y)) - Number(isOwn(x)) ||
        Number(y.state === "RUNNABLE") - Number(x.state === "RUNNABLE") ||
        y.cpu_ms - x.cpu_ms
      );
    }),
  );
  const shown = () => listed().find((g) => g.key === picked()) ?? listed()[0];
  const first = () => shown()?.threads[0];

  return (
    <>
      <div class="hier-head">
        <button
          type="button"
          class="icon-btn"
          aria-label="Read again"
          title="Read again"
          disabled={!alive(props.run) || !!busy()}
          onClick={() => void again()}
        >
          <Icon name="reload" size={13} />
        </button>
        <For each={Object.keys(STATE)}>
          {(s) => (
            <Show when={count(s)}>
              <button
                type="button"
                class="find-toggle"
                classList={{ on: state() === s }}
                aria-pressed={state() === s}
                title={state() === s ? "Show all" : `Only those: ${STATE[s]}`}
                onClick={() => setState(state() === s ? "" : s)}
              >
                {count(s)} {STATE[s]}
              </button>
            </Show>
          )}
        </For>
        <button
          type="button"
          class="icon-btn"
          classList={{ on: ownOnly() }}
          aria-pressed={ownOnly()}
          aria-label="Only threads in my code"
          title="Only threads in my code"
          onClick={() => setOwnOnly(!ownOnly())}
        >
          <Icon name="user" size={13} />
        </button>
        <span class="truncate meta perf-facts">
          {busy() || (now() ? `As at ${new Date(now()?.at ?? 0).toLocaleTimeString()}` : "")}
        </span>
        <span class="grow" />
        <button
          type="button"
          class="icon-btn"
          aria-label="Copy all threads"
          title="Copy all threads as text"
          disabled={!all().length}
          onClick={() => void copyText(threadText(all()), "the threads")}
        >
          <Icon name="copy" size={13} />
        </button>
      </div>
      <Show when={now()?.deadlock}>
        <div class="perf-dead" role="alert">
          <Icon name="error" size={13} /> Some threads wait for each other and will never go on
          (deadlock).
        </div>
      </Show>
      <Show
        when={listed().length}
        fallback={
          <div class="view-empty">
            {busy() ||
              (!props.run
                ? "Run an application first."
                : now()
                  ? "No thread is like that."
                  : "It does not run.")}
          </div>
        }
      >
        <div class="tests-body">
          <VirtualList items={listed()} rowHeight={26} class="tests-list" label="Threads">
            {(g) => {
              const t = g.threads[0] as Thread;
              return (
                <button
                  type="button"
                  class="row tests-row perf-thread"
                  classList={{ on: shown()?.key === g.key }}
                  title={g.threads.map((x) => x.name).join("\n")}
                  onClick={() => setPicked(g.key)}
                >
                  <span
                    class="run-dot"
                    classList={{ live: t.state === "RUNNABLE", stuck: !!t.blocked_by }}
                  />
                  <span class="truncate grow">
                    {g.name}
                    <Show when={g.threads.length > 1}>
                      <span class="meta"> × {g.threads.length}</span>
                    </Show>
                  </span>
                  <span class="meta">{STATE[t.state] ?? t.state.toLowerCase()}</span>
                </button>
              );
            }}
          </VirtualList>
          <div class="tests-says selectable">
            <Show when={first()?.blocked_by}>
              {(by) => (
                <div class="tests-message">
                  It waits for a lock that{" "}
                  <button
                    type="button"
                    class="perf-link"
                    onClick={() => setPicked(groupOf(listed(), by()))}
                  >
                    {by()}
                  </button>{" "}
                  holds.
                </div>
              )}
            </Show>
            <For each={first()?.frames.filter((f) => !f.class.includes("$$Lambda"))}>
              {(f) => {
                const n = nameOf(f);
                return (
                  <div class="mono perf-frame" classList={{ meta: !f.source }}>
                    {n.at ? `${n.at}.` : ""}
                    {n.method}{" "}
                    <Show when={f.source} fallback={`${f.file}${f.line ? `:${f.line}` : ""}`}>
                      <button type="button" class="perf-link" onClick={() => open(f)}>
                        {f.file}:{f.line}
                      </button>
                    </Show>
                  </div>
                );
              }}
            </For>
          </div>
        </div>
      </Show>
    </>
  );
}
const groupOf = (all: ReturnType<typeof groupThreads>, name: string) =>
  all.find((g) => g.threads.some((t) => t.name === name))?.key ?? "";
