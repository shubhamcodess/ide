/**
 * The Containers window: what the engine of this computer runs and keeps, by
 * the compose file it belongs to. While it is on screen it looks again by
 * itself; hidden, it asks nothing. What a shell does better (a build with its
 * progress, a push with the person's own sign-in, a prompt inside a container)
 * is typed into a terminal where it can be seen.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import {
  type Container,
  type Door,
  debugPort,
  doors,
  type Group,
  grouped,
  lives,
  running,
  sayState,
  type Use,
} from "../core/boxes";
import { askConfirm } from "../core/confirm";
import { openView, uid } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { openPicker } from "../core/palette";
import { createRead, settle } from "../core/read";
import { call } from "../core/rpc";
import { message, repoHere } from "../core/running";
import { bytes } from "../core/units";
import { compose as composeInShell, copyText, dockerBuild } from "../editor/fileActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { withWork } from "../editor/state";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";
import { CleanUp, type Stock } from "./containerClean";
import { type About, AboutImage, Doors, Facts, Inside } from "./containerSide";
import type { ViewProps } from "./registry";

type Tab = "containers" | "images" | "volumes" | "networks";
const TABS: [Tab, string][] = [
  ["containers", "Containers"],
  ["images", "Images"],
  ["volumes", "Volumes"],
  ["networks", "Networks"],
];
interface Engine {
  engine: { host: string; kind: string; version?: string; source?: string; local?: boolean };
  memory_bytes?: number;
  cpus?: number;
}
type Row =
  | { id: string; group: Group }
  | { id: string; box: Container; under: boolean }
  | { id: string; image: Stock["images"][number] }
  | { id: string; kept: Stock["volumes"][number] };

/** How often it looks while it is on screen. */
const LOOK_MS = 3000;
const USE_MS = 5000;
const OTHERS = "Others";

const usedBy = (u?: string[] | null) => (u?.length ? `used by ${u.join(", ")}` : "not used");
const word = (s: string) => (/^[\w@%+=:,./-]+$/.test(s) ? s : `"${s.replace(/["\\$`]/g, "\\$&")}"`);
const nameOf = (c: Container) => c.service || c.container;
const imageOf = (i: Stock["images"][number]) => i.tags[0] ?? i.id;

