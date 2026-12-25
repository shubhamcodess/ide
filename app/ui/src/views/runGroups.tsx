/**
 * Service groups: containers and services that belong together. One button
 * starts them, containers first; one stops them. Beside it what they take of
 * the memory kept for running applications, and what can give some back.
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
import { type Container, lives, running, sayState } from "../core/boxes";
import { askConfirm } from "../core/confirm";
import {
  configOf,
  freeGroupName,
  freeze,
  makeRoom,
  removeGroup,
  resume,
  said,
  saveGroup,
  startGroup,
  stopGroup,
} from "../core/groups";
import { inFolder, openView, setViewProps } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker, type PickItem } from "../core/palette";
import { pickFile } from "../core/pickFile";
import { holds } from "../core/places";
import { savePref } from "../core/prefs";
import { createRead, settle } from "../core/read";
import { call } from "../core/rpc";
import {
  alive,
  candidates,
  configFor,
  configs,
  editConfigs,
  type Group,
  type GroupRun,
  governor,
  groupConfig,
  groupLives,
  groups,
  groupsHere,
  lastFailure,
  message,
  profileOf,
  refreshRuns,
  repoName,
  runningOf,
  saveProfile,
  showRun,
  showStartValues,
  start,
  stop,
} from "../core/running";
import type { Spec } from "../editor/savedContainer";
import { Icon } from "../kit/icons";
import { lookOf } from "../shell/RunPanel";
import { ContainerForm } from "./containerForm";
import type { ViewProps } from "./registry";
import { SharedValues } from "./sharedValues";

interface InFile {
  project: string;
  services: { name: string; image: string; ports: number[]; depends_on: string[] }[];
  builds: string[];
}
/** A container of the group: of a compose file, or saved here. */
interface Box {
  name: string;
  from: string;
  image: string;
  ports: number[];
  now?: Container;
  file?: string;
  gone?: boolean;
}
interface Hint {
  run: string;
  name: string;
  message: string;
  heap_mb?: number;
}
const LOOK_MS = 3000;
const mb = (n: number) => `${Math.round(n).toLocaleString()} MB`;
const fileName = (path: string) => path.split(/[\\/]/).slice(-2).join("/");
const below = (e: MouseEvent, items: MenuEntry[]) => {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  openContextMenu(r.left, r.bottom + 3, items);
};

