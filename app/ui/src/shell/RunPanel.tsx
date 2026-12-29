/**
 * The list under the top bar's run setting: what runs anywhere, the settings of
 * this repository, what the open file can start, the tests run last, and the
 * settings of other repositories. A click chooses, the buttons of a row start
 * and stop it.
 */

import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { addressEntries, nearOf } from "../core/address";
import { keyCaps, keyFor } from "../core/keymap";
import { inFolder } from "../core/layout";
import { contextMenu, type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { holds } from "../core/places";
import { call } from "../core/rpc";
import {
  again,
  alive,
  allRunning,
  broke,
  type Config,
  candidates,
  chosen,
  configFor,
  configs,
  configsOf,
  coverable,
  editConfigs,
  forgetTests,
  groupLives,
  groupsHere,
  lastFailure,
  message,
  openGroups,
  pick,
  preparing,
  recentTests,
  refreshRuns,
  repoHere,
  repoName,
  runningOf,
  saveTests,
  showRun,
  showStartValues,
  start,
  startCovered,
  stayed,
  stayWith,
  stop,
  stopAll,
  stoppable,
  testRunOf,
  testsConfig,
} from "../core/running";
import { has } from "../core/wild";
import type { Lens } from "../editor/codeTools";
import { sessions } from "../editor/debug";
import { activeFile } from "../editor/state";
import { Icon, type IconName } from "../kit/icons";
import { Keys } from "../kit/Keys";

/** " (⌃R)" behind a tooltip, when the command has a key. */
export const keyWords = (command: string) => {
  const k = keyFor(command);
  return k
    ? ` (${keyCaps(k)
        .map((s) => s.join(""))
        .join(" ")})`
    : "";
};

export const iconFor = (c: { kind: string } | undefined): IconName =>
  c?.kind === "group"
    ? "layers"
    : c?.kind === "tests"
      ? "flask"
      : c?.kind === "build"
        ? "hammer"
        : c?.kind === "spring_boot"
          ? "bean"
          : "server";

export interface RunLook {
  /** Class of the dot: nothing, `live`, `wait`, `bad`, `held`. */
  dot: string;
  words: string;
  /** Beside the name in the top bar, where there is little room. */
  short: string;
}
/** How a setting stands: what runs, waits, or ended badly. */
export function lookOf(c: Config | undefined): RunLook {
  if (!c) return { dot: "", words: "", short: "" };
  const busy = preparing()[c.run];
  if (busy) return { dot: "wait", words: `${busy}…`, short: `${busy}…` };
  if (c.kind === "tests") {
    const t = testRunOf(c);
    if (!t) return { dot: "", words: "", short: "" };
    if (Object.values(sessions).some((s) => s.test === t.id && s.state === "stopped"))
      return { dot: "held", words: "Paused in the debugger", short: "paused" };
    if (t.state === "running") return { dot: "live", words: "Running", short: "" };
    const bad = t.counts.failed + t.counts.errors;
    if (t.state === "passed")
      return { dot: "", words: `${t.counts.passed} passed`, short: `${t.counts.passed} passed` };
    if (bad) return { dot: "bad", words: `${bad} failed`, short: `${bad} failed` };
    if (t.state === "build_failed")
      return { dot: "bad", words: "The code does not compile", short: "build failed" };
    return { dot: "", words: "Stopped", short: "" };
  }
  if (c.kind === "group") {
    const { live, all, starting } = groupLives(c);
    if (starting) return { dot: "wait", words: "Starting…", short: "Starting…" };
    if (!live) return { dot: "", words: "", short: "" };
    const words = live === all ? "All run" : `${live} of ${all} run`;
    return { dot: "live", words, short: `${live}/${all}` };
  }
  const r = runningOf(c);
  if (alive(r) && r) {
    if (r.status === "stopping") return { dot: "wait", words: "Stopping…", short: "Stopping…" };
    if (Object.values(sessions).some((s) => s.run === c.run && s.state === "stopped"))
      return { dot: "held", words: "Paused in the debugger", short: "paused" };
    const port = Object.values(r.ports)[0];
    return {
      dot: "live",
      words: [
        port ? `Port ${port}` : "Running",
        r.debug_port ? "debugging" : "",
        r.rss_mb ? `${r.rss_mb} MB` : "",
      ]
        .filter(Boolean)
        .join(", "),
      short: port ? `:${port}` : "",
    };
  }
  if (r?.status === "frozen") return { dot: "", words: "Paused to free memory", short: "paused" };
  if (lastFailure[c.run]) return { dot: "bad", words: "Did not start", short: "did not start" };
  if (r?.status === "exited" && !broke(r)) return { dot: "", words: "Finished", short: "" };
  if (r?.status === "exited") return { dot: "bad", words: "Stopped by itself", short: "stopped" };
  return { dot: "", words: "", short: "" };
}

export interface Row {
  id: string;
  name: string;
  config?: Config;
  /** Not kept yet: made when it is started or chosen. */
  main?: string;
  icon: IconName;
  root: string;
}
export interface Group {
  title: string;
  rows: Row[];
}
const rowOf = (c: Config): Row => ({
  id: c.run,
  name: c.name,
  config: c,
  icon: iconFor(c),
  root: c.root,
});

/** Groups in their order; each thing once, in the first group that has it. */
export function groupsOf(o: {
  root: string;
  find: string;
  running: Config[];
  groups?: Config[];
  here: Config[];
  file: Row[];
  recent: Config[];
  others: Config[];
  found: Row[];
}): Group[] {
  const words = o.find.toLowerCase().split(/\s+/).filter(Boolean);
  const seen = new Set<string>();
  const once = (rows: Row[]) =>
    rows.filter((r) => {
      // The name of this repository would match everything in it.
      const of = r.root === o.root ? "" : repoName(r.root);
      const text = `${r.name} ${of} ${r.main ?? r.config?.main ?? ""}`.toLowerCase();
      if (seen.has(r.id) || !words.every((w) => has(text, w))) return false;
      seen.add(r.id);
      return true;
    });
  const mains = new Set(o.here.map((c) => c.main).filter(Boolean));
  const fresh = (rows: Row[]) => rows.filter((r) => !r.main || !mains.has(r.main));
  return [
    { title: "Groups", rows: once((o.groups ?? []).map(rowOf)) },
    { title: "Running", rows: once(o.running.map(rowOf)) },
    { title: repoName(o.root), rows: once(o.here.map(rowOf)) },
    { title: "In the open file", rows: once(fresh(o.file)) },
    { title: "Tests run last", rows: once(o.recent.map(rowOf)) },
    { title: "Can be started, no setting yet", rows: once(fresh(o.found)) },
    { title: "Other repositories", rows: once(o.others.map(rowOf)) },
  ].filter((g) => g.rows.length);
}

const mainRow = (root: string, main: string, spring = false): Row => ({
  id: `main:${root}:${main}`,
  name: main.split(/[.$]/).pop() ?? main,
  main,
  icon: spring ? "bean" : "play",
  root,
});

/** Projects asked for what they can start while no file is open. */
const LOOKED_AT = 40;

export function RunPanel(props: { anchor: HTMLElement; close: () => void }) {
  let box!: HTMLInputElement;
  let list!: HTMLDivElement;
  const root = () => repoHere()?.root ?? chosen()?.root ?? "";
  const [find, setFind] = createSignal("");
  const [at, setAt] = createSignal("");
  const [file, setFile] = createSignal<Row[]>([]);
  const [found, setFound] = createSignal<Row[]>([]);
  const place = props.anchor.getBoundingClientRect();
  const width = Math.min(440, window.innerWidth - 16);
  const left = Math.max(8, Math.min(place.left, window.innerWidth - width - 8));

  onMount(() => {
    box.focus();
    const now = chosen();
    if (now) setAt(now.run);
    void refreshRuns().catch(() => undefined);
    const f = activeFile();
    const here = root();
    if (f && here)
      void call<{ lenses: Lens[] }>("test.lenses", {
        path: here,
        file: `${f.root.replace(/[\\/]+$/, "")}/${f.path}`,
      })
        .then((r) =>
          setFile(
            (r.lenses ?? []).flatMap((l) => {
              const t = l.target;
              if (!t || l.disabled || l.kind === "test_method") return [];
              return l.kind === "main"
                ? t.main_class
                  ? [mainRow(here, t.main_class)]
                  : []
                : t.class
                  ? [rowOf(testsConfig(here, [{ module: t.module, class: t.class }]))]
                  : [];
            }),
          ),
        )
        .catch(() => undefined);
    if (here)
      void candidates(here)
        .then((l) => setFound(l.map((c) => mainRow(here, c.main, c.kind === "spring_boot"))))
        .catch(() => undefined);
    // No file open yet: whatever the projects of this folder can start.
    else
      for (const p of (holds()?.projects ?? []).slice(0, LOOKED_AT))
        void candidates(p.path)
          .then((l) =>
            setFound((f) => [
              ...f,
              ...l
                .filter((c) => !configs().some((x) => x.root === p.path && x.main === c.main))
                .map((c) => mainRow(p.path, c.main, c.kind === "spring_boot")),
            ]),
          )
          .catch(() => undefined);
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || contextMenu()) return;
      e.preventDefault();
      e.stopPropagation();
      props.close();
      props.anchor.focus();
    };
    const size = () => props.close();
    window.addEventListener("keydown", key, true);
    window.addEventListener("resize", size);
    onCleanup(() => {
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("resize", size);
    });
  });

  const groups = createMemo(() =>
    groupsOf({
      root: root(),
      find: find(),
      running: [...allRunning(), ...recentTests().filter(stoppable)],
      groups: groupsHere(),
      here: configsOf(root()),
      file: file(),
      recent: recentTests().filter((c) => c.root === root()),
      others: configs().filter((c) => c.root !== root() && inFolder(c.root)),
      found: found(),
    }),
  );
  const flat = createMemo(() => groups().flatMap((g) => g.rows));
  createEffect(
    on(find, () => setAt((find() ? undefined : chosen()?.run) ?? flat()[0]?.id ?? ""), {
      defer: true,
    }),
  );
  const move = (by: number) => {
    const l = flat();
    if (!l.length) return;
    const i = l.findIndex((r) => r.id === at());
    setAt(l[(i + by + l.length) % l.length]?.id ?? "");
    queueMicrotask(() => list.querySelector(".on")?.scrollIntoView({ block: "nearest" }));
  };

  /** The setting behind a row, made now when there is none yet. */
  const settle = async (r: Row) => r.config ?? configFor(r.root, r.main ?? "");
  const act = (r: Row, f: (c: Config) => unknown) => {
    props.close();
    void settle(r)
      .then(f)
      .catch((e) => notify({ kind: "error", text: message(e) }));
  };
  const choose = (r: Row) =>
    act(r, (c) => {
      pick(c);
      stayWith(c.root === repoHere()?.root ? "" : c.run);
      props.anchor.focus();
    });
  const run = (r: Row, debug: boolean) =>
    act(r, (c) => {
      stayWith(c.root === repoHere()?.root ? "" : c.run);
      return start(c, debug);
    });

  const more = async (r: Row, x: number, y: number) => {
    const c = r.config;
    const p = c && alive(runningOf(c)) ? Object.values(runningOf(c)?.ports ?? {})[0] : undefined;
    const near = p ? await nearOf(p) : [];
    const items: MenuEntry[] = [
      { label: "Choose for the top bar", run: () => choose(r) },
      ...(coverable(c)
        ? [{ label: "Run with coverage", run: () => act(r, (x) => startCovered(x)) }]
        : []),
      "-",
      ...(c && c.kind !== "tests" && (runningOf(c) || lastFailure[c.run])
        ? [{ label: "Show its output", run: () => act(r, (x) => showRun(x.run)) }]
        : []),
      ...(p
        ? [{ label: "Its address", items: addressEntries({ port: p, run: c?.run }, near) }]
        : []),
      "-",
      ...(c?.tests
        ? [
            ...(c.tests.length < 2
              ? [
                  {
                    label: "Keep as a run setting…",
                    run: () => act(r, async (x) => editConfigs(x.root, (await saveTests(x)).run)),
                  },
                ]
              : []),
            ...(recentTests().some((x) => x.run === c.run)
              ? [{ label: "Take off this list", run: () => forgetTests(c) }]
              : []),
          ]
        : [
            { label: "Edit…", run: () => act(r, (x) => editConfigs(x.root, x.run)) },
            ...(c && c.kind !== "tests" && c.kind !== "group"
              ? [
                  { label: "What it starts with", run: () => showStartValues(c) },
                  {
                    label: "Open its database",
                    run: () =>
                      act(r, async (x) => (await import("../core/db")).openOf(x.run, x.name)),
                  },
                ]
              : []),
          ]),
    ];
    openContextMenu(x, y, items);
  };

  return (
    <>
      <div class="scrim" onPointerDown={() => props.close()} />
      <div
        class="menu pop run-panel"
        role="dialog"
        aria-label="Choose what to run"
        style={{ left: `${left}px`, top: `${place.bottom + 4}px`, width: `${width}px` }}
      >
        <input
          ref={box}
          class="input"
          type="text"
          placeholder="Find an application or tests"
          aria-label="Find an application or tests"
          spellcheck={false}
          autocomplete="off"
          value={find()}
          onInput={(e) => setFind(e.currentTarget.value)}
          onKeyDown={(e) => {
            const r = flat().find((x) => x.id === at());
            if (e.key === "ArrowDown") move(1);
            else if (e.key === "ArrowUp") move(-1);
            else if (e.key === "Enter" && r) {
              if (e.shiftKey) run(r, true);
              else if (e.metaKey || e.ctrlKey) run(r, false);
              else choose(r);
            } else return;
            e.preventDefault();
            e.stopPropagation();
          }}
        />
        <div class="run-panel-list" ref={list}>
          <For
            each={groups()}
            fallback={
              <p class="meta run-panel-none">
                {find().trim() ? "Nothing has that name." : "No application was found here."}
              </p>
            }
          >
            {(g) => (
              <>
                <div class="menu-heading">{g.title}</div>
                <For each={g.rows}>
                  {(r) => {
                    const look = () => lookOf(r.config);
                    return (
                      // biome-ignore lint/a11y/noStaticElementInteractions: the name inside is the button; the row is its larger target
                      // biome-ignore lint/a11y/useKeyWithClickEvents: arrows and Enter in the box above
                      <div
                        class="menu-item run-row"
                        classList={{ on: r.id === at(), live: stoppable(r.config) }}
                        title={r.main ?? r.config?.main ?? undefined}
                        onPointerMove={() => setAt(r.id)}
                        onClick={() => choose(r)}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          void more(r, e.clientX, e.clientY);
                        }}
                      >
                        <span class="menu-check">
                          <Show when={r.id === chosen()?.run}>
                            <Icon name="check" size={12} />
                          </Show>
                        </span>
                        <Icon name={r.icon} size={14} />
                        <button type="button" class="run-row-name truncate" tabIndex={-1}>
                          {r.name}
                        </button>
                        <Show when={r.root && r.root !== root()}>
                          <span class="meta truncate run-row-repo">{repoName(r.root)}</span>
                        </Show>
                        <span class="grow" />
                        <Show when={look().words}>
                          <span class="meta num run-row-look">
                            <Show when={look().dot}>
                              <span class={`run-dot ${look().dot}`} />
                            </Show>
                            {look().words}
                          </span>
                        </Show>
                        <span class="run-row-acts">
                          <button
                            type="button"
                            class="icon-btn run-go"
                            tabIndex={-1}
                            title={again(r.config) ? "Run again" : "Run"}
                            aria-label={`${again(r.config) ? "Run again" : "Run"} ${r.name}`}
                            disabled={!!preparing()[r.id]}
                            onClick={(e) => {
                              e.stopPropagation();
                              run(r, false);
                            }}
                          >
                            <Icon name={again(r.config) ? "reload" : "play"} size={13} />
                          </button>
                          <button
                            type="button"
                            class="icon-btn run-go"
                            tabIndex={-1}
                            title="Debug"
                            aria-label={`Debug ${r.name}`}
                            disabled={!!preparing()[r.id]}
                            onClick={(e) => {
                              e.stopPropagation();
                              run(r, true);
                            }}
                          >
                            <Icon name="bug" size={13} />
                          </button>
                          <Show when={stoppable(r.config)}>
                            <button
                              type="button"
                              class="icon-btn run-stop"
                              tabIndex={-1}
                              title="Stop"
                              aria-label={`Stop ${r.name}`}
                              onClick={(e) => {
                                e.stopPropagation();
                                if (r.config) void stop(r.config);
                              }}
                            >
                              <Icon name="stop" size={13} />
                            </button>
                          </Show>
                          <button
                            type="button"
                            class="icon-btn"
                            tabIndex={-1}
                            title="More"
                            aria-label={`More for ${r.name}`}
                            onClick={(e) => {
                              e.stopPropagation();
                              const b = e.currentTarget.getBoundingClientRect();
                              void more(r, b.left, b.bottom + 3);
                            }}
                          >
                            <Icon name="more" size={13} />
                          </button>
                        </span>
                      </div>
                    );
                  }}
                </For>
              </>
            )}
          </For>
        </div>
        <hr />
        <Show when={stayed()}>
          <button
            type="button"
            class="menu-item"
            onClick={() => {
              stayWith("");
              props.close();
            }}
          >
            <span class="grow">Follow the open file again</span>
          </button>
        </Show>
        <Show when={allRunning().length > 1}>
          <button
            type="button"
            class="menu-item"
            onClick={() => {
              void stopAll();
              props.close();
            }}
          >
            <span class="grow">Stop all {allRunning().length}</span>
            <Keys command="run.stopAll" />
          </button>
        </Show>
        <button
          type="button"
          class="menu-item"
          onClick={() => {
            const c = chosen();
            editConfigs(c?.root || root(), c?.tests || c?.kind === "group" ? "" : c?.run);
            props.close();
          }}
        >
          <span class="grow">Edit run settings…</span>
          <Keys command="run.edit" />
        </button>
        <button
          type="button"
          class="menu-item"
          onClick={() => {
            const c = chosen();
            openGroups(c?.kind === "group" ? c.run : "");
            props.close();
          }}
        >
          <span class="grow">Service groups…</span>
          <Keys command="run.groups" />
        </button>
      </div>
    </>
  );
}