export function Containers(props: ViewProps) {
  const [tab, setTab] = createSignal<Tab>("containers");
  const [words, setWords] = createSignal("");
  const [at, setAt] = createSignal("");
  const [busy, setBusy] = createSignal<ReadonlySet<string>>(new Set());
  const [closed, setClosed] = createSignal<ReadonlySet<string>>(new Set());
  const [cleaning, setCleaning] = createSignal(false);
  const [use, setUse] = createSignal<Record<string, Use>>({});
  let view: HTMLDivElement | undefined;

  const [engine, { refetch: look }] = createRead(
    () => "engine",
    () => call<Engine>("containers.engine.info", {}, 20_000),
  );
  const up = () => (engine() && !engine.error ? "up" : null);
  const [list, { refetch: readList }] = createRead(up, async () => {
    const r = await call<{ containers: Container[] }>("containers.list", { everything: true });
    return r.containers;
  });
  const [stock, { refetch: readStock }] = createRead(
    () => (up() && (tab() !== "containers" || cleaning()) ? "stock" : null),
    () => call<Stock>("containers.stock", {}, 60_000),
  );
  const again = async () => {
    if (engine.error || !engine()) await look();
    await Promise.all([readList(), stock() ? readStock() : null]);
  };

  onMount(() => {
    let gone = false;
    let waits = 0;
    let used = 0;
    const seen = () => !!view?.offsetParent && document.visibilityState === "visible";
    const turn = async () => {
      // Started meanwhile, it is found without being asked for.
      if (seen() && engine.error) await look();
      if (seen() && up()) {
        await readList().catch(() => undefined);
        // The engine went away: say so instead of showing what was.
        if (list.error) await look().catch(() => undefined);
        const live = (list() ?? []).filter(running).map((c) => c.container);
        if (tab() === "containers" && live.length && Date.now() - used > USE_MS) {
          used = Date.now();
          // It takes the engine a second or two: nothing waits for it.
          void call<{ stats: Use[] }>("containers.stats", { containers: live }, 30_000)
            .then((r) => setUse(Object.fromEntries(r.stats.map((s) => [s.container, s]))))
            .catch(() => undefined);
        }
      }
      if (!gone) waits = window.setTimeout(turn, up() || engine.error ? LOOK_MS : 300);
    };
    waits = window.setTimeout(turn, 0);
    onCleanup(() => {
      gone = true;
      clearTimeout(waits);
    });
  });

  const groups = createMemo<Group[]>((was) => settle(was, grouped(list() ?? [])));
  const gid = (g: Group) => `project ${g.name}\n${g.file ?? ""}`;
  const rows = createMemo<Row[]>((was) => {
    const want = words().trim().toLowerCase();
    const fits = (...of: (string | null | undefined)[]) =>
      !want || of.some((t) => t?.toLowerCase().includes(want));
    const all: Row[] = [];
    if (tab() === "containers") {
      for (const group of groups()) {
        const of = group.of.filter((c) => fits(c.container, c.service, c.image, group.name));
        if (!of.length) continue;
        const id = gid(group);
        const named = groups().length > 1 || !!group.name;
        if (named) all.push({ id, group });
        if (want || !named || !closed().has(id))
          for (const box of of) all.push({ id: box.id, box, under: named });
      }
    } else if (tab() === "images") {
      for (const image of stock()?.images ?? [])
        if (fits(...image.tags, image.short)) all.push({ id: image.id, image });
    } else
      for (const kept of stock()?.[tab() as "volumes" | "networks"] ?? [])
        if (fits(kept.name, kept.project)) all.push({ id: kept.name, kept });
    return settle(was, all);
  });
  const chosen = createMemo(() => rows().find((r) => r.id === at()));
  /** The containers whose log and buttons are beside the list. */
  const shown = createMemo<Container[]>((was) => {
    const r = chosen();
    return settle(was, r && "box" in r ? [r.box] : r && "group" in r ? r.group.of : []);
  });
  createEffect(on(tab, () => setAt("")));

  /** The command line tool, told which engine is meant. */
  const cli = () => {
    const e = engine()?.engine;
    if (e?.kind === "podman") return "podman";
    return e ? `docker -H ${word(e.host)}` : "docker";
  };
  const inShell = (title: string, run: string) =>
    openView("terminal", { where: "bottom", props: { title, key: uid(), run } });

  const act = async (ids: string[], work: () => Promise<unknown>, said = "") => {
    setBusy(new Set([...busy(), ...ids]));
    try {
      await work();
      if (said) notify({ kind: "success", text: said });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    } finally {
      await again().catch(() => undefined);
      setBusy(new Set([...busy()].filter((b) => !ids.includes(b))));
    }
  };
  const each = (of: Container[], command: string, more: object = {}) =>
    act(
      of.map((c) => c.id),
      async () => {
        const failed = (
          await Promise.allSettled(
            of.map((c) => call(command, { container: c.container, ...more }, 120_000)),
          )
        ).filter((r) => r.status === "rejected");
        if (failed[0]) throw failed[0].reason;
      },
    );
  /** Starts what does not run; when all of it runs, starts it again. */
  const start = (of: Container[]) => {
    const paused = of.filter((c) => c.state === "paused");
    if (paused.length) return each(paused, "containers.pause", { on: false });
    const off = of.filter((c) => !lives(c));
    return each(off.length ? off : of, "containers.restart");
  };
  const stop = (of: Container[]) => each(of.filter(lives), "containers.stop");
  const isBusy = (of: Container[]) => of.some((c) => busy().has(c.id));

  const removeBoxes = async (of: Container[], group?: Group) => {
    const title = group ? `all of ${group.name || OTHERS}` : (of[0]?.container ?? "");
    const body = `${of.some(lives) ? "What runs is stopped first. " : ""}What ${
      of.length > 1 ? "they" : "it"
    } wrote outside volumes is lost. The volumes stay.`;
    if (!(await askConfirm({ title: `Remove ${title}?`, body, action: "Remove" }))) return;
    if (!group?.name) return each(of, "containers.remove");
    // Also its network, which only the project can take away.
    await act(
      of.map((c) => c.id),
      () =>
        call(
          "containers.compose.down",
          { project: group.name, ...(group.file ? { file: group.file } : {}) },
          180_000,
        ),
    );
  };
  const remove = async (r: Row) => {
    if ("box" in r) return removeBoxes([r.box]);
    if ("group" in r) return removeBoxes(r.group.of, r.group);
    if ("kept" in r && r.kept.built_in) return;
    const [name, command, params, body] =
      "image" in r
        ? [
            r.image.tags.join(", ") || `the image ${r.image.short}`,
            "containers.image.remove",
            {
              image: r.image.tags.length === 1 ? r.image.tags[0] : r.image.id,
              force: r.image.tags.length > 1,
            },
            `${bytes(r.image.size_bytes)}, less what other images share. It can be pulled or built again.`,
          ]
        : tab() === "volumes"
          ? [
              r.kept.name,
              "containers.volume.remove",
              { name: r.kept.name },
              "Its data is deleted for good.",
            ]
          : [
              r.kept.name,
              "containers.network.remove",
              { name: r.kept.name },
              "Containers can no longer use it.",
            ];
    if (await askConfirm({ title: `Remove ${name}?`, body, action: "Remove" }))
      await act([r.id], () => call(command, params, 120_000), `${name} is removed.`);
  };

  const open = (d: Door) => {
    const where = `localhost:${d.port}`;
    void (d.page ? openWeb(`http://${where}`) : copyText(where, `${where} copied`));
  };
  const shell = (c: Container) =>
    inShell(
      nameOf(c),
      `${cli()} exec -it ${word(c.container)} sh -c "command -v bash >/dev/null && exec bash || exec sh"`,
    );
  const rootOf = (c?: Container) =>
    (c?.file && relative(c.file)?.root) || repoHere()?.root || props.ws.root || "";
  const attach = async (c: Container) => {
    try {
      const a = await call<About>("containers.inspect", { container: c.container });
      const inside = debugPort([a.command, ...a.env.map((e) => e.value)]);
      const port = a.ports.find((p) => p.container === `${inside}/tcp`)?.host_port;
      if (!inside)
        return notify({
          kind: "info",
          text: `${nameOf(c)} waits for no debugger. Give it this variable and open port 5005.`,
          actions: [
            {
              label: "Copy the variable",
              run: () =>
                void copyText(
                  "JAVA_TOOL_OPTIONS=-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005",
                  "Variable copied",
                ),
            },
          ],
        });
      if (!port)
        return notify({
          kind: "info",
          text: `The debugger waits on port ${inside} inside, which is not open on this computer. Add "${inside}:${inside}" to its ports.`,
        });
      const root = rootOf(c);
      if (!root) return notify({ kind: "info", text: "Open a file of the application first." });
      await (await import("../editor/debug")).attach({ name: nameOf(c), root, port });
    } catch (e) {
      notify({ kind: "error", text: `The debugger could not attach: ${message(e)}` });
    }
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

  /** The IDE starts it itself; one that has to be built is left to the engine's own tool. */
  const startFile = async (f: { root: string; path: string }) => {
    try {
      const r = await withWork(
        `Starting ${f.path}`,
        call<{ project: string; ignored: string[] }>(
          "containers.compose.up",
          { file: `${f.root}/${f.path}` },
          1_800_000,
        ),
      );
      if (r)
        notify({
          kind: "success",
          text: `${r.project} runs.${r.ignored?.length ? ` Not used: ${r.ignored.join(", ")}.` : ""}`,
        });
    } catch (e) {
      if (message(e).includes("services that build an image")) composeInShell(f, "up -d --build");
      else notify({ kind: "error", text: message(e) });
    }
    await again();
  };
  const add = (e: MouseEvent) => {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openContextMenu(box.left, box.bottom, [
      { label: "Pull an image…", run: pull },
      {
        label: "Build an image from a Dockerfile…",
        run: () =>
          void pickFile(
            ["dockerfile", "containerfile"],
            "No Dockerfile is in the open folder.",
            dockerBuild,
          ),
      },
      {
        label: "Start a compose file…",
        run: () =>
          void pickFile(["compose"], "No compose file is in the open folder.", (f) => {
            void startFile(f);
          }),
      },
    ]);
  };

  const boxMenu = (c: Container): MenuEntry[] => [
    { label: lives(c) && c.state !== "paused" ? "Restart" : "Start", run: () => void start([c]) },
    { label: "Stop", disabled: !lives(c), run: () => void stop([c]) },
    {
      label: "Stop at once",
      disabled: !lives(c),
      run: () => void each([c], "containers.kill"),
    },
    {
      label: "Pause",
      disabled: !running(c),
      run: () => void each([c], "containers.pause", { on: true }),
    },
    "-",
    {
      label: "Open a shell inside",
      disabled: !running(c),
      reason: "It does not run",
      run: () => shell(c),
    },
    {
      label: "Attach the debugger",
      disabled: !running(c),
      reason: "It does not run",
      run: () => void attach(c),
    },
    ...(c.file ? [fileEntry(c.file)] : []),
    "-",
    ...doors(c).map((d) => ({
      label: `Copy localhost:${d.port}`,
      run: () => void copyText(`localhost:${d.port}`, `localhost:${d.port} copied`),
    })),
    { label: "Copy name", run: () => void copyText(c.container, "Name copied") },
    { label: "Copy id", run: () => void copyText(c.id, "Id copied") },
  ];
  const fileEntry = (file: string): MenuEntry => {
    const f = relative(file);
    return {
      label: "Open its compose file",
      disabled: !f,
      reason: "It is not in the open folder",
      run: () => f && goTo(f.root, f.path, 1),
    };
  };
  const items = (r: Row): MenuEntry[] => {
    if ("box" in r) return boxMenu(r.box);
    if ("group" in r) {
      const { of, file } = r.group;
      const up = of.filter(lives).length;
      return [
        { label: "Start all", disabled: up === of.length, run: () => void start(of) },
        { label: "Restart all", disabled: !up, run: () => void each(of, "containers.restart") },
        { label: "Stop all", disabled: !up, run: () => void stop(of) },
        ...(file ? ["-" as const, fileEntry(file)] : []),
      ];
    }
    if ("kept" in r)
      return [{ label: "Copy name", run: () => void copyText(r.kept.name, "Name copied") }];
    const i = r.image;
    return [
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
                        void act([i.id], () =>
                          call("containers.image.tag", { image: i.id, tag: q.trim() }),
                        ),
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
      "-",
      { label: "Copy name", run: () => void copyText(imageOf(i), "Name copied") },
    ];
  };
  const menu = (x: number, y: number, r: Row) =>
    openContextMenu(x, y, [
      ...items(r),
      "-",
      {
        label: "group" in r ? "Remove all…" : "Remove…",
        disabled: "kept" in r && !!r.kept.built_in,
        reason: "It belongs to the engine",
        run: () => void remove(r),
      },
    ]);

  const fold = (id: string) =>
    setClosed((s) => {
      const next = new Set(s);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  const Go = (p: { of: Container[] }) => {
    const on = () => p.of.some(lives);
    const what = () => (p.of.length > 1 ? " all" : "");
    return (
      <button
        type="button"
        class={`icon-btn ${on() ? "run-stop" : "run-go"}`}
        title={on() ? `Stop${what()}` : `Start${what()}`}
        aria-label={on() ? `Stop${what()}` : `Start${what()}`}
        disabled={isBusy(p.of)}
        onClick={(e) => {
          e.stopPropagation();
          void (on() ? stop(p.of) : start(p.of));
        }}
      >
        <Icon name={on() ? "stop" : "play"} size={13} />
      </button>
    );
  };
  const GroupRow = (p: { id: string; g: Group }) => (
    <>
      <button
        type="button"
        class="icon-btn box-fold"
        aria-label={closed().has(p.id) ? "Open" : "Close"}
        aria-expanded={!closed().has(p.id)}
        onClick={(e) => {
          e.stopPropagation();
          fold(p.id);
        }}
      >
        <span class="cover-twist" classList={{ shut: closed().has(p.id) }}>
          <Icon name="chevron" size={12} />
        </span>
      </button>
      <span class="truncate box-name box-project" title={p.g.file ?? ""}>
        {p.g.name || OTHERS}
      </span>
      <span class="meta grow">{`${p.g.of.filter(lives).length} of ${p.g.of.length} run`}</span>
      <Go of={p.g.of} />
    </>
  );
  const BoxRow = (p: { c: Container; under: boolean }) => {
    const said = () => sayState(p.c);
    const now = () => (running(p.c) ? use()[p.c.container] : undefined);
    return (
      <>
        <span
          class="run-dot"
          classList={{
            live: running(p.c) && !said().bad,
            bad: said().bad,
            wait: busy().has(p.c.id) || p.c.health === "starting",
          }}
          style={p.under ? { "margin-left": "20px" } : {}}
        />
        <span class="truncate box-name" title={p.c.container}>
          {nameOf(p.c)}
        </span>
        <span class="meta truncate grow box-wide" title={p.c.image}>
          {p.c.image}
        </span>
        <span class="grow box-thin" />
        <Doors of={p.c} open={open} />
        <span class="meta num box-wide box-use">{now() ? bytes(now()?.memory_bytes) : ""}</span>
        <span class="meta num box-wide box-cpu">{now() ? `${now()?.cpu_percent} %` : ""}</span>
        <span class="meta truncate box-wide box-when" classList={{ bad: said().bad }}>
          {said().text}
        </span>
        <Go of={[p.c]} />
      </>
    );
  };

  return (
    <div class="tests-view" ref={view}>
      <div class="hier-head">
        <For each={TABS}>
          {([id, label]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: tab() === id && !cleaning() }}
              aria-pressed={tab() === id && !cleaning()}
              onClick={() => {
                setCleaning(false);
                setTab(id);
              }}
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
          disabled={cleaning()}
          onInput={(e) => setWords(e.currentTarget.value)}
        />
        <Show when={up()}>
          <button
            type="button"
            class="icon-btn"
            title="Pull, build or start"
            aria-label="Pull, build or start"
            onClick={add}
          >
            <Icon name="plus" size={14} />
          </button>
          <button
            type="button"
            class="icon-btn"
            classList={{ on: cleaning() }}
            title="Clean up"
            aria-label="Clean up"
            aria-pressed={cleaning()}
            onClick={() => setCleaning(!cleaning())}
          >
            <Icon name="trash" size={14} />
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          title={
            engine()
              ? `Look again\n${engine()?.engine.kind} ${engine()?.engine.version ?? ""}, ${engine()?.cpus ?? "?"} cores, ${bytes(engine()?.memory_bytes)}\n${engine()?.engine.host}`
              : "Look again"
          }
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
        <Match
          when={!up() || (tab() === "containers" && !cleaning() ? !list() : !stock() || !list())}
        >
          <div class="view-empty">{message(list.error ?? stock.error ?? "") || "Looking…"}</div>
        </Match>
        <Match when={cleaning()}>
          <CleanUp
            stock={stock() as Stock}
            boxes={list() ?? []}
            done={async (removed) => {
              await again().catch(() => undefined);
              if (removed) setCleaning(false);
            }}
          />
        </Match>
        <Match when={true}>
          <div class="tests-body">
            <Show
              when={rows().length}
              fallback={
                <div class="view-empty">
                  {words()
                    ? "Nothing fits."
                    : tab() === "containers"
                      ? "No containers. Start a compose file with the plus above, or beside its services in the code."
                      : "None here."}
                </div>
              }
            >
              <VirtualList
                items={rows()}
                rowHeight={26}
                class={chosen() ? "tests-list box-list" : "grow box-list"}
                role="listbox"
                label={TABS.find(([id]) => id === tab())?.[1]}
              >
                {(r) => (
                  <div
                    role="option"
                    tabIndex={0}
                    aria-selected={r.id === at()}
                    class="row box-row"
                    classList={{ on: r.id === at() }}
                    onClick={() => setAt(at() === r.id ? "" : r.id)}
                    onDblClick={() => "group" in r && fold(r.id)}
                    onKeyDown={(e) => {
                      if (e.target !== e.currentTarget) return;
                      if (e.key === "Enter") setAt(at() === r.id ? "" : r.id);
                      else if (e.key === "Delete" || e.key === "Backspace") void remove(r);
                      else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                        const to =
                          e.key === "ArrowDown"
                            ? e.currentTarget.nextElementSibling
                            : e.currentTarget.previousElementSibling;
                        (to as HTMLElement | null)?.focus();
                      } else if (
                        "group" in r &&
                        (e.key === "ArrowLeft" || e.key === "ArrowRight") &&
                        closed().has(r.id) === (e.key === "ArrowRight")
                      )
                        fold(r.id);
                      else return;
                      e.preventDefault();
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      menu(e.clientX, e.clientY, r);
                    }}
                  >
                    {"group" in r ? (
                      <GroupRow id={r.id} g={r.group} />
                    ) : "box" in r ? (
                      <BoxRow c={r.box} under={r.under} />
                    ) : "image" in r ? (
                      <>
                        <span class="truncate box-name" title={r.image.tags.join("\n")}>
                          {r.image.tags.join(", ") || `no name (${r.image.short})`}
                        </span>
                        <span class="meta truncate grow">{usedBy(r.image.used_by)}</span>
                        <span class="meta num">{bytes(r.image.size_bytes)}</span>
                      </>
                    ) : (
                      <>
                        <span class="truncate box-name" title={r.kept.name}>
                          {r.kept.name}
                        </span>
                        <span class="meta truncate grow">
                          {r.kept.built_in ? "of the engine" : usedBy(r.kept.used_by)}
                        </span>
                        <span class="meta truncate">{r.kept.project ?? r.kept.driver}</span>
                      </>
                    )}
                  </div>
                )}
              </VirtualList>
            </Show>
            <Show when={chosen()?.id} keyed>
              {(id) => {
                const r = () => chosen() as Row;
                return (
                  <Switch>
                    <Match when={shown().length}>
                      <Inside
                        boxes={shown()}
                        title={(() => {
                          const x = r();
                          return "group" in x
                            ? x.group.name || OTHERS
                            : nameOf(shown()[0] as Container);
                        })()}
                        root={rootOf(shown()[0])}
                        busy={isBusy(shown())}
                        use={shown().length === 1 ? use()[shown()[0]?.container ?? ""] : undefined}
                        start={() => void start(shown())}
                        stop={() => void stop(shown())}
                        shell={() => shell(shown()[0] as Container)}
                        menu={(e) => {
                          const b = (e.currentTarget as HTMLElement).getBoundingClientRect();
                          menu(b.left, b.bottom, r());
                        }}
                      />
                    </Match>
                    <Match when={stock()?.images.find((i) => i.id === id)}>
                      {(i) => (
                        <div class="run-main">
                          <AboutImage image={i().id} used={i().used_by ?? []} />
                        </div>
                      )}
                    </Match>
                    <Match
                      when={stock()?.[tab() as "volumes" | "networks"]?.find((k) => k.name === id)}
                    >
                      {(k) => (
                        <div class="run-main box-about">
                          <Facts
                            title={tab() === "volumes" ? "Volume" : "Network"}
                            of={[
                              ["Name", k().name],
                              ["Kind", k().driver],
                              ["Project", k().project],
                              ["Made", k().created && new Date(k().created ?? "").toLocaleString()],
                              ["Used by", k().used_by?.join("\n") || "nothing"],
                            ]}
                          />
                        </div>
                      )}
                    </Match>
                  </Switch>
                );
              }}
            </Show>
          </div>
        </Match>
      </Switch>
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
