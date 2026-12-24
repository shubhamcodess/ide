/**
 * The Containers window: what the engine of this computer runs and keeps. It
 * looks when it is opened, asked, and after what is done here; a log is read
 * while it is on screen. What a shell does better (a build with its progress, a
 * push with the person's own sign-in, a prompt inside a container) is typed
 * into a terminal where it can be seen.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { askConfirm } from "../core/confirm";
import { openView, uid } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { message } from "../core/running";
import { bytes } from "../core/units";
import { copyText, dockerBuild } from "../editor/fileActions";
import { withWork } from "../editor/state";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";
import type { ViewProps } from "./registry";

type Tab = "containers" | "images" | "volumes" | "networks";
const TABS: [Tab, string][] = [
  ["containers", "Containers"],
  ["images", "Images"],
  ["volumes", "Volumes"],
  ["networks", "Networks"],
];
interface Container {
  id: string;
  container: string;
  project?: string | null;
  image: string;
  state: string;
  status: string;
  ports: { container: string; host_port?: number | null }[];
}
interface Image {
  id: string;
  short: string;
  tags: string[];
  size_bytes: number;
  used_by?: string[] | null;
}
interface Kept {
  name: string;
  driver: string;
  project?: string | null;
  built_in?: boolean;
  used_by?: string[] | null;
}
interface Stock {
  images: Image[];
  volumes: Kept[];
  networks: Kept[];
  build_cache_bytes?: number | null;
}
interface Engine {
  engine: { host: string; kind: string; source?: string };
  memory_bytes?: number;
}
interface Row {
  id: string;
  name: string;
  meta: string;
  note: string;
  live?: boolean;
  container?: Container;
  image?: Image;
  kept?: Kept;
}

const usedBy = (u?: string[] | null) => (u?.length ? `used by ${u.join(", ")}` : "not used");
const ports = (c: Container) =>
  [...new Set(c.ports.filter((p) => p.host_port).map((p) => p.host_port))].join(", ");
// biome-ignore lint/suspicious/noControlCharactersInRegex: colours a program writes start with one
const COLOURS = /\u001b\[[0-9;?]*[A-Za-z]/g;
const word = (s: string) => (/^[\w@%+=:,./-]+$/.test(s) ? s : `"${s.replace(/["\\$`]/g, "\\$&")}"`);

export function Containers(props: ViewProps) {
  const [tab, setTab] = createSignal<Tab>("containers");
  const [words, setWords] = createSignal("");
  const [at, setAt] = createSignal("");
  const [busy, setBusy] = createSignal<ReadonlySet<string>>(new Set());

  const [engine, { refetch: look }] = createRead(
    () => "engine",
    () => call<Engine>("containers.engine.info", {}, 20_000),
  );
  const up = () => (engine() && !engine.error ? "up" : null);
  const [list, { refetch: readList }] = createRead(up, async () =>
    (
      await call<{ containers: Container[] }>("containers.list", { everything: true })
    ).containers.sort(
      (a, b) =>
        Number(b.state === "running") - Number(a.state === "running") ||
        (a.project ?? "").localeCompare(b.project ?? "") ||
        a.container.localeCompare(b.container),
    ),
  );
  const [stock, { refetch: readStock }] = createRead(
    () => (up() && tab() !== "containers" ? "stock" : null),
    () => call<Stock>("containers.stock", {}, 60_000),
  );
  const again = async () => {
    if (engine.error || !engine()) await look();
    await Promise.all([readList(), stock() ? readStock() : null]);
  };

  const rows = createMemo<Row[]>(() => {
    const want = words().trim().toLowerCase();
    const all: Row[] =
      tab() === "containers"
        ? (list() ?? []).map((c) => ({
            id: c.container,
            name: c.container,
            meta: [c.project, c.image].filter(Boolean).join("  ·  "),
            note: [ports(c) ? `port ${ports(c)}` : "", c.status].filter(Boolean).join(", "),
            live: c.state === "running",
            container: c,
          }))
        : tab() === "images"
          ? (stock()?.images ?? []).map((i) => ({
              id: i.id,
              name: i.tags.join(", ") || `no name (${i.short})`,
              meta: usedBy(i.used_by),
              note: bytes(i.size_bytes),
              image: i,
            }))
          : (stock()?.[tab() as "volumes" | "networks"] ?? []).map((k) => ({
              id: k.name,
              name: k.name,
              meta: k.built_in ? "of the engine" : usedBy(k.used_by),
              note: k.project ?? k.driver,
              kept: k,
            }));
    return want ? all.filter((r) => `${r.name} ${r.meta}`.toLowerCase().includes(want)) : all;
  });
  const chosen = createMemo(() => rows().find((r) => r.id === at())?.container);

  /** The command line tool, told which engine is meant. */
  const cli = () => {
    const e = engine()?.engine;
    if (e?.kind === "podman") return "podman";
    return e ? `docker -H ${word(e.host)}` : "docker";
  };
  const inShell = (title: string, run: string) =>
    openView("terminal", { where: "bottom", props: { title, key: uid(), run } });

  const act = async (id: string, command: string, params: object, said = "") => {
    setBusy(new Set([...busy(), id]));
    try {
      await call(command, params, 120_000);
      if (said) notify({ kind: "success", text: said });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    } finally {
      const next = new Set(busy());
      next.delete(id);
      setBusy(next);
      await again();
    }
  };
  const start = (c: Container) =>
    act(c.container, "containers.restart", { container: c.container });
  const stop = (c: Container) => act(c.container, "containers.stop", { container: c.container });
  const remove = async (r: Row) => {
    const [command, params, body] = r.container
      ? [
          "containers.remove",
          { container: r.container.container },
          r.live
            ? "It runs, and is stopped first. What it wrote outside its volumes is lost."
            : "What it wrote outside its volumes is lost.",
        ]
      : r.image
        ? [
            "containers.image.remove",
            {
              image: r.image.tags.length === 1 ? r.image.tags[0] : r.image.id,
              force: r.image.tags.length > 1,
            },
            `${bytes(r.image.size_bytes)}, less what other images share. It can be pulled or built again.`,
          ]
        : tab() === "volumes"
          ? ["containers.volume.remove", { name: r.name }, "Its data is deleted for good."]
          : ["containers.network.remove", { name: r.name }, "Containers can no longer use it."];
    if (await askConfirm({ title: `Remove ${r.name}?`, body: body as string, action: "Remove" }))
      await act(r.id, command as string, params as object, `${r.name} is removed.`);
  };

  /** Everything nothing uses, one tick each: what goes is seen before it goes. */
  const cleanUp = async () => {
    const s = await call<Stock>("containers.stock", {}, 60_000).catch((e) => {
      notify({ kind: "error", text: message(e) });
      return null;
    });
    if (!s) return;
    const stopped = (list() ?? []).filter((c) => ["exited", "created", "dead"].includes(c.state));
    const unused = s.images.filter((i) => !i.used_by?.length);
    const unnamed = unused.filter((i) => !i.tags.length);
    const size = (l: Image[]) => bytes(l.reduce((n, i) => n + i.size_bytes, 0));
    const go = (what: string, names: string[], each: (n: string) => [string, object]) => ({
      label: what,
      description: names.slice(0, 6).join(", ") + (names.length > 6 ? ", …" : ""),
      run: async () => {
        if (
          !(await askConfirm({
            title: `${what}?`,
            body: names.join(", ").slice(0, 400),
            action: "Remove",
          }))
        )
          return;
        const failed: string[] = [];
        for (const n of names) {
          const [command, params] = each(n);
          await call(command, params, 120_000).catch((e) => failed.push(message(e)));
        }
        notify(
          failed.length
            ? {
                kind: "error",
                text: `${failed.length} of ${names.length} were kept: ${failed[0]}`,
              }
            : { kind: "success", text: `${names.length} removed.` },
        );
        await again();
      },
    });
    const items = [
      stopped.length &&
        go(
          `${stopped.length} stopped containers`,
          stopped.map((c) => c.container),
          (n) => ["containers.remove", { container: n }],
        ),
      unnamed.length &&
        go(
          `${unnamed.length} images without a name, up to ${size(unnamed)}`,
          unnamed.map((i) => i.id),
          (n) => ["containers.image.remove", { image: n }],
        ),
      unused.length &&
        go(
          `${unused.length} images no container uses, up to ${size(unused)}`,
          unused.map((i) => i.tags[0] ?? i.id),
          (n) => ["containers.image.remove", { image: n }],
        ),
      s.build_cache_bytes &&
        go(`The build cache, ${bytes(s.build_cache_bytes)}`, ["the build cache"], () => [
          "containers.cache.clear",
          {},
        ]),
    ].filter((x) => !!x);
    if (!items.length) return notify({ kind: "info", text: "There is nothing to clean up." });
    openPicker({
      title: "Clean up (volumes are never touched here)",
      placeholder: "What to remove",
      items: () => items.map((i, n) => ({ id: String(n), ...i, run: () => void i.run() })),
    });
  };

  const pull = () =>
    openPicker({
      title: "Pull an image",
      placeholder: "Like postgres:17-alpine",
      asTyped: true,
      items: (q) =>
        q.trim()
          ? [
              {
                id: "pull",
                label: `Pull ${q.trim()}`,
                run: async () => {
                  try {
                    const done = await withWork(
                      `Pulling ${q.trim()}`,
                      call("containers.pull", { image: q.trim() }, 1_800_000),
                    );
                    if (done) notify({ kind: "success", text: `${q.trim()} is here.` });
                  } catch (e) {
                    notify({ kind: "error", text: message(e) });
                  }
                  await again();
                },
              },
            ]
          : [],
    });
  /** Files of the workspace by name; one is used at once. */
  const pickFile = async (
    names: string[],
    none: string,
    use: (f: { root: string; path: string }) => void,
  ) => {
    const found = await Promise.all(
      names.map((n) =>
        call<{ files: { root: string; path: string }[] }>("search.files", {
          query: n,
          limit: 60,
          roots: props.ws.root ? [props.ws.root] : undefined,
        }).then((r) => r.files.filter((f) => f.path.split("/").pop()?.toLowerCase().includes(n))),
      ),
    ).catch(() => []);
    const files = [...new Map(found.flat().map((f) => [`${f.root}/${f.path}`, f])).values()];
    const only = files[0];
    if (!only) return notify({ kind: "info", text: none });
    if (files.length === 1) return use(only);
    openPicker({
      title: "Which file",
      placeholder: "File",
      items: () =>
        files.map((f) => ({ id: `${f.root}/${f.path}`, label: f.path, run: () => use(f) })),
    });
  };
  const build = () =>
    pickFile(["dockerfile", "containerfile"], "No Dockerfile is in this workspace.", dockerBuild);
  const compose = () =>
    pickFile(["compose"], "No compose file is in this workspace.", (f) => {
      const file = `${f.root}/${f.path}`;
      openPicker({
        title: f.path,
        placeholder: "What to do",
        items: () => [
          {
            id: "up",
            label: "Start its services",
            run: async () => {
              try {
                const r = await withWork(
                  `Starting ${f.path}`,
                  call<{ project: string; ignored: string[] }>(
                    "containers.compose.up",
                    { file },
                    1_800_000,
                  ),
                );
                if (r)
                  notify({
                    kind: "success",
                    text: `${r.project} runs.${r.ignored?.length ? ` Not used: ${r.ignored.join(", ")}.` : ""}`,
                  });
              } catch (e) {
                notify({ kind: "error", text: message(e) });
              }
              await again();
            },
          },
          {
            id: "down",
            label: "Stop and remove its containers",
            description: "its volumes stay",
            run: () => void act(file, "containers.compose.down", { file }),
          },
        ],
      });
    });

  const menu = (e: MouseEvent, r: Row) => {
    e.preventDefault();
    const c = r.container;
    const i = r.image;
    const items: MenuEntry[] = c
      ? [
          { label: r.live ? "Restart" : "Start", run: () => void start(c) },
          { label: "Stop", disabled: !r.live, run: () => void stop(c) },
          {
            label: "Open a shell inside",
            disabled: !r.live,
            run: () => inShell(c.container, `${cli()} exec -it ${word(c.container)} sh`),
          },
          "-",
          { label: "Copy name", run: () => void copyText(c.container, "Name copied") },
        ]
      : i
        ? [
            {
              label: "Give it another name…",
              run: () =>
                openPicker({
                  title: "Another name",
                  placeholder: "Like registry.example.com/shop:1.2",
                  asTyped: true,
                  items: (q) =>
                    q.trim()
                      ? [
                          {
                            id: "tag",
                            label: q.trim(),
                            run: () =>
                              void act(i.id, "containers.image.tag", {
                                image: i.id,
                                tag: q.trim(),
                              }),
                          },
                        ]
                      : [],
                }),
            },
            ...i.tags.map((t) => ({
              label: `Push ${t}…`,
              run: async () => {
                if (
                  await askConfirm({
                    title: `Push ${t}?`,
                    body: "It is sent to its registry with the sign-in of your command line.",
                    action: "Push",
                  })
                )
                  inShell("Push", `${cli()} push ${word(t)}`);
              },
            })),
            "-" as const,
            { label: "Copy name", run: () => void copyText(i.tags[0] ?? i.id, "Name copied") },
          ]
        : [{ label: "Copy name", run: () => void copyText(r.name, "Name copied") }];
    openContextMenu(e.clientX, e.clientY, [
      ...items,
      "-",
      { label: "Remove…", disabled: !!r.kept?.built_in, run: () => void remove(r) },
    ]);
  };

  return (
    <div class="tests-view">
      <div class="hier-head">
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
        />
        <Show when={up()}>
          <button type="button" class="find-toggle" onClick={pull}>
            Pull…
          </button>
          <button type="button" class="find-toggle" onClick={() => void build()}>
            Build…
          </button>
          <button type="button" class="find-toggle" onClick={() => void compose()}>
            Compose…
          </button>
          <button type="button" class="find-toggle" onClick={() => void cleanUp()}>
            Clean up…
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="Look again"
          aria-label="Look again"
          onClick={() => void again()}
        >
          <Icon name="reload" size={14} />
        </button>
      </div>
      <Switch>
        <Match when={engine.error}>
          <NoEngine why={message(engine.error)} ready={() => void again()} />
        </Match>
        <Match when={!up() || (tab() === "containers" ? !list() : !stock())}>
          <div class="view-empty">{message(list.error ?? stock.error ?? "") || "Looking…"}</div>
        </Match>
        <Match when={true}>
          <div class="tests-body">
            <Show
              when={rows().length}
              fallback={<div class="view-empty">{words() ? "Nothing fits." : "None here."}</div>}
            >
              <VirtualList
                items={rows()}
                rowHeight={28}
                class={chosen() ? "tests-list" : "grow"}
                role="listbox"
                label="Containers"
              >
                {(r) => (
                  <div
                    role="option"
                    tabIndex={0}
                    aria-selected={r.id === at()}
                    class="row box-row"
                    classList={{ on: r.id === at() }}
                    onClick={() => setAt(at() === r.id ? "" : r.id)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") setAt(r.id);
                      if (e.key === "Delete" || e.key === "Backspace") void remove(r);
                    }}
                    onContextMenu={(e) => menu(e, r)}
                  >
                    <Show when={r.container}>
                      <span class="run-dot" classList={{ live: r.live, wait: busy().has(r.id) }} />
                    </Show>
                    <span class="truncate box-name" title={r.name}>
                      {r.name}
                    </span>
                    <span class="meta truncate grow">{r.meta}</span>
                    <span class="meta num">{r.note}</span>
                    <Show when={r.container}>
                      {(c) => (
                        <button
                          type="button"
                          class={`icon-btn ${r.live ? "run-stop" : "run-go"}`}
                          title={r.live ? "Stop" : "Start"}
                          aria-label={r.live ? "Stop" : "Start"}
                          disabled={busy().has(r.id)}
                          onClick={(e) => {
                            e.stopPropagation();
                            void (r.live ? stop(c()) : start(c()));
                          }}
                        >
                          <Icon name={r.live ? "stop" : "play"} size={13} />
                        </button>
                      )}
                    </Show>
                  </div>
                )}
              </VirtualList>
            </Show>
            <Show when={chosen()} keyed>
              {(c) => <Inside of={c} />}
            </Show>
          </div>
        </Match>
      </Switch>
    </div>
  );
}