export function RunGroups(props: ViewProps) {
  let view: HTMLDivElement | undefined;
  const chosen = () => props.view.props?.run ?? "";
  const go = (run: string) => setViewProps(props.view.id, { run });
  /** Shared values that are not saved yet. */
  const [unsaved, setUnsaved] = createSignal(false);
  /** It takes the place of the group's page, with what is typed there. */
  const openForm = (f: { spec?: Spec }) => {
    if (unsaved()) notify({ kind: "info", text: "Save or discard the shared values first." });
    else setForm(f);
  };
  const choose = async (run: string) => {
    if (run === chosen()) return;
    const yes =
      !unsaved() ||
      (await askConfirm({
        title: "Leave without saving?",
        body: "What was changed in the shared values of this group is lost.",
        action: "Leave",
      }));
    if (yes) go(run);
  };
  const here = createMemo(() => {
    const seen = new Set(groupsHere().map((c) => c.run));
    return groups().filter((g) => seen.has(groupConfig(g).run));
  });
  const now = createMemo(() => groups().find((g) => groupConfig(g).run === chosen()));
  const [form, setForm] = createSignal<{ spec?: Spec } | null>(null);
  const [hints, setHints] = createSignal<Hint[] | null>(null);
  const [asking, setAsking] = createSignal(false);
  createEffect(() => {
    const first = here()[0];
    if (!now() && first) go(groupConfig(first).run);
  });
  createEffect(
    on(chosen, () => {
      setForm(null);
      setHints(null);
    }),
  );

  // Containers: what the files say, what is saved, and what the engine has.
  const files = () =>
    [
      ...new Set(
        now()
          ?.compose.map((c) => c.file)
          .sort(),
      ),
    ].join("\n");
  const [inFiles] = createRead(
    () => files() || null,
    async (list) =>
      Object.fromEntries(
        await Promise.all(
          list.split("\n").map(async (file) => {
            const r = await call<InFile>("containers.compose.services", { file }).catch(
              (e): InFile & { error: string } => ({
                project: "",
                services: [],
                builds: [],
                error: message(e),
              }),
            );
            return [file, r] as [string, InFile & { error?: string }];
          }),
        ),
      ),
  );
  const [kept, { refetch: readKept }] = createRead(
    () => "kept",
    () =>
      call<{ profiles: Spec[] }>("containers.profile.list", {})
        .then((r) => r.profiles)
        .catch(() => [] as Spec[]),
  );
  const [there, setThere] = createSignal<Container[] | null>(null);
  const lookAtBoxes = async () => {
    const g = now();
    if (!g?.containers.length && !g?.compose.length) return;
    const list = await call<{ containers: Container[] }>("containers.list", { everything: true })
      .then((r) => r.containers)
      // No engine runs: the group starts it.
      .catch(() => null);
    setThere((was) => settle(was, list));
  };
  const boxes = createMemo<Box[]>(() => {
    const g = now();
    if (!g) return [];
    const of: Box[] = [];
    for (const c of g.compose) {
      const f = inFiles()?.[c.file];
      for (const name of c.services) {
        const s = f?.services.find((x) => x.name === name);
        of.push({
          name,
          from: fileName(c.file),
          file: c.file,
          image: s?.image ?? "",
          ports: s?.ports ?? [],
          gone: !!f && !s,
          now: there()?.find(
            (x) => x.project === f?.project && x.service?.toLowerCase() === name.toLowerCase(),
          ),
        });
      }
    }
    for (const name of g.containers) {
      const s = kept()?.find((x) => x.name === name);
      of.push({
        name,
        from: "saved here",
        image: s?.image ?? "",
        ports: (s?.ports ?? []).map((p) => p.host ?? p.container),
        gone: !!kept() && !s,
        now: there()?.find((x) => !x.project && x.service === name),
      });
    }
    return of;
  });
  const badFile = () =>
    Object.entries(inFiles() ?? {}).flatMap(([f, r]) =>
      r.error ? [{ text: `${fileName(f)}: ${r.error}`, engine: false }] : [],
    );

  onMount(() => {
    void refreshRuns().catch((e) => notify({ kind: "error", text: message(e) }));
    let timer = 0;
    let gone = false;
    const turn = async () => {
      if (view?.offsetParent && document.visibilityState === "visible") {
        const g = now();
        await lookAtBoxes();
        if (g && (g.step || groupLives(groupConfig(g)).live))
          await refreshRuns().catch(() => undefined);
      }
      if (!gone) timer = window.setTimeout(turn, LOOK_MS);
    };
    timer = window.setTimeout(turn, 0);
    onCleanup(() => {
      gone = true;
      clearTimeout(timer);
    });
  });
  createEffect(on([() => now()?.step?.doing, chosen], () => void lookAtBoxes(), { defer: true }));

  const save = async (g: Group, was?: string) => {
    try {
      go(await saveGroup(g, was));
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };
  const named = (title: string, initial: string, use: (name: string) => void) =>
    openPicker({
      title,
      placeholder: "Name, like Checkout",
      asTyped: true,
      initial,
      items: (q) => {
        const name = q.trim();
        const taken = name !== initial && groups().some((g) => g.name === name);
        return name
          ? [
              {
                id: "name",
                label: taken ? `There is a group ${name} already` : name,
                disabled: taken,
                run: () => use(name),
              },
            ]
          : [];
      },
    });
  const add = () =>
    named("New service group", freeGroupName("My services"), (name) =>
      save({
        name,
        ws: "",
        saved: true,
        runs: [],
        containers: [],
        compose: [],
        need_mb: 0,
      }),
    );
  const rename = (g: Group) =>
    named("Rename the group", g.name, (name) => save({ ...g, name }, g.name));
  const remove = async (g: Group) => {
    const yes = await askConfirm({
      title: `Delete the group ${g.name}?`,
      body: "Its services, their settings and its containers stay. What runs goes on.",
      action: "Delete",
    });
    if (!yes) return;
    await removeGroup(g).catch((e) => notify({ kind: "error", text: message(e) }));
    go("");
  };

  /** Stays open, so that several are added in a row; Escape ends it. */
  const chooseMore = (title: string, items: () => (PickItem & { run: () => unknown })[]) => {
    const open = () => {
      const all = items();
      if (!all.length) return;
      openPicker({
        title,
        placeholder: "Escape when you are done",
        items: () =>
          all.map((i) => ({
            ...i,
            run: () => void Promise.resolve(i.run()).then(() => queueMicrotask(open)),
          })),
      });
    };
    if (items().length) open();
    else notify({ kind: "info", text: "Everything there is belongs to the group already." });
  };
  const withRun = (name: string) => {
    const g = now();
    if (!g) return;
    const runs = [...g.runs.filter((r) => r.name !== name), { run: name, name } as GroupRun];
    return save({ ...g, runs });
  };
  const addService = async () => {
    const projects = (holds()?.projects ?? []).map((p) => p.path).slice(0, 60);
    const found = (
      await Promise.all(
        projects.map((root) =>
          candidates(root)
            .then((l) => l.map((c) => ({ root, main: c.main })))
            .catch(() => []),
        ),
      )
    ).flat();
    chooseMore("Add services", () => {
      const has = new Set(
        now()
          ?.runs.filter((r) => !r.needed)
          .map((r) => r.name),
      );
      const usable = configs()
        .filter((c) => c.kind !== "tests" && !c.ws)
        .sort((a, b) => Number(inFolder(b.root)) - Number(inFolder(a.root)));
      return [
        ...usable
          .filter((c) => !has.has(c.name))
          .map((c) => ({
            id: c.run,
            label: c.name,
            description: repoName(c.root),
            run: () => withRun(c.name),
          })),
        ...found
          .filter((f) => !usable.some((c) => c.root === f.root && c.main === f.main))
          .map((f) => ({
            id: `${f.root}:${f.main}`,
            label: f.main.split(/[.$]/).pop() ?? f.main,
            description: `${repoName(f.root)}, no run setting yet`,
            run: async () => {
              try {
                await withRun((await configFor(f.root, f.main)).name);
              } catch (e) {
                notify({ kind: "error", text: message(e) });
              }
            },
          })),
      ];
    });
  };
  const fromFile = (f: { root: string; path: string }) => {
    const file = `${f.root}/${f.path}`;
    void call<InFile>("containers.compose.services", { file })
      .then((r) => {
        if (!r.services.length)
          return notify({
            kind: "info",
            text: `${f.path} only has services that are built here: run those as services of the group.`,
          });
        chooseMore(`Add from ${f.path}`, () => {
          const has = now()?.compose.find((c) => c.file === file)?.services ?? [];
          return r.services
            .filter((s) => !has.includes(s.name))
            .map((s) => ({
              id: s.name,
              label: s.name,
              description: s.image,
              run: () => {
                const g = now();
                if (!g) return;
                const rest = g.compose.filter((c) => c.file !== file);
                const mine = g.compose.find((c) => c.file === file)?.services ?? [];
                return save({
                  ...g,
                  compose: [...rest, { file, services: [...mine, s.name] }],
                });
              },
            }));
        });
      })
      .catch((e) => notify({ kind: "error", text: message(e) }));
  };
  const addBox = (e: MouseEvent) => {
    const g = now();
    if (!g) return;
    const free = (kept() ?? []).filter((s) => !g.containers.includes(s.name));
    below(e, [
      {
        label: "From a compose file…",
        run: () =>
          void pickFile(["compose"], "No compose file is in the open folder.", (f) => fromFile(f)),
      },
      { label: "New database, cache or broker…", run: () => openForm({}) },
      ...(free.length ? [{ label: "Saved before", heading: true }] : []),
      ...free.map((s) => ({
        label: s.name,
        meta: s.image,
        run: () => void save({ ...g, containers: [...g.containers, s.name] }),
      })),
    ]);
  };
  const without = (b: Box) => {
    const g = now();
    if (!g) return;
    return save({
      ...g,
      containers: b.file ? g.containers : g.containers.filter((n) => n !== b.name),
      compose: g.compose
        .map((c) =>
          c.file === b.file ? { ...c, services: c.services.filter((s) => s !== b.name) } : c,
        )
        .filter((c) => c.services.length),
    });
  };
  const boxMenu = (b: Box): MenuEntry[] => {
    const act = (command: string) => async () => {
      try {
        await call(command, { container: b.now?.container }, 120_000);
      } catch (e) {
        notify({ kind: "error", text: message(e) });
      }
      await lookAtBoxes();
    };
    const spec = b.file ? undefined : kept()?.find((s) => s.name === b.name);
    return [
      {
        label: "Start",
        disabled: !b.now || lives(b.now),
        reason: b.now ? "It runs" : "The group makes it with its first start",
        run: act("containers.restart"),
      },
      {
        label: "Stop",
        disabled: !b.now || !lives(b.now),
        reason: "It does not run",
        run: act("containers.stop"),
      },
      "-",
      ...(spec ? [{ label: "Edit…", run: () => openForm({ spec }) }] : []),
      { label: "Take out of the group", run: () => void without(b) },
    ];
  };
  const runMenu = (r: GroupRun): MenuEntry[] => {
    const c = configOf(r);
    const g = now();
    const lively = alive(runningOf(c));
    return [
      ...(c
        ? [
            {
              label: lively ? "Run again" : "Run",
              run: () => void start(c, false, false, undefined, false, g?.name),
            },
            { label: "Debug", run: () => void start(c, true, false, undefined, false, g?.name) },
            {
              label: "Stop",
              disabled: !lively,
              reason: "It does not run",
              run: () => void stop(c),
            },
            {
              label: "Pause to free memory",
              disabled: !lively,
              reason: "It does not run",
              run: () => void freeze(c),
            },
            "-" as const,
            { label: "Show its output", run: () => showRun(c.run) },
            { label: "Edit run setting…", run: () => editConfigs(c.root, c.run) },
            { label: "What it starts with", run: () => showStartValues(c, g?.name) },
          ]
        : []),
      {
        label: "Take out of the group",
        disabled: r.needed,
        reason: "Another service of the group depends on it",
        run: () =>
          g && void save({ ...g, runs: g.runs.filter((x) => x.needed || x.name !== r.name) }),
      },
    ];
  };

  /** Looks at the heaps of what runs. It takes each a moment, so it is asked for. */
  const lookForMemory = async (g: Group) => {
    setAsking(true);
    const of = g.runs.flatMap((r) => {
      const c = configOf(r);
      return c && alive(runningOf(c)) ? [c] : [];
    });
    const told = await Promise.all(
      of.map((c) =>
        call<{ hints: { message: string; kind: string; heap_mb?: number }[] }>(
          "run.hints",
          { run: c.run },
          30_000,
        )
          .then((r) => r.hints.map((h) => ({ run: c.run, name: c.name, ...h })))
          .catch(() => []),
      ),
    );
    setHints(told.flat());
    setAsking(false);
  };
  const setHeap = async (h: Hint) => {
    try {
      const p = await profileOf(h);
      await saveProfile({ ...p, heap_mb: h.heap_mb });
      setHints((l) => l?.filter((x) => x !== h) ?? null);
      notify({ kind: "success", text: `${h.name} gets ${h.heap_mb} MB with its next start.` });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };
  const limit = () =>
    openPicker({
      title: "Memory for running applications",
      placeholder: "MB",
      asTyped: true,
      initial: String(governor()?.budget_mb ?? ""),
      items: (q) => {
        const n = Number(q.trim());
        const all = governor()?.physical_mb ?? 0;
        return Number.isInteger(n) && n >= 512 && (!all || n <= all)
          ? [
              {
                id: "set",
                label: `At most ${mb(n)}`,
                description: all ? `of ${mb(all)} in this computer` : undefined,
                run: () => void savePref("resources.memory_budget_mb", n).then(() => refreshRuns()),
              },
            ]
          : [];
      },
    });

  const doing = (g: Group) => {
    const s = g.step;
    if (!s) return "Reading the libraries";
    const name = g.runs.find((r) => r.run === s.run)?.name ?? "";
    if (s.doing === "containers") return "Starting the containers";
    return s.doing === "building" ? `Compiling and starting ${name}` : `Waiting for ${name}`;
  };

  return (
    <div class="run-configs run-groups" ref={view}>
      <aside class="run-configs-list">
        <div class="hier-head">
          <span class="strong grow">Service groups</span>
          <button
            type="button"
            class="icon-btn"
            title="New group"
            aria-label="New group"
            onClick={add}
          >
            <Icon name="plus" size={14} />
          </button>
        </div>
        <div class="scroll" role="listbox" aria-label="Service groups">
          <For each={here()}>
            {(g) => {
              const c = groupConfig(g);
              const look = () => lookOf(c);
              return (
                <button
                  type="button"
                  role="option"
                  aria-selected={c.run === chosen()}
                  class="row"
                  classList={{ on: c.run === chosen() }}
                  onClick={() => void choose(c.run)}
                >
                  <span class={`run-dot ${look().dot}`} />
                  <span class="truncate grow">{g.name}</span>
                  <span class="meta num">{look().short}</span>
                </button>
              );
            }}
          </For>
        </div>
      </aside>
      <Show
        when={now()}
        fallback={
          <div class="view-empty">
            <div class="run-how">
              <p class="strong">Start several services with one button</p>
              <p>
                A group holds the services you need together, and their databases and brokers.
                Containers start first, then the services in the order they need each other.
              </p>
              <button type="button" class="btn primary" onClick={add}>
                New group
              </button>
            </div>
          </div>
        }
      >
        {(g) => {
          const self = () => groupConfig(g());
          const lively = () => groupLives(self());
          const told = () => said()[self().run];
          const much = () => (lively().starting ? undefined : told()?.much);
          const empty = () => !g().runs.length && !boxes().length;
          const boxLives = () => boxes().some((b) => b.now && lives(b.now));
          return (
            <Show
              when={!form()}
              fallback={
                <ContainerForm
                  spec={form()?.spec}
                  taken={(kept() ?? []).map((s) => s.name)}
                  done={async (saved) => {
                    setForm(null);
                    if (!saved) return;
                    await readKept();
                    const { name, before } = saved;
                    const of = g().containers.filter((n) => n !== before && n !== name);
                    await save({ ...g(), containers: [...of, name] });
                  }}
                />
              }
            >
              <div class="run-form">
                <div class="hier-head">
                  <button
                    type="button"
                    class="icon-btn run-go"
                    title="Run what does not run yet"
                    aria-label="Run the group"
                    disabled={lively().starting || empty()}
                    onClick={() => void startGroup(self().run)}
                  >
                    <Icon name="play" size={14} />
                  </button>
                  <button
                    type="button"
                    class="icon-btn run-go"
                    title="Debug what does not run yet"
                    aria-label="Debug the group"
                    disabled={lively().starting || !g().runs.length}
                    onClick={() => void startGroup(self().run, true)}
                  >
                    <Icon name="bug" size={14} />
                  </button>
                  <button
                    type="button"
                    class="icon-btn run-stop"
                    title="Stop all of it"
                    aria-label="Stop the group"
                    disabled={!lively().starting && !lively().live && !boxLives()}
                    onClick={() => void stopGroup(self().run).then(lookAtBoxes)}
                  >
                    <Icon name="stop" size={14} />
                  </button>
                  <button
                    type="button"
                    class="icon-btn"
                    title="More"
                    aria-label="More for the group"
                    onClick={(e) =>
                      below(e, [
                        { label: "Rename…", disabled: !g().saved, run: () => rename(g()) },
                        { label: "Memory limit…", run: limit },
                        "-",
                        {
                          label: "Delete the group…",
                          disabled: !g().saved,
                          reason: "Run settings name this group themselves",
                          run: () => void remove(g()),
                        },
                      ])
                    }
                  >
                    <Icon name="more" size={14} />
                  </button>
                  <span class="strong truncate">{g().name}</span>
                  <Show
                    when={lively().starting}
                    fallback={
                      <span class="meta">
                        {lively().live ? `${lively().live} of ${lively().all} services run` : ""}
                      </span>
                    }
                  >
                    <span class="busy-ring" aria-hidden="true" />
                    <span class="meta truncate" role="status">
                      {doing(g())}…
                    </span>
                  </Show>
                </div>
                <div class="scroll group-body">
                  <Show when={much()}>
                    {(m) => (
                      <div class="group-much" role="alert">
                        <Icon name="memory" size={14} class="s-warn" />
                        <div>
                          <p>
                            {g().name} may need {mb(m().need_mb)}, and {mb(m().used_mb)} of the{" "}
                            {mb(m().budget_mb)} for running applications are in use. Nothing was
                            started.
                          </p>
                          <Show when={m().enough && m().proposals.length}>
                            <p class="meta">
                              Pausing{" "}
                              {m()
                                .proposals.map((p) => p.run)
                                .join(", ")}{" "}
                              makes room. One click starts{" "}
                              {m().proposals.length === 1 ? "it" : "them"} again as{" "}
                              {m().proposals.length === 1 ? "it was" : "they were"}.
                            </p>
                          </Show>
                          <div class="run-failure-ways">
                            <Show when={m().enough && m().proposals.length}>
                              <button
                                type="button"
                                class="btn sm"
                                onClick={() => void makeRoom(self().run, m(), !!told()?.debug)}
                              >
                                Pause and start
                              </button>
                            </Show>
                            <button
                              type="button"
                              class="btn sm"
                              onClick={() => void startGroup(self().run, !!told()?.debug, true)}
                            >
                              Start anyway
                            </button>
                            <button type="button" class="btn ghost sm" onClick={limit}>
                              Change the limit…
                            </button>
                          </div>
                        </div>
                      </div>
                    )}
                  </Show>
                  <For each={[...(told()?.containers ?? []), ...badFile()]}>
                    {(bad) => (
                      <div class="group-bad selectable" role="alert">
                        {bad.text}
                        <Show when={bad.engine}>
                          <div class="run-failure-ways">
                            <button
                              type="button"
                              class="btn sm"
                              onClick={() => openView("containers", { singleton: true })}
                            >
                              Open Containers
                            </button>
                          </div>
                        </Show>
                      </div>
                    )}
                  </For>
                  <div class="group-title">
                    <h3>Containers</h3>
                    <span class="meta grow">start first</span>
                    <button type="button" class="btn ghost sm" onClick={addBox}>
                      <Icon name="plus" size={12} /> Add
                    </button>
                  </div>
                  <For
                    each={boxes()}
                    fallback={
                      <p class="meta group-none">None. Add the database or broker they need.</p>
                    }
                  >
                    {(b) => (
                      // biome-ignore lint/a11y/noStaticElementInteractions: the button at its end opens the same menu
                      <div
                        class="group-row"
                        onContextMenu={(e) => {
                          e.preventDefault();
                          openContextMenu(e.clientX, e.clientY, boxMenu(b));
                        }}
                      >
                        <span
                          class="run-dot"
                          classList={{
                            live: !!b.now && running(b.now),
                            bad: b.gone || b.now?.health === "unhealthy",
                          }}
                        />
                        <span class="group-name truncate" title={b.image}>
                          {b.name}
                        </span>
                        <span class="meta truncate group-of" title={b.file}>
                          {b.from}
                        </span>
                        <span class="meta truncate grow">
                          {b.gone
                            ? b.file
                              ? "No longer in the file"
                              : "Its setting was deleted"
                            : b.now
                              ? sayState(b.now).text
                              : ""}
                        </span>
                        <span class="meta num">{b.ports.join(", ")}</span>
                        <button
                          type="button"
                          class="icon-btn"
                          title="More"
                          aria-label={`More for ${b.name}`}
                          onClick={(e) => below(e, boxMenu(b))}
                        >
                          <Icon name="more" size={13} />
                        </button>
                      </div>
                    )}
                  </For>
                  <div class="group-title">
                    <h3>Services</h3>
                    <span class="grow" />
                    <button type="button" class="btn ghost sm" onClick={() => void addService()}>
                      <Icon name="plus" size={12} /> Add
                    </button>
                  </div>
                  <For
                    each={g().runs}
                    fallback={
                      <p class="meta group-none">None yet. Add those you start together.</p>
                    }
                  >
                    {(r) => {
                      const c = () => configOf(r);
                      const at = () => runningOf(c());
                      const look = () => lookOf(c());
                      const frozen = () => at()?.status === "frozen";
                      return (
                        // biome-ignore lint/a11y/noStaticElementInteractions: the button at its end opens the same menu
                        <div
                          class="group-row"
                          onContextMenu={(e) => {
                            e.preventDefault();
                            openContextMenu(e.clientX, e.clientY, runMenu(r));
                          }}
                        >
                          <span class={`run-dot ${r.missing ? "bad" : look().dot}`} />
                          <button
                            type="button"
                            class="group-name link-row truncate"
                            title="Show its output"
                            disabled={r.missing}
                            onClick={() => showRun(r.run)}
                          >
                            {r.name}
                          </button>
                          <span class="meta truncate group-of">{repoName(c()?.root ?? "")}</span>
                          <span
                            class="meta truncate grow"
                            classList={{ bad: !!lastFailure[r.run] && look().dot === "bad" }}
                          >
                            {r.missing
                              ? "Its run setting was deleted"
                              : look().words ||
                                [
                                  r.depends_on?.length ? `after ${r.depends_on.join(", ")}` : "",
                                  r.needed ? "needed by another" : "",
                                ]
                                  .filter(Boolean)
                                  .join(", ")}
                          </span>
                          <Show when={!alive(at()) && r.expected_mb}>
                            <span class="meta num" title="The most it may take when it runs">
                              up to {mb(r.expected_mb ?? 0)}
                            </span>
                          </Show>
                          <Show when={frozen()}>
                            <button
                              type="button"
                              class="btn ghost sm"
                              onClick={() => {
                                const x = c();
                                if (x) void resume(x);
                              }}
                            >
                              Continue
                            </button>
                          </Show>
                          <button
                            type="button"
                            class="icon-btn"
                            title="More"
                            aria-label={`More for ${r.name}`}
                            onClick={(e) => below(e, runMenu(r))}
                          >
                            <Icon name="more" size={13} />
                          </button>
                        </div>
                      );
                    }}
                  </For>
                  <div class="group-title">
                    <h3>Shared values</h3>
                    <span class="meta">
                      its services get them when they start with the group; they count more than a
                      run setting
                    </span>
                  </div>
                  <SharedValues scope="group" name={g().name} dirty={setUnsaved} />
                  <div class="group-title">
                    <h3>Memory</h3>
                    <span class="grow" />
                    <Show when={lively().live}>
                      <button
                        type="button"
                        class="btn ghost sm"
                        disabled={asking()}
                        onClick={() => void lookForMemory(g())}
                      >
                        {asking() ? "Looking…" : "Look for memory to save"}
                      </button>
                    </Show>
                  </div>
                  <Show when={governor()}>
                    {(m) => (
                      <p class="meta group-none">
                        {mb(m().used_mb)} of {mb(m().budget_mb)} are in use
                        {m().others_mb ? `, ${mb(m().others_mb ?? 0)} of it by the IDE itself` : ""}
                        .
                        {g().need_mb
                          ? ` What does not run yet may take ${mb(g().need_mb)} more${
                              m().used_mb + g().need_mb > m().budget_mb ? ", which is too much" : ""
                            }.`
                          : ""}
                      </p>
                    )}
                  </Show>
                  <Show when={hints()}>
                    {(l) => (
                      <For
                        each={l()}
                        fallback={<p class="meta group-none">Nothing to save was found.</p>}
                      >
                        {(h) => (
                          <div class="group-row">
                            <span class="group-name truncate">{h.name}</span>
                            <span class="meta truncate grow" title={h.message}>
                              {h.message}
                            </span>
                            <Show when={h.heap_mb}>
                              <button
                                type="button"
                                class="btn ghost sm"
                                onClick={() => void setHeap(h)}
                              >
                                Set to {h.heap_mb} MB
                              </button>
                            </Show>
                          </div>
                        )}
                      </For>
                    )}
                  </Show>
                </div>
              </div>
            </Show>
          );
        }}
      </Show>
    </div>
  );
}
