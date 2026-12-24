/** The Run window: what runs, its output with places that open, start and stop. */
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { openContextMenu } from "../core/menu";
import { call } from "../core/rpc";
import {
  alive,
  type Config,
  configs,
  editConfigs,
  failures,
  lastFailure,
  preparing,
  refreshRuns,
  repoName,
  runningOf,
  runs,
  setShownRun,
  shownRun,
  start,
  stop,
} from "../core/running";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";

interface Line {
  n: number;
  text: string;
  level?: string;
  frame?: { file: string; line: number; source?: string };
}
const KEPT = 20_000;
const ROW = 18;
// biome-ignore lint/suspicious/noControlCharactersInRegex: colours a program writes start with one
const COLOURS = /\u001b\[[0-9;?]*[A-Za-z]/g;

export function RunView() {
  void refreshRuns().catch(() => undefined);
  const [lines, setLines] = createSignal<Line[]>([]);
  const [words, setWords] = createSignal("");
  const [wrap, setWrap] = createSignal(false);
  /** The end is followed until the person scrolls up. */
  const [follow, setFollow] = createSignal(true);
  let box: HTMLDivElement | undefined;

  const now = () => configs().find((c) => c.run === shownRun());
  const run = () => runs().find((r) => r.run === shownRun());
  const listed = createMemo(() => {
    const seen = configs().filter(
      (c) => c.kind !== "tests" && (runningOf(c) || preparing()[c.run] || c.run === shownRun()),
    );
    return seen;
  });
  createEffect(() => {
    const first = listed()[0];
    if (!now() && first) setShownRun(first.run);
  });

  // Read again while it lives; a new start begins again at its first line.
  createEffect(
    on([shownRun, () => run()?.pid], ([id]) => {
      setLines([]);
      setFollow(true);
      if (!id) return;
      let gone = false;
      let after = 0;
      let wait = 0;
      const read = async () => {
        try {
          const r = await call<{ status: string; last: number; lines: Line[] }>("run.logs", {
            run: id,
            after,
            limit: 2000,
          });
          if (gone) return;
          if (r.lines.length) {
            after = r.last;
            const more = r.lines.map((l) => ({ ...l, text: l.text.replace(COLOURS, "") }));
            setLines((l) => [...l, ...more].slice(-KEPT));
          }
          if (alive(r)) wait = window.setTimeout(read, r.lines.length ? 250 : 700);
          else void refreshRuns().catch(() => undefined);
        } catch {
          // It has not run yet.
        }
      };
      void read();
      onCleanup(() => {
        gone = true;
        clearTimeout(wait);
      });
    }),
  );

  const shown = createMemo(() => {
    const q = words().trim().toLowerCase();
    return q ? lines().filter((l) => l.text.toLowerCase().includes(q)) : lines();
  });
  createEffect(() => {
    shown();
    if (follow()) queueMicrotask(() => box?.scrollTo(0, box.scrollHeight));
  });
  const failure = () => {
    failures();
    return alive(run()) || preparing()[shownRun()] ? undefined : lastFailure[shownRun()];
  };
  const about = () => {
    const r = run();
    if (!r) return "";
    return [
      r.status,
      Object.values(r.ports).length ? `port ${Object.values(r.ports).join(", ")}` : "",
      r.debug_port ? `debug port ${r.debug_port}` : "",
      r.rss_mb ? `${r.rss_mb} MB` : "",
      r.pid ? `process ${r.pid}` : "",
    ]
      .filter(Boolean)
      .join(", ");
  };
  const act = (f: (c: Config) => void) => () => {
    const c = now();
    if (c) f(c);
  };
  const open = (l: Line) => {
    const at = l.frame?.source ? relative(l.frame.source) : null;
    if (at) goTo(at.root, at.path, l.frame?.line ?? 1);
  };

  return (
    <div class="run-view">
      <Show
        when={listed().length}
        fallback={
          <div class="view-empty">
            Nothing runs. Start an application with Run in the top bar, or above its main method.
          </div>
        }
      >
        <div class="run-list" role="listbox" aria-label="Applications">
          <For each={listed()}>
            {(c) => (
              <button
                type="button"
                role="option"
                aria-selected={c.run === shownRun()}
                class="row"
                classList={{ on: c.run === shownRun() }}
                onClick={() => setShownRun(c.run)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  openContextMenu(e.clientX, e.clientY, [
                    { label: "Run again", run: () => void start(c) },
                    { label: "Debug", run: () => void start(c, true) },
                    { label: "Stop", disabled: !alive(runningOf(c)), run: () => void stop(c) },
                    "-",
                    { label: "Edit…", run: () => editConfigs(c.root, c.run) },
                  ]);
                }}
              >
                <span
                  class="run-dot"
                  classList={{ live: alive(runningOf(c)), wait: !!preparing()[c.run] }}
                />
                <span class="truncate grow">{c.name}</span>
                <span class="meta truncate">{repoName(c.root)}</span>
              </button>
            )}
          </For>
        </div>
        <div class="run-main">
          <div class="hier-head">
            <button
              type="button"
              class="icon-btn run-go"
              title="Run again"
              aria-label="Run again"
              disabled={!!preparing()[shownRun()]}
              onClick={act((c) => void start(c))}
            >
              <Icon name={alive(run()) ? "reload" : "play"} size={14} />
            </button>
            <button
              type="button"
              class="icon-btn run-go"
              title="Debug"
              aria-label="Debug"
              disabled={!!preparing()[shownRun()]}
              onClick={act((c) => void start(c, true))}
            >
              <Icon name="bug" size={14} />
            </button>
            <button
              type="button"
              class="icon-btn run-stop"
              title="Stop"
              aria-label="Stop"
              disabled={!alive(run())}
              onClick={act((c) => void stop(c))}
            >
              <Icon name="stop" size={14} />
            </button>
            <button
              type="button"
              class="icon-btn"
              title="Edit run settings"
              aria-label="Edit run settings"
              onClick={act((c) => editConfigs(c.root, c.run))}
            >
              <Icon name="settings" size={14} />
            </button>
            <span class="meta truncate grow">
              {preparing()[shownRun()] ? `${preparing()[shownRun()]}…` : about()}
            </span>
            <input
              class="input run-filter"
              placeholder="Filter"
              aria-label="Filter output"
              value={words()}
              onInput={(e) => setWords(e.currentTarget.value)}
            />
            <button
              type="button"
              class="find-toggle"
              classList={{ on: wrap() }}
              aria-pressed={wrap()}
              onClick={() => setWrap(!wrap())}
            >
              Wrap
            </button>
            <button
              type="button"
              class="find-toggle"
              classList={{ on: follow() }}
              aria-pressed={follow()}
              onClick={() => setFollow(!follow())}
            >
              Follow
            </button>
            <button
              type="button"
              class="find-toggle"
              onClick={() =>
                void copyText(
                  shown()
                    .map((l) => l.text)
                    .join("\n"),
                  "Output copied",
                )
              }
            >
              Copy
            </button>
            <button type="button" class="find-toggle" onClick={() => setLines([])}>
              Clear
            </button>
          </div>
          <Show when={failure()}>
            <pre class="run-failure selectable">{failure()}</pre>
          </Show>
          <Show
            when={wrap()}
            fallback={
              <VirtualList
                items={shown()}
                rowHeight={ROW}
                class="run-out grow selectable"
                label="Output"
                ref={(el) => {
                  box = el;
                  el.addEventListener("wheel", (e) => e.deltaY < 0 && setFollow(false), {
                    passive: true,
                  });
                }}
              >
                {(l) => <OutLine line={l} open={open} />}
              </VirtualList>
            }
          >
            {/* Wrapped lines have no fixed height: the last part is shown. */}
            <div class="run-out grow selectable wrap" ref={box}>
              <For each={shown().slice(-1500)}>{(l) => <OutLine line={l} open={open} />}</For>
            </div>
          </Show>
        </div>
      </Show>
    </div>
  );
}

function OutLine(props: { line: Line; open: (l: Line) => void }) {
  const l = () => props.line;
  const tone = () =>
    /^(error|fatal|severe)$/i.test(l().level ?? "")
      ? "bad"
      : /^warn/i.test(l().level ?? "")
        ? "warn"
        : "";
  return (
    <div class={`run-line mono ${tone()}`}>
      <Show when={l().frame?.source} fallback={l().text || "\u00a0"}>
        {l().text.split("(")[0]}(
        <button type="button" class="link" onClick={() => props.open(l())}>
          {l().frame?.file}:{l().frame?.line}
        </button>
        )
      </Show>
    </div>
  );
}
