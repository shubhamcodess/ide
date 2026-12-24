/** Background work: the item in the status line and the list over it. */
import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { jobs, longJobs, refreshJobs, setShowJobs, showJobs, stopJob } from "../core/background";
import { alive, type Config, configs, runningOf, showRun, stop } from "../core/running";
import { Icon } from "../kit/icons";

const took = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

function List() {
  const [now, setNow] = createSignal(Date.now());
  const running = (): Config[] => configs().filter((c) => alive(runningOf(c)));
  let box!: HTMLDivElement;
  onMount(() => {
    box.focus();
    void refreshJobs().catch(() => undefined);
    const t = setInterval(() => setNow(Date.now()), 1000);
    onCleanup(() => clearInterval(t));
  });
  return (
    <>
      <div class="scrim" onPointerDown={() => setShowJobs(false)} />
      <div
        class="pop jobs-pop"
        role="dialog"
        aria-label="Background work"
        tabIndex={-1}
        ref={box}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          setShowJobs(false);
        }}
      >
        <div class="jobs-title">Background work</div>
        <For each={jobs()} fallback={<div class="jobs-none">Nothing is being done.</div>}>
          {(j) => (
            <div class="jobs-row">
              <span class="busy-ring" aria-hidden="true" />
              <span class="grow truncate">
                {j.text} <span class="fg3">{j.project}</span>
              </span>
              <span class="meta num">{took(now() - j.since)}</span>
              <button
                type="button"
                class="icon-btn run-stop"
                aria-label={`Stop: ${j.text} ${j.project}`}
                title="Stop"
                onClick={() => void stopJob(j)}
              >
                <Icon name="stop" size={12} />
              </button>
            </div>
          )}
        </For>
        <Show when={running().length}>
          <div class="jobs-title">Applications</div>
          <For each={running()}>
            {(c) => (
              <div class="jobs-row">
                <span class="run-dot live" />
                <button
                  type="button"
                  class="jobs-open truncate"
                  title="Show its output"
                  onClick={() => {
                    setShowJobs(false);
                    showRun(c.run);
                  }}
                >
                  {c.name}
                </button>
                <span class="meta num">{Object.values(runningOf(c)?.ports ?? {})[0] ?? ""}</span>
                <button
                  type="button"
                  class="icon-btn run-stop"
                  aria-label={`Stop ${c.name}`}
                  title="Stop"
                  onClick={() => void stop(c)}
                >
                  <Icon name="stop" size={12} />
                </button>
              </div>
            )}
          </For>
        </Show>
      </div>
    </>
  );
}

export function Jobs() {
  return (
    <>
      <Show when={longJobs()[0]}>
        {(j) => (
          <button
            type="button"
            class="st st-btn"
            title="Background work: see and stop it"
            onClick={() => setShowJobs(!showJobs())}
          >
            <span class="busy-ring" aria-hidden="true" /> {j().text} {j().project}
            {longJobs().length > 1 ? ` and ${longJobs().length - 1} more` : ""}
          </button>
        )}
      </Show>
      <Show when={showJobs()}>
        <List />
      </Show>
    </>
  );
}
