/** The Run window: what runs, its output with places that open, start and stop. */
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { addressEntries, nearOf, openAddress } from "../core/address";
import { openTerminalOf } from "../core/agentTerminal";
import { setShowJobs } from "../core/background";
import { dragFrom } from "../core/drag";
import { openView } from "../core/layout";
import { logOfRun } from "../core/logOf";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { openWeb } from "../core/os";
import {
  alive,
  broke,
  type Config,
  configs,
  editConfigs,
  failures,
  lastFailure,
  preparing,
  preparingSince,
  type Running,
  repoName,
  runningOf,
  runs,
  setShownRun,
  shownRun,
  start,
  stop,
} from "../core/running";
import { explain } from "../core/startFailure";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { whyEnded } from "../editor/logPaint";
import type { LivePart } from "../editor/springLive";
import { Icon } from "../kit/icons";
import { LogToAgent } from "./agentLogs";
import { createRunLog } from "./runLog";
import { SpringRunning } from "./springRunning";
import { SqlSent } from "./sqlSent";

/** Ended ones taken out of the list, by the start they are of. */
const [gone, setGone] = createSignal<Record<string, number>>({});
const isGone = (r?: Running) => !!r && !alive(r) && gone()[r.run] === (r.started_ms ?? 0);

const long = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min ${s % 60} s`;
  return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
};
/** Java ends with 1 when nothing caught the exception; another code is the program's own word. */
const byItself = (r?: Running) => r?.exit?.code == null || r.exit.code === 1;
/** The port of its pages. */
const portOf = (r?: Running) => r?.ports.http ?? Object.values(r?.ports ?? {})[0];
/** How a run ended, in words. */
const openDbEntry = (c: { run: string; name: string }) => ({
  label: "Open its database",
  run: () => void import("../core/db").then((d) => d.openOf(c.run, c.name)),
});

export function endOf(r: Running): string {
  const ran =
    r.started_ms && r.ended_ms
      ? ` after ${r.ended_ms - r.started_ms < 10_000 ? `${((r.ended_ms - r.started_ms) / 1000).toFixed(1)} s` : long(r.ended_ms - r.started_ms)}`
      : "";
  if (r.status === "stopped") return `Stopped${ran}`;
  if (r.exit?.code === 0) return `Finished${ran}`;
  if (r.exit?.code != null) return `Ended with code ${r.exit.code}${ran}`;
  if (r.exit?.signal === 9) return `Killed from outside${ran}`;
  return `Stopped by itself${ran}`;
}

/** A start that failed: what is wrong, and what one can do about it. */
function Failure(props: { config?: Config; text: string }) {
  const f = createMemo(() => explain(props.text));
  const [whole, setWhole] = createSignal(false);
  const open = () => {
    const at = f().at;
    const root = props.config?.root ?? "";
    if (at?.file.startsWith(root))
      goTo(root, at.file.slice(root.length).replace(/^[\\/]+/, ""), at.line, at.col);
  };
  const act = (g: (c: Config) => void) => () => props.config && g(props.config);
  return (
    <div class="run-failure selectable" role="alert">
      <Icon name="error" size={16} class="s-danger" />
      <div class="run-failure-text">
        <div class="strong">{f().title}</div>
        <p>{f().say}</p>
        <div class="run-failure-ways">
          <Show when={f().at}>
            <button type="button" class="btn sm" onClick={open}>
              Go to the line
            </button>
          </Show>
          <button type="button" class="btn sm" onClick={act((c) => void start(c))}>
            Try again
          </button>
          <Show when={f().help === "background"}>
            <button type="button" class="btn ghost sm" onClick={() => setShowJobs(true)}>
              Background work
            </button>
          </Show>
          <Show when={f().help === "setting"}>
            <button
              type="button"
              class="btn ghost sm"
              onClick={act((c) => editConfigs(c.root, c.run))}
            >
              Edit run setting
            </button>
          </Show>
          <Show when={f().details}>
            <button
              type="button"
              class="btn ghost sm"
              aria-expanded={whole()}
              onClick={() => setWhole(!whole())}
            >
              {whole() ? "Hide the build's output" : "Show the build's output"}
            </button>
          </Show>
          <button
            type="button"
            class="btn ghost sm"
            onClick={() => void copyText(props.text, "what went wrong")}
          >
            Copy
          </button>
        </div>
        <Show when={whole()}>
          <pre class="run-failure-all">{f().details}</pre>
        </Show>
      </div>
    </div>
  );
}

/** What a start is waiting for, in a sentence. */
const WAITS: Record<string, string> = {
  Building: "Compiling what changed. After that it starts, and its output appears here.",
  "Reading the libraries":
    "Asking Maven or Gradle for the libraries. This takes a minute or two the first time, then never again until the build files change.",
  "Attaching the debugger": "It runs. The debugger is joining it.",
};

/** What is shown of a Spring application: its log, or what is inside. */
const [inside, setInside] = createSignal<LivePart | "log" | "sql">("log");

export function RunView() {
  const now = () => configs().find((c) => c.run === shownRun());
  const run = () => runs().find((r) => r.run === shownRun());
  const listed = createMemo(() => {
    const seen = configs().filter(
      (c) =>
        c.kind !== "tests" &&
        !(isGone(runningOf(c)) && !preparing()[c.run]) &&
        (runningOf(c)?.started_ms || preparing()[c.run] || c.run === shownRun()),
    );
    const live = (c: Config) => (alive(runningOf(c)) || preparing()[c.run] ? 0 : 1);
    return seen.sort((a, b) => live(a) - live(b));
  });
  createEffect(() => {
    const first = listed()[0];
    if (first && !listed().some((c) => c.run === shownRun())) setShownRun(first.run);
  });
  const [clock, setClock] = createSignal(Date.now());
  createEffect(() => {
    if (!alive(run()) && !preparing()[shownRun()]) return;
    setClock(Date.now());
    const t = setInterval(() => setClock(Date.now()), 1000);
    onCleanup(() => clearInterval(t));
  });

  /** Started in a terminal or by another program: its output is there. */
  const outside = () => (preparing()[shownRun()] ? undefined : run()?.outside);
  const log = createRunLog(() => (outside() ? "" : shownRun()));
  const { lines, out, before, setBefore, openTell } = log;

  const failure = () => {
    failures();
    return alive(run()) || preparing()[shownRun()] ? undefined : lastFailure[shownRun()];
  };
  const bad = () => broke(run()) && !preparing()[shownRun()];
  /** Why it stopped although nobody stopped it. */
  const why = createMemo(() => (bad() && byItself(run()) ? whyEnded(lines()) : null));
  const about = () => {
    const doing = preparing()[shownRun()];
    if (doing) return `${doing}… ${long(clock() - (preparingSince[shownRun()] ?? clock()))}`;
    const r = run();
    if (!r?.started_ms) return "";
    if (!alive(r)) return r.status === "frozen" ? "Frozen" : endOf(r);
    if (r.status === "stopping") return "Stopping…";
    return `Running ${long(clock() - r.started_ms)}`;
  };
  const more = () => {
    const r = run();
    if (!alive(r) || !r || preparing()[shownRun()]) return "";
    return [
      r.debug_port ? `debug port ${r.debug_port}` : "",
      r.covers ? "with coverage, read once it ends" : "",
      r.rss_mb ? `${r.rss_mb} MB` : "",
      r.cpu != null && r.cpu >= 1 ? `${Math.round(r.cpu)} % CPU` : "",
    ]
      .filter(Boolean)
      .join(", ");
  };
  const ports = () => (alive(run()) ? Object.entries(run()?.ports ?? {}) : []);
  const command = () =>
    run()
      ?.command?.map((a) => (/[^\w@%+=:,./-]/.test(a) ? `'${a.replace(/'/g, "'\\''")}'` : a))
      .join(" ") ?? "";
  const others = (e: MouseEvent) => {
    const at = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const c = now();
    const r = run();
    if (!c) return;
    const items: MenuEntry[] = [
      { label: "Edit run setting…", run: () => editConfigs(c.root, c.run) },
      "-",
      {
        label: "Tell the program something",
        disabled: !alive(r) || !!r?.outside,
        reason: r?.outside ? "Type it in its terminal" : "It does not run",
        run: () => openTell(),
      },
      {
        label: "Also the output of the starts before",
        checked: before(),
        run: () => setBefore(!before()),
      },
      {
        label: alive(r) ? "Start again and record from the start" : "Start and record",
        disabled: c.kind === "tests",
        reason: "Tests are not recorded",
        run: () => void import("./performance").then((v) => v.startRecorded(c)),
      },
      {
        label: "Threads, memory and time",
        disabled: !alive(r) || !!r?.outside,
        run: () => openView("performance", { singleton: true, where: "bottom" }),
      },
      {
        ...openDbEntry(c),
        disabled: c.kind === "tests" || c.kind === "group",
      },
      "-",
      {
        label: "Copy the command line",
        disabled: !command(),
        run: () => void copyText(command(), "the command line"),
      },
      {
        label: "Copy the process number",
        disabled: !r?.pid,
        run: () => void copyText(String(r?.pid), "the process number"),
      },
    ];
    openContextMenu(at.left, at.bottom, items);
  };
  /** A Spring application that runs can be looked into; once it ends its log is left. */
  const spring = createMemo(() => {
    const c = now();
    const lives = alive(run()) && !outside();
    return c?.kind === "spring_boot" && lives && !preparing()[c.run] ? c : undefined;
  });
  const part = () => (spring() ? inside() : "log");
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
            <div class="run-how">
              <p class="strong">Nothing runs yet</p>
              <p>Three ways to start an application or a test:</p>
              <ul>
                <li>
                  In the top bar, open <em>Choose what to run</em>, pick one, and press the
                  triangle.
                </li>
                <li>
                  In the code, press <em>Run</em> or <em>Debug</em> above a main method or a test.
                </li>
                <li>In the files, right-click a folder with tests and run them.</li>
              </ul>
              <p>Its output appears here, with its port and the button to stop it.</p>
            </div>
          </div>
        }
      >
        <Show when={listed().length > 1}>
          <div class="run-list" role="listbox" aria-label="Applications">
            <For each={listed()}>
              {(c) => {
                const r = () => runningOf(c);
                const lives = () => alive(r()) || !!preparing()[c.run];
                return (
                  <div class="run-item" classList={{ on: c.run === shownRun() }}>
                    <button
                      type="button"
                      role="option"
                      aria-selected={c.run === shownRun()}
                      class="row"
                      title={`${c.name}\n${repoName(c.root)}`}
                      onPointerDown={(e) =>
                        dragFrom(e, {
                          ...{ kind: "log", path: c.run, dir: false, name: c.name },
                          log: logOfRun(c.run) ?? { run: c.run, name: c.name },
                        })
                      }
                      onClick={() => setShownRun(c.run)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        const at = { x: e.clientX, y: e.clientY };
                        const port = alive(r()) ? portOf(r()) : undefined;
                        void (port ? nearOf(port) : Promise.resolve([])).then((near) =>
                          openContextMenu(at.x, at.y, [
                            ...(port
                              ? [...addressEntries({ port, run: c.run }, near), "-" as const]
                              : []),
                            { label: "Run again", run: () => void start(c) },
                            { label: "Debug", run: () => void start(c, true) },
                            { label: "Stop", disabled: !lives(), run: () => void stop(c) },
                            "-",
                            ...(c.kind === "tests" || c.kind === "group" ? [] : [openDbEntry(c)]),
                            { label: "Edit run setting…", run: () => editConfigs(c.root, c.run) },
                          ]),
                        );
                      }}
                    >
                      <span
                        class="run-dot"
                        classList={{
                          live: alive(r()),
                          wait: !!preparing()[c.run],
                          bad: broke(r()) && !lives(),
                        }}
                      />
                      <span class="truncate grow">{c.name}</span>
                      <span class="meta">
                        {alive(r()) ? (Object.values(r()?.ports ?? {})[0] ?? "") : ""}
                      </span>
                    </button>
                    <button
                      type="button"
                      class="icon-btn"
                      classList={{ "run-stop": lives() }}
                      title={lives() ? `Stop ${c.name}` : "Take out of the list"}
                      aria-label={lives() ? `Stop ${c.name}` : `Take ${c.name} out of the list`}
                      onClick={() =>
                        lives()
                          ? void stop(c)
                          : setGone((g) => ({ ...g, [c.run]: r()?.started_ms ?? 0 }))
                      }
                    >
                      <Icon name={lives() ? "stop" : "close"} size={12} />
                    </button>
                  </div>
                );
              }}
            </For>
          </div>
        </Show>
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
              disabled={!alive(run()) && !preparing()[shownRun()]}
              onClick={act((c) => void stop(c))}
            >
              <Icon name="stop" size={14} />
            </button>
            <Show when={!outside()}>
              <LogToAgent run={shownRun()} name={now()?.name ?? ""} />
            </Show>
            <button type="button" class="icon-btn" title="More" aria-label="More" onClick={others}>
              <Icon name="more" size={14} />
            </button>
            <Show when={listed().length === 1}>
              <span class="run-name truncate">{now()?.name}</span>
            </Show>
            <span class="run-state truncate" classList={{ bad: bad() || !!failure() }}>
              {failure() ? "Did not start" : about()}
            </span>
            <For each={ports()}>
              {([name, port]) => (
                <button
                  type="button"
                  class="select run-address"
                  aria-haspopup="menu"
                  title="Open, copy or share this address"
                  onClick={(e) => void openAddress(e.currentTarget, { port, run: shownRun() })}
                >
                  {name === "http" ? `localhost:${port}` : `${name} ${port}`}
                  <Icon name="chevron" size={12} />
                </button>
              )}
            </For>
            <Show when={ports()[0]}>
              {(p) => (
                <button
                  type="button"
                  class="icon-btn"
                  title="Open in the browser"
                  aria-label="Open in the browser"
                  onClick={() => void openWeb(`http://localhost:${portOf(run()) ?? p()[1]}`)}
                >
                  <Icon name="outside" size={14} />
                </button>
              )}
            </Show>
            <span class="meta truncate grow">{more()}</span>
            <Show when={part() === "log" && !outside()}>
              <out.Tools />
            </Show>
          </div>
          <Show when={failure()}>
            <Failure config={now()} text={failure() ?? ""} />
          </Show>
          <Show when={WAITS[preparing()[shownRun()] ?? ""]}>
            {(words) => (
              <div class="run-wait" role="status">
                <span class="busy-ring" aria-hidden="true" />
                <span>{words()}</span>
              </div>
            )}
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
          <Show when={spring()}>
            {(c) => <SpringRunning config={c()} part={part()} setPart={setInside} log />}
          </Show>
          <Show when={part() === "sql"}>
            <SqlSent run={shownRun()} />
          </Show>
          {/* It stays in the page, so that one finds it as one left it. */}
          <Show when={outside()}>
            {(o) => (
              <div class="run-outside">
                <p>
                  {o().term
                    ? "It was started in a terminal, and its output is there."
                    : "It was started outside this app, so its output is where it was started."}
                </p>
                <p class="fg2">
                  Run or Debug starts it again from here, with its output, the debugger and what is
                  inside.
                </p>
                <Show when={o().term}>
                  {(t) => (
                    <button
                      type="button"
                      class="btn sm"
                      onClick={() => void openTerminalOf(t(), true)}
                    >
                      Show the terminal
                    </button>
                  )}
                </Show>
              </div>
            )}
          </Show>
          <div class="run-log" hidden={part() !== "log" || !!outside()}>
            <out.Lines />
            <log.Tell />
          </div>
        </div>
      </Show>
    </div>
  );
}
