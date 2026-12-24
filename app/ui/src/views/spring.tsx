/**
 * The Spring view: what the applications of a workspace offer and are made of,
 * by repository and module. It reads the sources when it is opened or asked
 * again; nothing runs behind it (ADR-0064).
 */
import { createEffect, createMemo, createSignal, For, Match, Show, Switch } from "solid-js";
import { openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { alive, configs, preparing, refreshRuns, runningOf, start } from "../core/running";
import { addLibrary } from "../editor/addLibrary";
import { copyText } from "../editor/fileActions";
import { type LivePart, NotShown, readLive, SHOWN } from "../editor/springLive";
import {
  type Bean,
  copyCurl,
  type Endpoint,
  KIND_WORD,
  openPlace,
  type Place,
  readModel,
  showElsewhere,
} from "../editor/springPlaces";
import { Icon, type IconName } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";
import type { ViewProps } from "./registry";
import { askEndpoint } from "./request";

type Tab = "endpoints" | "beans" | "settings" | "problems" | "live";
const TABS: [Tab, string][] = [
  ["endpoints", "Endpoints"],
  ["beans", "Beans"],
  ["settings", "Configuration"],
  ["problems", "Problems"],
  ["live", "Running"],
];
const PARTS: [LivePart, string][] = [
  ["beans", "Beans"],
  ["env", "Settings"],
  ["mappings", "Mappings"],
  ["health", "Health"],
];
const ROW = 28;

interface Found {
  path: string;
  problems: { line: number; col: number; message: string; severity: "error" | "warning" }[];
}
export interface Line {
  id: string;
  /** A group's title row. */
  head?: string;
  count?: number;
  open?: boolean;
  tag?: string;
  text?: string;
  meta?: string;
  note?: string;
  icon?: { name: IconName; tone: string };
  bad?: boolean;
  place?: Pick<Place, "root" | "path" | "line" | "col">;
  endpoint?: Endpoint;
}

/** Rows under their groups, closed groups without their rows; a filter opens them all. */
export function grouped(
  groups: { name: string; lines: Line[] }[],
  words: string,
  closed: ReadonlySet<string>,
): Line[] {
  const want = words.toLowerCase().split(/\s+/).filter(Boolean);
  return groups.flatMap(({ name, lines }) => {
    const found = want.length
      ? lines.filter((l) => {
          const all =
            `${l.tag ?? ""} ${l.text ?? ""} ${l.meta ?? ""} ${l.note ?? ""}`.toLowerCase();
          return want.every((w) => all.includes(w));
        })
      : lines;
    if (!found.length) return [];
    const open = want.length > 0 || !closed.has(name);
    const head: Line = { id: `head:${name}`, head: name, count: found.length, open };
    return open ? [head, ...found] : [head];
  });
}

/** Rows of a kind by repository, and by module where it has several. */
function byModule<T extends { module: string | null }>(
  projects: { dir: string; modules: string[]; list: T[] }[],
  line: (x: T) => Line,
) {
  return projects.flatMap((p) => {
    const by = new Map<string, Line[]>();
    for (const x of p.list) {
      const module = p.modules.length > 1 ? (x.module ?? "") : "";
      const name = [p.dir || p.modules[0], module].filter(Boolean).join(" › ");
      by.set(name, [...(by.get(name) ?? []), line(x)]);
    }
    return [...by].map(([name, lines]) => ({ name, lines }));
  });
}

const at = (p: Place) => `${p.path}:${p.line}:${p.col}`;
const file = (p: { path: string; line: number }) => `${p.path.split("/").pop()}:${p.line + 1}`;

const endpointLine = (e: Endpoint): Line => ({
  id: `e:${at(e.place)}:${e.method}:${e.path}`,
  tag: e.kind === "server" ? e.method : KIND_WORD[e.kind],
  text: e.kind === "server" ? e.path : `${e.kind === "schedule" ? "" : e.method} ${e.path}`.trim(),
  meta: e.handler,
  note: file(e.place),
  place: e.place,
  endpoint: e,
});
const beanLine = (b: Bean): Line => ({
  id: `b:${at(b.place)}:${b.name}`,
  tag: b.kind,
  text: b.name,
  meta: [
    b.type.toLowerCase() === b.name.toLowerCase() ? "" : b.type,
    b.profiles.length ? `only in ${b.profiles.join(", ")}` : b.conditional ? "on a condition" : "",
    b.uses ? `goes to ${b.uses} ${b.uses === 1 ? "place" : "places"}` : "",
  ]
    .filter(Boolean)
    .join("  ·  "),
  note: file(b.place),
  place: b.place,
});

export function SpringView(props: ViewProps) {
  const [tab, setTab] = createSignal<Tab>("endpoints");
  const [words, setWords] = createSignal("");
  const [closed, setClosed] = createSignal<ReadonlySet<string>>(new Set());
  const root = () => props.ws.root ?? null;
  const [model, { refetch }] = createRead(root, readModel);
  /** Every file is checked, so only once that is what one looks at. */
  const [checked, setChecked] = createSignal(false);
  createEffect(() => tab() === "problems" && setChecked(true));
  const [found, { refetch: check }] = createRead(
    () => (checked() ? root() : null),
    async (root) => (await call<{ files: Found[] }>("spring.problems", { root }, 180_000)).files,
  );
  // What a running one says of itself, asked only while it is looked at.
  const [part, setPart] = createSignal<LivePart>("beans");
  const [app, setApp] = createSignal("");
  createEffect(() => tab() === "live" && void refreshRuns().catch(() => undefined));
  const booted = () =>
    configs().filter((c) => c.kind === "spring_boot" && alive(runningOf(c)) && !preparing()[c.run]);
  const asked = () => booted().find((c) => c.run === app()) ?? booted()[0];
  const [live, { refetch: askAgain }] = createRead(
    () => {
      const c = tab() === "live" ? asked() : undefined;
      return c && runningOf(c)?.ports.http ? `${part()} ${runningOf(c)?.pid} ${c.run}` : null;
    },
    (key) => {
      const [what, , ...run] = key.split(" ");
      return readLive(run.join(" "), what as LivePart).then((groups) => ({ what, groups }));
    },
  );
  const again = () =>
    void (tab() === "live"
      ? Promise.all([refreshRuns(), askAgain()])
      : Promise.all([refetch(), checked() ? check() : null]));
  /** The code of a class that is live, when this workspace has it. */
  const codeOf = (type: string | undefined): Line["place"] => {
    const name = type?.split(".").pop()?.toLowerCase();
    if (!name) return undefined;
    const all = model() ?? [];
    return (
      all.flatMap((p) => p.beans).find((b) => b.type.split(".").pop()?.toLowerCase() === name)
        ?.place ??
      all
        .flatMap((p) => p.endpoints)
        .find((e) => e.handler.split(/[.#]/)[0]?.toLowerCase() === name)?.place
    );
  };

  const groups = createMemo(() => {
    const all = model() ?? [];
    const here = root() ?? "";
    switch (tab()) {
      case "endpoints":
        return byModule(
          all.map((p) => ({ ...p, list: p.endpoints })),
          endpointLine,
        );
      case "beans":
        return byModule(
          all.map((p) => ({ ...p, list: p.beans })),
          beanLine,
        );
      case "settings":
        return byModule(
          all.map((p) => ({ ...p, list: p.configs })),
          (c): Line => ({
            id: `c:${c.path}`,
            tag: c.profiles.length ? "profile" : "always",
            text: c.path.split("/").pop(),
            meta: c.profiles.join(", "),
            note: `${c.keys} ${c.keys === 1 ? "setting" : "settings"}`,
            place: { root: here, path: c.path, line: 0, col: 0 },
          }),
        );
      case "live":
        return live()?.what === part()
          ? (live()?.groups ?? []).map((g) => ({
              name: g.name,
              // What has its code here comes first.
              lines: g.lines
                .map((l): Line => ({ ...l, place: codeOf(l.type) }))
                .sort((a, b) => Number(!a.place) - Number(!b.place)),
            }))
          : [];
      default:
        return (found() ?? []).map((f) => ({
          name: f.path,
          lines: f.problems.map(
            (p, i): Line => ({
              id: `p:${f.path}:${i}`,
              icon: {
                name: p.severity === "error" ? "error" : "warning",
                tone: p.severity === "error" ? "s-danger" : "s-warn",
              },
              text: p.message.replace(/`/g, ""),
              note: `${p.line + 1}:${p.col + 1}`,
              place: { root: here, path: f.path, line: p.line, col: p.col },
            }),
          ),
        }));
    }
  });
  const lines = createMemo(() => grouped(groups(), words().trim(), closed()));
  const flip = (name: string) => {
    const next = new Set(closed());
    if (!next.delete(name)) next.add(name);
    setClosed(next);
  };
  const unread = () =>
    (model() ?? []).filter((p) => !p.libraries).map((p) => p.dir || "this build");
  const reading = () =>
    tab() === "live" ? live.loading : model.loading || (tab() === "problems" && found.loading);
  const failed = () =>
    tab() === "live" ? live.error : (model.error ?? (tab() === "problems" ? found.error : null));

  const menu = (e: MouseEvent, l: Line) => {
    e.preventDefault();
    const { place, endpoint } = l;
    if (!place) return;
    const point = { x: e.clientX, y: e.clientY };
    const http = endpoint && ["server", "client", "call"].includes(endpoint.kind);
    const meets = endpoint && !["schedule", "event"].includes(endpoint.kind);
    openContextMenu(point.x, point.y, [
      { label: "Go to the code", run: () => openPlace(place) },
      ...(meets
        ? [
            {
              label:
                endpoint.kind === "server"
                  ? "Find callers in your repositories"
                  : "Find the other side in your repositories",
              run: () => void showElsewhere(endpoint, [], point),
            },
          ]
        : []),
      "-",
      ...(http && endpoint
        ? [
            ...(endpoint.kind === "server"
              ? [
                  {
                    label: "Send a request…",
                    run: () =>
                      void askEndpoint(
                        endpoint,
                        `${endpoint.place.root}/${endpoint.place.path}`,
                        endpoint.port,
                      ),
                  },
                ]
              : []),
            { label: "Copy as curl", run: () => void copyCurl(endpoint, endpoint.port) },
            { label: "Copy path", run: () => void copyText(endpoint.path, "Path copied") },
          ]
        : l.text
          ? [{ label: "Copy name", run: () => void copyText(l.text ?? "", "Name copied") }]
          : []),
    ]);
  };

  return (
    <div class="spring">
      <div class="hier-head spring-head">
        <For each={TABS}>
          {([id, label]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: tab() === id }}
              aria-pressed={tab() === id}
              onClick={() => setTab(id)}
            >
              {label}
            </button>
          )}
        </For>
        <input
          class="input grow"
          value={words()}
          placeholder="Filter"
          aria-label="Filter"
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
          title="Read again"
          aria-label="Read again"
          disabled={reading()}
          onClick={again}
        >
          <Icon name="reload" size={14} />
        </button>
      </div>
      <Show when={tab() === "live" && asked()}>
        <div class="hier-head">
          <Show when={booted().length > 1}>
            <select
              class="input"
              aria-label="Application"
              value={asked()?.run}
              onChange={(e) => setApp(e.currentTarget.value)}
            >
              <For each={booted()}>{(c) => <option value={c.run}>{c.name}</option>}</For>
            </select>
          </Show>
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
          <span class="meta truncate">{asked()?.name}</span>
        </div>
      </Show>
      <Show when={unread().length && (tab() === "problems" || tab() === "settings")}>
        <p class="spring-note meta">
          The libraries of {unread().join(", ")} are not read yet, so settings are not checked
          against them. Load the build's changes once.
        </p>
      </Show>
      <Switch>
        <Match when={tab() === "live" && !asked()}>
          <div class="view-empty">
            No Spring Boot application runs. Start one with Run in the top bar.
          </div>
        </Match>
        <Match when={tab() === "live" && live.error instanceof NotShown}>
          <div class="view-empty box-none">
            <p>{live.error.message}</p>
            <p>
              It needs the starter “actuator” in its build. When it has it, start it again with this
              open: only for that start, nothing is written into the project, and Spring hides the
              values of settings unless the project says otherwise.
            </p>
            <button
              type="button"
              class="btn primary"
              onClick={() => {
                const c = asked();
                if (c) void start(c, false, false, SHOWN);
              }}
            >
              Start again with this open
            </button>
            <button
              type="button"
              class="btn"
              onClick={() => void addLibrary(null, "spring-boot-starter-actuator")}
            >
              Add the starter…
            </button>
          </div>
        </Match>
        <Match when={failed()}>
          <div class="view-empty">
            {String((failed() as Error | undefined)?.message ?? failed())}
          </div>
        </Match>
        <Match when={lines().length}>
          <VirtualList items={lines()} rowHeight={ROW} class="grow" role="tree" label="Spring">
            {(l) =>
              l.head !== undefined ? (
                <button
                  type="button"
                  role="treeitem"
                  aria-level={1}
                  aria-expanded={l.open}
                  class="row spring-group"
                  onClick={() => flip(l.head ?? "")}
                >
                  <Icon name="chevron" size={12} class={l.open ? "" : "rot"} />
                  <span class="truncate">{l.head}</span>
                  <span class="meta num">{l.count}</span>
                </button>
              ) : (
                <button
                  type="button"
                  role="treeitem"
                  aria-level={2}
                  class="row spring-row"
                  title={[l.text, l.meta].filter(Boolean).join("\n")}
                  onClick={() => l.place && openPlace(l.place)}
                  onContextMenu={(e) => menu(e, l)}
                >
                  <Show when={l.icon}>
                    {(i) => (
                      <span class={`prob-kind ${i().tone}`}>
                        <Icon name={i().name} size={13} />
                      </span>
                    )}
                  </Show>
                  <Show when={l.tag}>
                    <span class="spring-tag meta" classList={{ "todo-fix": l.bad }}>
                      {l.tag}
                    </span>
                  </Show>
                  <span class="truncate" classList={{ mono: !!l.endpoint }}>
                    {l.text}
                  </span>
                  <span class="meta truncate grow">{l.meta}</span>
                  <span class="meta mono num spring-file">{l.note}</span>
                </button>
              )
            }
          </VirtualList>
        </Match>
        <Match when={reading()}>
          <div class="view-empty">Reading…</div>
        </Match>
        <Match when={words().trim()}>
          <div class="view-empty">Nothing fits “{words().trim()}”.</div>
        </Match>
        <Match when={model() && !model()?.length}>
          <div class="view-empty">No Spring application is in this workspace.</div>
        </Match>
        <Match when={true}>
          <div class="view-empty">None here.</div>
        </Match>
      </Switch>
    </div>
  );
}
