/**
 * A running Spring application from the inside: its endpoints, beans, settings
 * and health, each a click from its code. In the Run window beside the log, and
 * in the Spring window.
 */

import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  on,
  Show,
  Switch,
} from "solid-js";
import { askRun } from "../core/http";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import {
  alive,
  type Config,
  message,
  preparing,
  profileOf,
  runningOf,
  saveProfile,
  start,
} from "../core/running";
import { has } from "../core/wild";
import { addLibrary } from "../editor/addLibrary";
import { sessions } from "../editor/debug";
import { copyText } from "../editor/fileActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import {
  type ConfigValues,
  fileOf,
  type LiveGroup,
  type LiveLine,
  type LivePart,
  NotShown,
  readLive,
  shownWith,
} from "../editor/springLive";
import { curlOf, openPlace, type Project, readModel } from "../editor/springPlaces";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";

const PARTS: [LivePart, string][] = [
  ["mappings", "Endpoints"],
  ["beans", "Beans"],
  ["env", "Settings"],
  ["health", "Health"],
];
const ROW = 28;

export interface Row {
  id: string;
  depth: 0 | 1 | 2;
  open?: boolean;
  head?: string;
  count?: number;
  line?: LiveLine;
  /** A bean under another: how they are tied, and its name. */
  tie?: { word: string; name: string };
}
/** Groups with their lines, and under an opened bean what it is tied to. */
export function rowsOf(
  groups: LiveGroup[],
  words: string,
  flipped: ReadonlySet<string>,
  opened: ReadonlySet<string>,
): Row[] {
  const want = words.toLowerCase().split(/\s+/).filter(Boolean);
  return groups.flatMap((g) => {
    const lines = want.length
      ? g.lines.filter((l) => {
          const all = [l.tag, l.text, l.meta, l.note, l.type].join(" ").toLowerCase();
          return want.every((w) => has(all, w));
        })
      : g.lines;
    if (!lines.length) return [];
    const open = want.length > 0 || flipped.has(g.name) === !!g.quiet;
    const head: Row = { id: `head:${g.name}`, depth: 0, head: g.name, count: lines.length, open };
    if (!open) return [head];
    return [
      head,
      ...lines.flatMap((line): Row[] => {
        const ties = !!(line.needs?.length || line.usedBy?.length);
        const wide = ties && opened.has(line.id);
        const row: Row = { id: line.id, depth: 1, line, ...(ties ? { open: wide } : {}) };
        const tie = (word: string) => (name: string) => ({
          id: `${line.id}>${word}>${name}`,
          depth: 2 as const,
          tie: { word, name },
        });
        return wide
          ? [
              row,
              ...(line.needs ?? []).map(tie("needs")),
              ...(line.usedBy ?? []).map(tie("used by")),
            ]
          : [row];
      }),
    ];
  });
}

/** The code of a class or of one of its methods, when the project has it. */
async function openClass(c: Config, model: Project[], l: { type?: string; method?: string }) {
  const type = l.type ?? "";
  const simple = type.split(/[.$]/).pop() ?? "";
  const folder = type.split(".").slice(0, -1).join("/");
  // Two classes can share a name: the one in the same folder as its package is meant.
  const best = <T extends { place: { path: string } }>(all: T[]) =>
    all.find((x) => x.place.path.includes(`${folder}/`)) ?? (all.length === 1 ? all[0] : undefined);
  const known = l.method
    ? best(
        model
          .flatMap((p) => p.endpoints)
          .filter((e) => e.kind === "server" && e.handler === `${simple}.${l.method}`),
      )
    : best(model.flatMap((p) => p.beans).filter((b) => b.type.split(".").pop() === simple));
  if (known) return openPlace(known.place);
  const { source } = await call<{ source: string | null }>("run.source", {
    root: c.root,
    class: type,
  });
  if (!source) return notify({ kind: "info", text: `${simple} comes from a library.` });
  const at = relative(source) ?? { root: c.root, path: source.replace(`${c.root}/`, "") };
  goTo(at.root, at.path, 1);
}

