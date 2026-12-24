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
import { whyEnded } from "../editor/logPaint";
import { Icon } from "../kit/icons";
import { createOutput, type OutLine } from "../kit/Output";

const KEPT = 20_000;
const PART = 2000;

export function RunView() {
  void refreshRuns().catch(() => undefined);
  const [lines, setLines] = createSignal<OutLine[]>([]);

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

  const out = createOutput(
    lines,
    () => now()?.root ?? "",
    () => setLines([]),
  );

  // The list is read anew with every event; only another process is another output,
  // and the end of a process leaves its output where one reads it.
  const which = createMemo<string>((was) => {
    const pid = run()?.pid;
    return !pid && was.startsWith(`${shownRun()} `) ? was : `${shownRun()} ${pid ?? ""}`;
  }, "");
  // Read again while it lives; a new start begins again at its first line.
  createEffect(
    on(which, () => {
      const id = shownRun();
      setLines([]);
      out.setFollow(true);
      if (!id) return;
      let gone = false;
      let after = 0;
      let wait = 0;
      const read = async () => {
        try {
          const r = await call<{ status: string; last: number; lines: OutLine[] }>("run.logs", {
            run: id,
            after,
            limit: PART,
          });
          if (gone) return;
          if (r.lines.length) {
            after = r.last;
            const more = r.lines;
            // While one reads further up, nothing is taken away under the eyes.
            setLines((l) => [...l, ...more].slice(out.follow() ? -KEPT : -2 * KEPT));
          }
          if (r.lines.length >= PART) return void read();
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

  const failure = () => {
    failures();
    return alive(run()) || preparing()[shownRun()] ? undefined : lastFailure[shownRun()];
  };
  const ended = () => run()?.status === "exited" && !preparing()[shownRun()];
  /** Why it stopped although nobody stopped it. */
  const why = createMemo(() => (ended() ? whyEnded(lines()) : null));
  const about = () => {
    const r = run();
    if (!r) return "";
    return [
      {
        running: "Running",
        starting: "Starting",
        stopping: "Stopping",
        stopped: "Stopped",
        exited: "Stopped by itself",
      }[r.status] ?? r.status,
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
                  classList={{
                    live: alive(runningOf(c)),
                    wait: !!preparing()[c.run],
                    bad: runningOf(c)?.status === "exited" && !preparing()[c.run],
                  }}
                />
                <span class="truncate grow run-name">{c.name}</span>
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
            <out.Tools />
          </div>
          <Show when={failure()}>
            <pre class="run-failure selectable">{failure()}</pre>
          </Show>
          <Show when={!failure() && why()}>
            {(w) => (
              <button
                type="button"
                class="run-why"
                title={w().text}
                onClick={() => out.reveal(w().n)}
              >
                <Icon name="error" size={13} />
                <span class="truncate">{w().text}</span>
                <span class="meta">Show</span>
              </button>
            )}
          </Show>
          <out.Lines />
        </div>
      </Show>
    </div>
  );
}
