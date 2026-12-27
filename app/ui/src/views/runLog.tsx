/**
 * What a run writes, read as long as it lives, and the line in which the
 * program is told something. Shown in the Run window and in the Debugger.
 */
import { createEffect, createMemo, createSignal, on, onCleanup, Show } from "solid-js";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { alive, configs, message, preparing, refreshRuns, runs } from "../core/running";
import { session } from "../editor/debug";
import { testOutput } from "../editor/testing";
import { Icon } from "../kit/icons";
import { createOutput, type OutLine, TOLD } from "../kit/Output";
import { LogToAgent } from "./agentLogs";

const KEPT = 20_000;
const PART = 2000;
/** How often the memory of what runs is read again. */
const LOOK_MS = 5000;

export function createRunLog(id: () => string) {
  void refreshRuns().catch(() => undefined);
  const [lines, setLines] = createSignal<OutLine[]>([]);
  const now = () => configs().find((c) => c.run === id());
  const run = () => runs().find((r) => r.run === id());
  /** Reads what is new at once, not only when it is time again. */
  let soon = () => {};

  /** The field for what the program is told: asked for, or one typed on the output. */
  const [telling, setTelling] = createSignal(false);
  const [text, setText] = createSignal("");
  let tell: HTMLInputElement | undefined;
  const openTell = (first = "") => {
    if (!alive(run())) return;
    setTelling(true);
    setText((t) => t + first);
    queueMicrotask(() => tell?.focus());
  };
  const send = async (end = false) => {
    const said = text();
    const which = id();
    try {
      await call("run.input", { run: which, ...(end && !said ? {} : { text: said }), end });
      setText("");
      setLines((l) => [
        ...l,
        {
          n: (l[l.length - 1]?.n ?? 0) + 0.001,
          text: end && !said ? "End of input" : said,
          level: TOLD,
        },
      ]);
      out.setFollow(true);
      if (end) setTelling(false);
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };

  const out = createOutput(lines, () => now()?.root ?? "", {
    clear: () => setLines([]),
    name: () => now()?.name ?? "output",
    onType: openTell,
  });

  /** Also what the starts before this one wrote. */
  const [before, setBefore] = createSignal(false);
  createEffect(on(id, () => setBefore(false), { defer: true }));
  // The list is read anew with every event; only another start is another output.
  const which = createMemo(() => `${id()} ${run()?.started_ms ?? ""} ${before()}`);
  // What the start before wrote would pass for the new one's while that is built.
  createEffect(
    on(
      () => preparing()[id()] === "Building",
      (building) => building && !before() && setLines([]),
    ),
  );
  // Read again while it lives; a new start begins again at its first line.
  createEffect(
    on(which, () => {
      const mine = id();
      setLines([]);
      setText("");
      setTelling(false);
      out.setFollow(true);
      if (!mine || !run()?.started_ms) return;
      let gone = false;
      let after = before() ? 0 : (run()?.began ?? 0);
      let looked = Date.now();
      let wait = 0;
      let reading = false;
      const read = async () => {
        clearTimeout(wait);
        reading = true;
        try {
          const r = await call<{ status: string; last: number; lines: OutLine[] }>("run.logs", {
            run: mine,
            after,
            limit: PART,
            next: true,
          });
          if (gone) return;
          if (r.lines.length) {
            const more = r.lines;
            after = more[more.length - 1]?.n ?? r.last;
            // While one reads further up, nothing is taken away under the eyes.
            setLines((l) => [...l, ...more].slice(out.follow() ? -KEPT : -2 * KEPT));
          }
          // More waits already: read on, one after the other.
          if (r.lines.length >= PART) wait = window.setTimeout(read);
          else if (alive(r)) wait = window.setTimeout(read, r.lines.length ? 250 : 700);
          if (!alive(r) || Date.now() - looked > LOOK_MS) {
            looked = Date.now();
            void refreshRuns().catch(() => undefined);
          }
        } catch {
          // It has not run yet.
        } finally {
          reading = false;
        }
      };
      void read();
      soon = () => {
        if (reading || gone) return;
        clearTimeout(wait);
        // What was just written is on its way through the pipe.
        wait = window.setTimeout(read, 40);
      };
      onCleanup(() => {
        gone = true;
        clearTimeout(wait);
      });
    }),
  );

  const Tell = () => (
    <Show when={telling() && alive(run())}>
      <div class="run-tell">
        <Icon name="chevron" size={12} />
        <input
          ref={tell}
          class="mono"
          aria-label="What the program is told"
          placeholder="Type for the program, Enter sends it"
          value={text()}
          onInput={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              void send();
            } else if (e.key === "Escape") {
              e.stopPropagation();
              setTelling(false);
            } else if (e.ctrlKey && e.key === "d") {
              e.preventDefault();
              void send(true);
            }
          }}
        />
        <button
          type="button"
          class="btn quiet"
          title={"End of input\nWhat a program that reads until the end waits for (Ctrl D)"}
          onClick={() => void send(true)}
        >
          End input
        </button>
      </div>
    </Show>
  );
  return { lines, out, before, setBefore, openTell, Tell, soon: () => soon() };
}

/** The log of what is debugged, up to where it stands. */
export function DebugLog() {
  return (
    <Show
      when={session()?.run}
      keyed
      fallback={
        <Show
          when={session()?.test}
          fallback={
            <div class="view-empty">It was started elsewhere: its log is where it was started.</div>
          }
        >
          <TestLog />
        </Show>
      }
    >
      {(run) => <RunLog run={run} />}
    </Show>
  );
}
function RunLog(props: { run: string }) {
  const log = createRunLog(() => props.run);
  // It stands somewhere new: what the line before wrote is wanted now.
  createEffect(
    on(
      () => session()?.stops,
      () => log.soon(),
      { defer: true },
    ),
  );
  return (
    <>
      <div class="hier-head">
        <span class="meta grow">Log</span>
        <LogToAgent run={props.run} name={session()?.name ?? props.run} />
        <log.out.Tools />
      </div>
      <log.out.Lines />
      <log.Tell />
    </>
  );
}
function TestLog() {
  const out = createOutput(testOutput, () => session()?.root ?? "");
  return (
    <>
      <div class="hier-head">
        <span class="meta grow">Log</span>
        <out.Tools />
      </div>
      <out.Lines />
    </>
  );
}