interface About {
  image: string;
  state: string;
  exit_code: number;
  started_at: string;
  restart_count: number;
  env: { name: string; value: string }[];
  mounts: { Type: string; Name?: string; Source: string; Destination: string }[];
  networks?: string[];
}

/** One container: its log as it comes, and what it was started with. */
function Inside(props: { of: Container }) {
  const [side, setSide] = createSignal<"log" | "about">("log");
  const [lines, setLines] = createSignal<string[]>([]);
  const [follow, setFollow] = createSignal(true);
  let box: HTMLDivElement | undefined;
  const [about] = createRead(
    () => (side() === "about" ? props.of.container : null),
    (container) => call<About>("containers.inspect", { container }),
  );
  createEffect(
    on(side, (s) => {
      if (s !== "log") return;
      let wait = 0;
      let gone = false;
      const read = async () => {
        const r = await call<{ lines: { line: string }[] }>("containers.logs", {
          container: props.of.container,
          tail: 2000,
        }).catch((e) => ({ lines: [{ line: message(e) }] }));
        if (gone) return;
        const next = r.lines.map((l) => l.line.replace(COLOURS, ""));
        const now = lines();
        // The whole tail comes each time: drawn only when it says something new.
        if (next.length !== now.length || next.at(-1) !== now.at(-1)) setLines(next);
        if (props.of.state === "running") wait = window.setTimeout(read, 1500);
      };
      void read();
      onCleanup(() => {
        gone = true;
        clearTimeout(wait);
      });
    }),
  );
  createEffect(() => {
    lines();
    if (follow()) queueMicrotask(() => box?.scrollTo(0, box.scrollHeight));
  });
  const facts = (a: About): [string, string][] => [
    ["Image", a.image],
    ["State", a.state === "exited" ? `ended with code ${a.exit_code}` : a.state],
    ["Started", new Date(a.started_at).toLocaleString()],
    ...(a.restart_count ? [["Restarts", String(a.restart_count)] as [string, string]] : []),
    ...(a.networks?.length ? [["Networks", a.networks.join(", ")] as [string, string]] : []),
    ...a.mounts.map(
      (m) =>
        [
          m.Type === "volume" ? "Volume" : "Folder",
          `${m.Name ?? m.Source} at ${m.Destination}`,
        ] as [string, string],
    ),
    ...a.env.map((e) => [e.name, e.value] as [string, string]),
  ];
  return (
    <div class="run-main">
      <div class="hier-head">
        <button
          type="button"
          class="find-toggle"
          classList={{ on: side() === "log" }}
          onClick={() => setSide("log")}
        >
          Log
        </button>
        <button
          type="button"
          class="find-toggle"
          classList={{ on: side() === "about" }}
          onClick={() => setSide("about")}
        >
          Details
        </button>
        <span class="meta truncate grow">{props.of.status}</span>
        <Show when={side() === "log"}>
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
            onClick={() => void copyText(lines().join("\n"), "Log copied")}
          >
            Copy
          </button>
        </Show>
      </div>
      <Show
        when={side() === "log"}
        fallback={
          <dl class="facts selectable">
            <For each={about() ? facts(about() as About) : []}>
              {([k, v]) => (
                <>
                  <dt class="meta">{k}</dt>
                  <dd class="mono">{v}</dd>
                </>
              )}
            </For>
          </dl>
        }
      >
        <VirtualList
          items={lines()}
          rowHeight={18}
          class="run-out grow selectable"
          label="Log"
          ref={(el) => {
            box = el;
            el.addEventListener("wheel", (e) => e.deltaY < 0 && setFollow(false), {
              passive: true,
            });
          }}
        >
          {(l) => <div class="run-line mono">{l || "\u00a0"}</div>}
        </VirtualList>
      </Show>
    </div>
  );
}

/** No engine answers: what is installed is started, or how to get one. */
function NoEngine(props: { why: string; ready: () => void }) {
  const [help] = createRead(
    () => "setup",
    () =>
      call<{ installed: Record<string, string | null>; steps: string[] }>(
        "containers.engine.setup",
        {},
      ),
  );
  const [starting, setStarting] = createSignal(false);
  const start = async () => {
    setStarting(true);
    try {
      await call("containers.engine.start", {}, 300_000);
      props.ready();
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    } finally {
      setStarting(false);
    }
  };
  return (
    <div class="view-empty box-none">
      <p>No container engine answers on this computer.</p>
      <Show when={Object.values(help()?.installed ?? {}).some(Boolean)}>
        <button
          type="button"
          class="btn primary"
          disabled={starting()}
          onClick={() => void start()}
        >
          {starting() ? "Starting…" : "Start the engine"}
        </button>
      </Show>
      <ul>
        <For each={help()?.steps}>{(s) => <li>{s.replace(/`/g, "")}</li>}</For>
      </ul>
      <p class="meta">{props.why}</p>
    </div>
  );
}