export function SpringRunning(props: {
  config: Config;
  part: LivePart | "log" | "sql";
  setPart: (p: LivePart | "log" | "sql") => void;
  /** The output is one of the choices; whoever shows this shows it too. */
  log?: boolean;
  /** Before the parts, such as a choice of the application. */
  lead?: JSX.Element;
}) {
  const [words, setWords] = createSignal("");
  const [flipped, setFlipped] = createSignal<ReadonlySet<string>>(new Set());
  const [opened, setOpened] = createSignal<ReadonlySet<string>>(new Set());
  const [marked, setMarked] = createSignal("");
  const run = () => runningOf(props.config);
  const asks = () => props.part !== "log" && props.part !== "sql";
  createEffect(on([() => props.config.run, () => props.part], () => setMarked("")));

  const [live, { refetch }] = createRead(
    () => {
      const r = run();
      if (
        !asks() ||
        !alive(r) ||
        preparing()[props.config.run] ||
        !Object.keys(r?.ports ?? {}).length
      )
        return null;
      return `${props.part} ${r?.started_ms} ${props.config.run}`;
    },
    (key) => {
      const part = key.split(" ")[0] as LivePart;
      return readLive(props.config, part).then((groups) => ({ key, groups }));
    },
  );
  const [model] = createRead(
    () => (asks() ? props.config.root : null),
    (root) => readModel(root).catch((): Project[] => []),
  );
  const [files] = createRead(
    () => (props.part === "env" ? props.config.root : null),
    (root) =>
      call<{ files: ConfigValues[] }>("spring.values", { root }, 60_000).then(
        (r) => r.files,
        () => [],
      ),
  );
  // Another part, or another start: what was read before is not its answer.
  const now = () => {
    const l = live();
    return l && l.key === `${props.part} ${run()?.started_ms} ${props.config.run}`
      ? l.groups
      : null;
  };
  const rows = createMemo(() => rowsOf(now() ?? [], words().trim(), flipped(), opened()));
  const flip = (set: typeof setFlipped, id: string) =>
    set((s) => {
      const next = new Set(s);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const failed = () => (live.loading ? undefined : live.error);
  const held = () =>
    Object.values(sessions).some((s) => s.run === props.config.run && s.state === "stopped");

  const settingFile = (l: LiveLine) => {
    const all = [...(files() ?? [])].sort(
      (a, b) => Number(b.module === props.config.module) - Number(a.module === props.config.module),
    );
    return fileOf(l.origin, all);
  };
  const open = (l: LiveLine) => {
    if (l.origin) {
      const f = settingFile(l);
      return f
        ? goTo(props.config.root, f.path, l.origin.line)
        : notify({ kind: "info", text: `${l.origin.file} is not in this project.` });
    }
    // What a method makes is written there; its class is often a library's.
    const at = l.maker ? { type: l.maker } : l;
    if (!at.type) return;
    const made = l.maker
      ? (model() ?? []).flatMap((p) => p.beans).filter((b) => b.name === l.text)
      : [];
    if (made.length === 1 && made[0]) return openPlace(made[0].place);
    void openClass(props.config, model() ?? [], at).catch((e) =>
      notify({ kind: "error", text: message(e) }),
    );
  };
  /** Goes to another bean of the list. */
  const reveal = (name: string) => {
    const g = now()?.find((x) => x.lines.some((l) => l.text === name));
    const l = g?.lines.find((x) => x.text === name);
    if (!g || !l) return;
    setWords("");
    if (!rowsOf([g], "", flipped(), new Set())[0]?.open) flip(setFlipped, g.name);
    setMarked(l.id);
    const at = rows().findIndex((r) => r.id === l.id);
    if (at >= 0 && box) box.scrollTop = Math.max(0, at * ROW - box.clientHeight / 2);
  };
  let box: HTMLDivElement | undefined;

  const port = () => run()?.ports.http ?? Object.values(run()?.ports ?? {})[0] ?? 8080;
  const menu = (e: MouseEvent, l: LiveLine) => {
    e.preventDefault();
    const ask = l.ask;
    const items: MenuEntry[] = [
      ...(ask
        ? [
            {
              label: "Send a request…",
              run: () => askRun(props.config.run, ask.method, ask.path),
            },
          ]
        : []),
      ...(l.origin
        ? [{ label: "Go to the setting", run: () => open(l) }]
        : l.type
          ? [{ label: "Go to the code", run: () => open(l) }]
          : []),
      "-",
      ...(ask
        ? [
            {
              label: "Copy the address",
              run: () => void copyText(`http://localhost:${port()}${ask.path}`, "Address copied"),
            },
            {
              label: "Copy as curl",
              run: () =>
                void copyText(curlOf({ ...ask, kind: "server" }, port()), "Copied as curl"),
            },
          ]
        : [{ label: "Copy the name", run: () => void copyText(l.text, "Name copied") }]),
      ...(l.origin && l.meta && !l.hint
        ? [{ label: "Copy the value", run: () => void copyText(l.meta ?? "", "Value copied") }]
        : []),
      ...(l.type
        ? [{ label: "Copy the class", run: () => void copyText(l.type ?? "", "Class copied") }]
        : []),
    ];
    openContextMenu(e.clientX, e.clientY, items);
  };

  /** Again the way it runs now: under the debugger, if it is. */
  const again = (more: Record<string, string>) =>
    start(props.config, !!run()?.debug_port, false, more);
  const keepOpen = async (props_: Record<string, string>) => {
    try {
      const p = await profileOf(props.config);
      await saveProfile({ ...p, props: { ...p.props, ...props_ } });
      await again({});
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };
  const closed = () => {
    const e = failed();
    return e instanceof NotShown ? e : undefined;
  };

  return (
    <div class="spring" classList={{ "spring-live": true, "spring-bar": !asks() }}>
      <div class="hier-head spring-head">
        {props.lead}
        <Show when={props.log}>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: props.part === "log" }}
            aria-pressed={props.part === "log"}
            onClick={() => props.setPart("log")}
          >
            Log
          </button>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: props.part === "sql" }}
            aria-pressed={props.part === "sql"}
            onClick={() => props.setPart("sql")}
          >
            SQL
          </button>
        </Show>
        <For each={PARTS}>
          {([id, label]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: props.part === id }}
              aria-pressed={props.part === id}
              onClick={() => props.setPart(id)}
            >
              {label}
            </button>
          )}
        </For>
        <Show when={asks()}>
          <input
            class="input grow"
            value={words()}
            placeholder="Filter"
            aria-label="Filter what runs"
            onInput={(e) => setWords(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && words()) {
                e.stopPropagation();
                setWords("");
              }
            }}
          />
          <button
            type="button"
            class="icon-btn"
            title="Ask the application again"
            aria-label="Ask the application again"
            disabled={live.loading}
            onClick={() => void refetch()}
          >
            <Icon name="reload" size={14} />
          </button>
        </Show>
      </div>
      <Show when={asks()}>
        <Switch>
          <Match when={!alive(run()) || preparing()[props.config.run]}>
            <div class="view-empty">It does not run yet.</div>
          </Match>
          <Match when={!Object.keys(run()?.ports ?? {}).length}>
            <div class="view-empty">It is starting. This is here once it has a port.</div>
          </Match>
          <Match when={held() && !now()}>
            <div class="view-empty">
              It stands at a breakpoint and may not answer until it goes on.
            </div>
          </Match>
          <Match when={closed()}>
            {(e) => (
              <div class="view-empty box-none">
                <Show
                  when={e().has}
                  fallback={
                    <>
                      <p>
                        This application has no actuator, the part of Spring Boot that tells what is
                        inside. Add its starter to the build, then start the application again.
                      </p>
                      <button
                        type="button"
                        class="btn primary"
                        onClick={() => void addLibrary(null, "spring-boot-starter-actuator")}
                      >
                        Add the starter…
                      </button>
                    </>
                  }
                >
                  <p>
                    This application keeps this to itself. It can be started again with it open.
                    Nothing is written into the project. Who can reach its port can then read it
                    too; Spring still hides the values.
                  </p>
                  <button
                    type="button"
                    class="btn primary"
                    onClick={() => void again(shownWith(e().shows))}
                  >
                    Start again with this open
                  </button>
                  <button
                    type="button"
                    class="btn"
                    title="Kept in the run setting of this application"
                    onClick={() => void keepOpen(shownWith(e().shows))}
                  >
                    Always start it like this
                  </button>
                </Show>
              </div>
            )}
          </Match>
          <Match when={failed() && !now()}>
            <div class="view-empty">{message(failed())}</div>
          </Match>
          <Match when={rows().length}>
            <VirtualList
              items={rows()}
              rowHeight={ROW}
              class="grow"
              role="tree"
              label="What runs"
              ref={(el) => {
                box = el;
              }}
            >
              {(r) => (
                <Switch>
                  <Match when={r.head}>
                    <button
                      type="button"
                      role="treeitem"
                      aria-level={1}
                      aria-expanded={r.open}
                      class="row spring-group"
                      onClick={() => flip(setFlipped, r.head ?? "")}
                    >
                      <Icon name="chevron" size={12} class={r.open ? "" : "rot"} />
                      <span class="truncate">{r.head}</span>
                      <span class="meta num">{r.count}</span>
                    </button>
                  </Match>
                  <Match when={r.tie}>
                    {(t) => (
                      <button
                        type="button"
                        role="treeitem"
                        aria-level={3}
                        class="row spring-row spring-tie"
                        title={`Go to ${t().name} in this list`}
                        onClick={() => reveal(t().name)}
                      >
                        <span class="meta spring-tag">{t().word}</span>
                        <span class="truncate">{t().name}</span>
                      </button>
                    )}
                  </Match>
                  <Match when={r.line}>
                    {(l) => (
                      <div
                        class="row spring-row"
                        role="treeitem"
                        aria-level={2}
                        aria-expanded={r.open}
                        tabIndex={0}
                        classList={{ on: marked() === r.id, "spring-dim": l().dim }}
                        title={[l().text, l().meta, l().hint].filter(Boolean).join("\n")}
                        onClick={() => open(l())}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") open(l());
                          else if (
                            r.open !== undefined &&
                            e.key === (r.open ? "ArrowLeft" : "ArrowRight")
                          )
                            flip(setOpened, r.id);
                        }}
                        onContextMenu={(e) => menu(e, l())}
                      >
                        <Show when={props.part === "beans"}>
                          <button
                            type="button"
                            class="icon-btn spring-open"
                            tabIndex={-1}
                            disabled={r.open === undefined}
                            title="What it needs and who uses it"
                            aria-label={`What ${l().text} needs and who uses it`}
                            onClick={(e) => {
                              e.stopPropagation();
                              flip(setOpened, r.id);
                            }}
                          >
                            <Show when={r.open !== undefined}>
                              <Icon name="chevron" size={12} class={r.open ? "" : "rot"} />
                            </Show>
                          </button>
                        </Show>
                        <Show when={l().tag}>
                          <span class="spring-tag meta" classList={{ "todo-fix": l().bad }}>
                            {l().tag}
                          </span>
                        </Show>
                        <span
                          class="truncate"
                          classList={{ mono: props.part === "env" || props.part === "mappings" }}
                        >
                          {l().text}
                        </span>
                        <span
                          class="meta truncate grow"
                          classList={{ mono: props.part === "env" && !l().hint }}
                        >
                          {l().meta}
                        </span>
                        <span class="meta num spring-file">{l().note}</span>
                      </div>
                    )}
                  </Match>
                </Switch>
              )}
            </VirtualList>
          </Match>
          <Match when={live.loading || !now()}>
            <div class="view-empty">Asking the application…</div>
          </Match>
          <Match when={words().trim()}>
            <div class="view-empty">Nothing fits “{words().trim()}”.</div>
          </Match>
          <Match when={true}>
            <div class="view-empty">None here.</div>
          </Match>
        </Switch>
      </Show>
    </div>
  );
}
