/**
 * The Maven and Gradle window: projects with their phases, plugins, tasks and
 * dependencies as one tree; a double click runs. What the build files say is
 * there at once, what only the build tool knows is asked for when it is opened.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import {
  type Answer,
  ask,
  askGoals,
  type BuildModule,
  type BuildPanel,
  type Dep,
  keepGoals,
  mayBuild,
  PHASES,
  readPanel,
  runGoals,
  saveProfiles,
  setSkipTests,
  skipTests,
  type Task,
  type Tasks,
  type Trees,
} from "../core/builds";
import { openSettings } from "../core/commands";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { locked, readSettings, savePref } from "../core/prefs";
import { createRead } from "../core/read";
import { call, subscribe } from "../core/rpc";
import {
  alive,
  configs,
  editConfigs,
  message,
  repoHere,
  repoName,
  runningOf,
} from "../core/running";
import { has } from "../core/wild";
import { reposHere } from "../editor/branches";
import { loadBuild, loadingBuilds } from "../editor/build";
import { copyText } from "../editor/fileActions";
import { goTo } from "../editor/goto";
import { Icon, type IconName } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import type { ViewProps } from "./registry";
import "./build.css";

const ROW = 24;
const OFFLINE = { maven: "build.maven.offline", gradle: "build.gradle.offline" } as const;

interface Row {
  id: string;
  depth: number;
  text: string;
  /** Quiet words after it. */
  note?: string;
  /** Said in colour at the end: another version won, not found. */
  mark?: { text: string; tone: string };
  icon?: IconName;
  tone?: string;
  /** Can be opened; whether it is. */
  open?: boolean;
  about?: string | null;
  project?: BuildPanel;
  module?: BuildModule;
  /** What a double click runs. */
  goals?: string[];
  off?: boolean;
  profile?: { id: string; state: "on" | "off" | "default" };
  dep?: Dep;
  busy?: boolean;
  act?: () => void;
}

const MAVEN_SCOPES = new Set(["test", "runtime", "provided", "system"]);
/** Whether something in it, or itself, fits the words. */
function depFits(d: Dep, words: string): boolean {
  return (
    has(`${d.name}:${d.version ?? ""}`.toLowerCase(), words) ||
    !!d.children?.some((c) => depFits(c, words))
  );
}
const troubled = (d: Dep): boolean => !!d.lost_to || !!d.missing || !!d.children?.some(troubled);

export function BuildTools(props: ViewProps) {
  const [words, setWords] = createSignal("");
  const [clashes, setClashes] = createSignal(false);
  const [open, setOpen] = createSignal<ReadonlySet<string>>(new Set());
  const [at, setAt] = createSignal("");
  const [chosen, setChosen] = createSignal<ReadonlySet<string>>(new Set());
  const [trees, setTrees] = createStore<Record<string, Answer<Trees> & { busy?: boolean }>>({});
  const [tasks, setTasks] = createStore<Record<string, Answer<Tasks> & { busy?: boolean }>>({});
  const [prefs, setPrefs] = createStore<{
    profiles: Record<string, string[]>;
    offline: Record<string, boolean>;
  }>({ profiles: {}, offline: {} });
  const [fetching, setFetching] = createSignal(false);
  let list: HTMLDivElement | undefined;

  const root = () => props.ws.root ?? null;
  const [projects, { refetch }] = createRead(root, async (root) => {
    const all = await reposHere().catch(() => [] as string[]);
    const paths = [...new Set([...all, root])];
    const r = await call<{ projects: { root: string }[] }>("build.links", { paths }, 60_000);
    const got = await Promise.all(r.projects.map((p) => readPanel(p.root).catch(() => null)));
    return got
      .filter((p): p is BuildPanel => !!p)
      .sort((a, b) => repoName(a.root).localeCompare(repoName(b.root)));
  });
  const readPrefs = async () => {
    const s = (await readSettings().catch(() => null))?.effective;
    const get = (k: string) =>
      k in (s ?? {})
        ? s?.[k]
        : k
            .split(".")
            .reduce<unknown>((t, p) => (t as Record<string, unknown> | undefined)?.[p], s);
    setPrefs(
      "profiles",
      reconcile((get("build.maven.profiles") ?? {}) as Record<string, string[]>),
    );
    setPrefs("offline", {
      maven: get(OFFLINE.maven) === true,
      gradle: get(OFFLINE.gradle) === true,
    });
  };
  void readPrefs();

  // One project is opened at once; of many, the one of the open file.
  createEffect(
    on(projects, (all) => {
      if (!all?.length || open().size) return;
      const here = all.find((p) => p.root === repoHere()?.root) ?? all[0];
      if (!here) return;
      const first = here.modules[0];
      setOpen(
        new Set([
          here.root,
          ...(first ? [`${here.root}|${first.dir}`, `${here.root}|${first.dir}|life`] : []),
        ]),
      );
    }),
  );
  // The build files changed: what was asked for is asked again when it is looked at.
  let wait: number | undefined;
  let gone = false;
  let end: (() => void) | undefined;
  void subscribe(["lsp.build_changed"], (e) => {
    if (e.topic !== "lsp.build_changed") return;
    clearTimeout(wait);
    wait = window.setTimeout(() => void refetch(), 600);
  })
    .then((off) => {
      end = typeof off === "function" ? off : undefined;
      if (gone) end?.();
    })
    .catch(() => undefined);
  onCleanup(() => {
    gone = true;
    clearTimeout(wait);
    end?.();
  });

  async function askTree(p: BuildPanel, refresh = false) {
    if (trees[p.root]?.busy || !mayBuild(p.root, () => void askTree(p, refresh))) return;
    setTrees(p.root, (was) => ({ ...was, status: was?.status ?? "none", busy: true }));
    const r = await ask<Trees>(p.root, "tree", { refresh }).catch(
      (e): Answer<Trees> => ({ status: "failed", reason: message(e) }),
    );
    setTrees(p.root, reconcile({ ...r, busy: false }));
  }
  async function askTasks(p: BuildPanel, refresh = false) {
    if (tasks[p.root]?.busy || !mayBuild(p.root, () => void askTasks(p, refresh))) return;
    setTasks(p.root, (was) => ({ ...was, status: was?.status ?? "none", busy: true }));
    const r = await ask<Tasks>(p.root, "tasks", { refresh }).catch(
      (e): Answer<Tasks> => ({ status: "failed", reason: message(e) }),
    );
    setTasks(p.root, reconcile({ ...r, busy: false }));
  }
  // What was kept from last time costs nothing to show.
  createEffect(
    on(projects, (all) => {
      for (const p of all ?? []) {
        if (p.tool === "gradle" && !tasks[p.root])
          void ask<Tasks>(p.root, "tasks", { kept: true })
            .then((r) => r.status !== "none" && setTasks(p.root, reconcile(r)))
            .catch(() => undefined);
        if (!trees[p.root])
          void ask<Trees>(p.root, "tree", { kept: true })
            .then((r) => r.status === "fresh" && setTrees(p.root, reconcile(r)))
            .catch(() => undefined);
      }
    }),
  );

  const busyRow = (id: string, depth: number, text: string): Row => ({
    id,
    depth,
    text,
    busy: true,
  });
  const failedRow = (id: string, depth: number, a: Answer<unknown>, again: () => void): Row => ({
    ...{ id, depth, text: a.reason ?? "The build tool failed", icon: "error", tone: "s-danger" },
    ...{ note: "Try again", act: again },
  });

  const rows = createMemo<Row[]>(() => {
    const out: Row[] = [];
    const q = words().trim().toLowerCase();
    const seen = open();
    // While one searches everything that fits is open.
    const isOpen = (id: string) => (q ? !seen.has(`!${id}`) : seen.has(id));
    const fits = (...t: (string | null | undefined)[]) =>
      !q || t.some((x) => has((x ?? "").toLowerCase(), q));
    /** Adds a row with what is in it; while one searches, only when something is. */
    const branch = (row: Row, inside: () => void, own = false) => {
      const n = out.length;
      const o = isOpen(row.id);
      out.push({ ...row, open: o });
      if (o || (q && !own)) inside();
      if (q && !own && out.length === n + 1) out.length = n;
      else if (!o) out.length = n + 1;
    };
    const deps = (
      p: BuildPanel,
      m: BuildModule,
      list: readonly Dep[],
      id: string,
      depth: number,
      inFit = false,
    ) => {
      for (const [i, d] of list.entries()) {
        if (clashes() && !troubled(d)) continue;
        const self = inFit || fits(`${d.name}:${d.version ?? ""}`);
        if (q && !self && !depFits(d, q)) continue;
        const key = `${id}/${i}`;
        const row: Row = {
          ...{ id: key, depth, dep: d, project: p, module: m },
          text: d.name,
          icon: d.own ? "layers" : "box",
          tone: d.scope === "test" ? "b-test" : "",
          note: [
            d.version,
            d.scope && MAVEN_SCOPES.has(d.scope) ? d.scope : "",
            d.optional ? "optional" : "",
            d.again ? "shown above" : "",
          ]
            .filter(Boolean)
            .join(" · "),
          mark: d.missing
            ? { text: "not found", tone: "s-danger" }
            : d.lost_to
              ? { text: `${d.lost_to} is used`, tone: "s-warn" }
              : d.asked
                ? { text: `asked for ${d.asked}`, tone: "" }
                : undefined,
          about: d.missing,
          off: !!d.lost_to,
        };
        if (!d.children?.length) {
          out.push(row);
          continue;
        }
        const o = q || clashes() ? !seen.has(`!${key}`) : seen.has(key);
        out.push({ ...row, open: o });
        if (o) deps(p, m, d.children, key, depth + 1, self && !!q);
      }
    };
    const run = (
      p: BuildPanel,
      m: BuildModule,
      id: string,
      depth: number,
      text: string,
      goals: string[],
      more: Partial<Row>,
    ): Row => ({
      ...{ id, depth, text, goals, project: p, module: m, icon: "play", tone: "b-goal" },
      ...more,
    });

    const moduleRows = (p: BuildPanel, m: BuildModule, depth: number) => {
      const id = `${p.root}|${m.dir}`;
      if (p.tool === "maven") {
        branch(
          { id: `${id}|life`, depth, text: "Lifecycle", icon: "folder", project: p, module: m },
          () => {
            for (const g of PHASES)
              if (fits(g.name))
                out.push(
                  run(p, m, `${id}|life|${g.name}`, depth + 1, g.name, [g.name], {
                    about: g.about,
                    off: skipTests() && g.name === "test",
                  }),
                );
          },
        );
        branch(
          { id: `${id}|plug`, depth, text: "Plugins", icon: "folder", project: p, module: m },
          () => {
            for (const x of m.plugins) {
              const all = fits(x.prefix, x.artifact);
              const goals = x.goals.filter((g) => all || fits(g.name));
              if (!all && !goals.length) continue;
              const pid = `${id}|plug|${x.group}:${x.artifact}`;
              const about = `${x.group}:${x.artifact}${x.version ? `:${x.version}` : ""}`;
              const row: Row = {
                ...{
                  id: pid,
                  depth: depth + 1,
                  text: x.prefix,
                  icon: "plug",
                  about,
                  project: p,
                  module: m,
                },
                note: about,
              };
              if (!goals.length) {
                out.push({ ...row, note: `${about} · fetched when it is first used` });
                continue;
              }
              branch(
                row,
                () => {
                  for (const g of goals)
                    out.push(
                      run(
                        p,
                        m,
                        `${pid}:${g.name}`,
                        depth + 2,
                        `${x.prefix}:${g.name}`,
                        [`${x.group}:${x.artifact}:${g.name}`],
                        {
                          about: g.about,
                        },
                      ),
                    );
                },
                true,
              );
            }
          },
        );
      } else {
        const known = tasks[p.root];
        branch(
          { id: `${id}|tasks`, depth, text: "Tasks", icon: "folder", project: p, module: m },
          () => {
            const of = known?.answer?.[m.name];
            if (known?.busy && !of)
              return void out.push(
                busyRow(`${id}|tasks|busy`, depth + 1, "Gradle lists its tasks…"),
              );
            if (known?.status === "failed")
              return void out.push(
                failedRow(`${id}|tasks|bad`, depth + 1, known, () => void askTasks(p, true)),
              );
            const groups = new Map<string, Task[]>();
            for (const t of of ?? []) {
              const g = t.group || "other";
              if (fits(t.name)) groups.set(g, [...(groups.get(g) ?? []), t]);
            }
            const order = [...groups].sort(
              (a, b) =>
                Number(a[0] === "other") - Number(b[0] === "other") || a[0].localeCompare(b[0]),
            );
            for (const [g, l] of order)
              branch(
                {
                  id: `${id}|tasks|${g}`,
                  depth: depth + 1,
                  text: g,
                  icon: "folder",
                  project: p,
                  module: m,
                },
                () => {
                  for (const t of l)
                    out.push(
                      run(p, m, `${id}|tasks|${g}|${t.name}`, depth + 2, t.name, [t.name], {
                        about: t.about,
                        off: skipTests() && t.name === "test",
                      }),
                    );
                },
              );
          },
        );
      }
      const tree = trees[p.root];
      branch(
        { id: `${id}|deps`, depth, text: "Dependencies", icon: "folder", project: p, module: m },
        () => {
          const sets = tree?.answer?.[m.name];
          if (tree?.busy && !sets)
            return void out.push(
              busyRow(
                `${id}|deps|busy`,
                depth + 1,
                `${p.tool === "maven" ? "Maven" : "Gradle"} reads the dependencies…`,
              ),
            );
          if (tree?.status === "failed")
            return void out.push(
              failedRow(`${id}|deps|bad`, depth + 1, tree, () => void askTree(p, true)),
            );
          const some = (sets ?? []).filter((s) => s.nodes.length || s.error);
          if (sets && !some.length && !q)
            out.push({ id: `${id}|deps|none`, depth: depth + 1, text: "None", note: "" });
          for (const s of some) {
            if (!s.name) deps(p, m, s.nodes, `${id}|deps`, depth + 1);
            else
              branch(
                {
                  id: `${id}|deps|${s.name}`,
                  depth: depth + 1,
                  text: s.name,
                  icon: "layers",
                  project: p,
                  module: m,
                },
                () => {
                  if (s.error)
                    out.push({
                      id: `${id}|deps|${s.name}|bad`,
                      depth: depth + 2,
                      text: s.error,
                      icon: "error",
                      tone: "s-danger",
                    });
                  deps(p, m, s.nodes, `${id}|deps|${s.name}`, depth + 2);
                },
              );
          }
        },
      );
    };

    for (const p of projects() ?? []) {
      const title: Row = {
        ...{ id: p.root, depth: 0, text: repoName(p.root), icon: "hammer", project: p },
        note: p.tool === "maven" ? "Maven" : "Gradle",
        busy: loadingBuilds[p.root],
      };
      branch(title, () => {
        if (p.profiles.length)
          branch(
            { id: `${p.root}|prof`, depth: 1, text: "Profiles", icon: "folder", project: p },
            () => {
              const said = prefs.profiles[p.root] ?? [];
              for (const x of p.profiles)
                if (fits(x.id))
                  out.push({
                    ...{ id: `${p.root}|prof|${x.id}`, depth: 2, text: x.id, project: p },
                    note: x.default ? "on by default" : x.file === "settings.xml" ? x.file : "",
                    profile: {
                      id: x.id,
                      state: said.includes(x.id)
                        ? "on"
                        : said.includes(`!${x.id}`)
                          ? "off"
                          : x.default
                            ? "default"
                            : "off",
                    },
                  });
            },
          );
        // One module needs no level of its own.
        const only = p.modules.length === 1 ? p.modules[0] : undefined;
        if (only) moduleRows(p, only, 1);
        else
          for (const m of p.modules)
            branch(
              {
                ...{ id: `${p.root}|${m.dir}`, depth: 1, project: p, module: m, icon: "box" },
                text: m.name === ":" ? repoName(p.root) : m.name.replace(/^:/, ""),
                note: m.dir
                  ? m.dir === m.name.replace(/^:/, "").replace(/:/g, "/")
                    ? ""
                    : m.dir
                  : "root",
              },
              () => moduleRows(p, m, 2),
            );
      });
    }
    return out;
  });

  const flip = (r: Row, to?: boolean) => {
    if (r.open === undefined || r.open === to) return;
    const q = words().trim() || (clashes() && r.dep);
    const next = new Set(open());
    const id = q ? `!${r.id}` : r.id;
    if (!next.delete(id)) next.add(id);
    setOpen(next);
    // What the build tool must say is asked for once it is opened.
    const p = r.project;
    if (!q && !r.open && p) {
      if (r.id.endsWith("|deps") && !trees[p.root]?.answer) void askTree(p);
      if (
        r.id.endsWith("|tasks") &&
        tasks[p.root]?.status !== "fresh" &&
        tasks[p.root]?.status !== "asked"
      )
        void askTasks(p);
    }
  };
  const picked = () => rows().filter((r) => chosen().has(r.id) && r.goals);
  /** The goals of several rows run together, in the order they are listed. */
  const runRows = (list: Row[]) => {
    const first = list[0];
    if (!first?.project) return;
    const same = list.filter((r) => r.project === first.project && r.module === first.module);
    void runGoals({
      ...{ root: first.project.root, tool: first.project.tool },
      module: first.module?.dir || first.project.tool === "gradle" ? first.module?.name : null,
      goals: same.flatMap((r) => r.goals ?? []),
    });
  };
  const where = (r: Row) => ({
    root: r.project?.root ?? "",
    tool: r.project?.tool ?? ("maven" as const),
    module: r.module?.dir || r.project?.tool === "gradle" ? r.module?.name : null,
  });
  async function tick(r: Row) {
    const p = r.project;
    if (!p || !r.profile) return;
    const { id, state } = r.profile;
    const rest = (prefs.profiles[p.root] ?? []).filter((x) => x !== id && x !== `!${id}`);
    const byDefault = p.profiles.find((x) => x.id === id)?.default;
    const next =
      state === "on"
        ? rest
        : state === "default"
          ? [...rest, `!${id}`]
          : byDefault
            ? rest
            : [...rest, id];
    const all = { ...prefs.profiles, [p.root]: next };
    if (await saveProfiles(all)) {
      setPrefs("profiles", reconcile(all));
      // Other profiles bring other libraries.
      setTrees(p.root, reconcile({ status: "none" }));
      if ([...open()].some((id) => id.startsWith(`${p.root}|`) && id.endsWith("|deps")))
        void askTree(p);
    }
  }
  const act = (r: Row) => {
    if (r.act) r.act();
    else if (r.profile) void tick(r);
    else if (r.goals) runRows(chosen().has(r.id) && picked().length > 1 ? picked() : [r]);
    else flip(r);
  };
  const buildFile = (r: Row) => {
    const p = r.project;
    if (!p) return;
    goTo(p.root, (r.module ?? p.modules[0])?.file ?? "pom.xml", 1);
  };
  async function effective(r: Row) {
    const p = r.project;
    if (!p || !mayBuild(p.root, () => void effective(r))) return;
    setFetching(true);
    try {
      const a = await ask<{ root: string; path: string }>(p.root, "effective", {
        module: r.module?.dir,
      });
      if (a.answer) goTo(a.answer.root, a.answer.path, 1);
      else
        notify({
          kind: "error",
          text: `Maven could not write the whole POM: ${a.reason ?? "it failed"}`,
        });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    } finally {
      setFetching(false);
    }
  }
  async function sources(docs: boolean, only?: BuildPanel) {
    const all = only ? [only] : (projects() ?? []);
    setFetching(true);
    try {
      for (const p of all) {
        if (!mayBuild(p.root, () => void sources(docs, p))) continue;
        const a = await ask(p.root, docs ? "docs" : "sources");
        if (a.status === "failed")
          notify({
            kind: "error",
            text: `The sources for ${repoName(p.root)} could not be fetched: ${a.reason}`,
          });
        else {
          await loadBuild(`${p.root}/pom.xml`);
        }
      }
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    } finally {
      setFetching(false);
    }
  }
  async function reload(force: boolean) {
    for (const p of projects() ?? []) await loadBuild(`${p.root}/pom.xml`);
    await refetch();
    for (const p of projects() ?? []) {
      if (force || trees[p.root]?.answer) void askTree(p, true);
      if (p.tool === "gradle" && (force || tasks[p.root]?.answer)) void askTasks(p, true);
    }
  }
  const tools = () => [...new Set((projects() ?? []).map((p) => p.tool))];
  const offline = () => tools().some((t) => prefs.offline[t]);
  async function goOffline(on: boolean) {
    for (const t of tools()) if (await savePref(OFFLINE[t], on)) setPrefs("offline", t, on);
  }

  const menuOf = (r: Row): MenuEntry[] => {
    const p = r.project;
    if (!p) return [];
    const many = chosen().has(r.id) && picked().length > 1 ? picked() : [r];
    const goals = many.flatMap((x) => x.goals ?? []);
    if (r.goals)
      return [
        {
          label: many.length > 1 ? `Run ${many.length} together` : "Run",
          icon: "play",
          run: () => runRows(many),
        },
        {
          label: "Run with options…",
          run: () => void askGoals({ root: p.root, module: where(r).module }),
        },
        "-",
        { label: "Keep as a run setting", run: () => void keepGoals({ ...where(r), goals }) },
        {
          label: "Keep and edit…",
          run: () =>
            void keepGoals({ ...where(r), goals }).then((c) => c && editConfigs(p.root, c.run)),
        },
        "-",
        {
          label: "Copy the command",
          run: () =>
            void copyText(
              `${p.tool === "maven" ? "mvn" : "gradle"} ${goals.join(" ")}`,
              "Command copied",
            ),
        },
      ];
    if (r.dep) {
      const d = r.dep;
      const full = `${d.name}${d.version ? `:${d.version}` : ""}`;
      return [
        { label: "Show everywhere it is used", icon: "search", run: () => setWords(d.name) },
        { label: "Open the build file", run: () => buildFile(r) },
        "-",
        { label: "Copy the coordinates", run: () => void copyText(full, "Coordinates copied") },
        ...(!d.own && p.tool === "maven"
          ? [
              {
                label: "Copy an exclusion for it",
                run: () => {
                  const [g, a] = d.name.split(":");
                  void copyText(
                    `<exclusion>\n  <groupId>${g}</groupId>\n  <artifactId>${a}</artifactId>\n</exclusion>`,
                    "Exclusion copied",
                  );
                },
              },
            ]
          : !d.own
            ? [
                {
                  label: "Copy an exclusion for it",
                  run: () => {
                    const [g, a] = d.name.split(":");
                    void copyText(`exclude(group = "${g}", module = "${a}")`, "Exclusion copied");
                  },
                },
              ]
            : []),
      ];
    }
    return [
      {
        label: "Run a goal or task…",
        icon: "play",
        run: () => void askGoals({ root: p.root, module: where(r).module }),
      },
      "-",
      {
        label: "Load changes",
        icon: "reload",
        run: () => void loadBuild(`${p.root}/pom.xml`).then(() => refetch()),
      },
      { label: "Read the dependencies again", run: () => void askTree(p, true) },
      ...(p.tool === "gradle"
        ? [{ label: "List the tasks again", run: () => void askTasks(p, true) }]
        : []),
      {
        label: "Fetch sources",
        items: [
          { label: "Sources", run: () => void sources(false, p) },
          { label: "Sources and documentation", run: () => void sources(true, p) },
        ],
      },
      "-",
      { label: "Open the build file", icon: "file", run: () => buildFile(r) },
      ...(p.tool === "maven"
        ? [{ label: "Show the effective POM", run: () => void effective(r) }]
        : []),
      { label: "Run settings…", run: () => editConfigs(p.root) },
      "-",
      {
        label: "Copy the path",
        run: () =>
          void copyText(`${p.root}${r.module?.dir ? `/${r.module.dir}` : ""}`, "Path copied"),
      },
    ];
  };

  const choose = (r: Row, e?: { metaKey: boolean; ctrlKey: boolean }) => {
    setAt(r.id);
    if (e && (e.metaKey || e.ctrlKey) && r.goals) {
      const next = new Set(chosen());
      if (!next.delete(r.id)) next.add(r.id);
      setChosen(next);
    } else setChosen(new Set([r.id]));
  };
  const keys = (e: KeyboardEvent) => {
    const all = rows();
    const i = all.findIndex((r) => r.id === at());
    const r = all[i];
    const go = (n: number) => {
      const next = all[Math.max(0, Math.min(all.length - 1, n))];
      if (next) {
        choose(next);
        revealRow(list, all.indexOf(next), ROW);
      }
    };
    const does: Record<string, () => void> = {
      ArrowDown: () => go(i + 1),
      ArrowUp: () => go(i < 0 ? 0 : i - 1),
      Home: () => go(0),
      End: () => go(all.length - 1),
      ArrowRight: () => r && (r.open === false ? flip(r, true) : r.open && go(i + 1)),
      ArrowLeft: () => {
        if (!r) return;
        if (r.open) return flip(r, false);
        for (let k = i - 1; k >= 0; k--) if ((all[k]?.depth ?? 0) < r.depth) return go(k);
      },
      Enter: () => r && act(r),
      " ": () => r?.profile && void tick(r),
    };
    const f = does[e.key];
    if (!f || e.metaKey || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    f();
  };
  const running = createMemo(
    () =>
      new Set(
        configs()
          .filter((c) => c.kind === "build" && alive(runningOf(c)))
          .map((c) => c.root),
      ),
  );
  const menuAt = (e: MouseEvent, r: Row) => {
    e.preventDefault();
    if (!chosen().has(r.id)) choose(r);
    openContextMenu(e.clientX, e.clientY, menuOf(r));
  };
  const Button = (b: {
    icon: IconName;
    label: string;
    on?: boolean;
    busy?: boolean;
    disabled?: boolean;
    run: (e: MouseEvent & { currentTarget: HTMLElement }) => void;
  }): JSX.Element => (
    <button
      type="button"
      class="icon-btn"
      classList={{ on: b.on, spins: b.busy }}
      title={b.label}
      aria-label={b.label}
      aria-pressed={b.on}
      disabled={b.disabled}
      onClick={(e) => b.run(e)}
    >
      <Icon name={b.icon} size={14} />
    </button>
  );
  const under = (e: { currentTarget: HTMLElement }, items: MenuEntry[]) => {
    const b = e.currentTarget.getBoundingClientRect();
    openContextMenu(b.left, b.bottom + 2, items);
  };
  const loading = () => (projects() ?? []).some((p) => loadingBuilds[p.root]);

  return (
    <div class="build-tools">
      <div class="build-bar" role="toolbar" aria-label="Maven and Gradle">
        <Button
          icon="reload"
          label="Load all projects again"
          busy={loading()}
          disabled={loading()}
          run={(e) =>
            under(e, [
              {
                label: "Load changes of all projects",
                icon: "reload",
                run: () => void reload(false),
              },
              {
                label: "Read everything again",
                about: "Also the dependencies and tasks",
                run: () => void reload(true),
              },
            ])
          }
        />
        <Button
          icon="arrowDown"
          label="Fetch the sources of the libraries"
          busy={fetching()}
          disabled={fetching() || !projects()?.length}
          run={(e) =>
            under(e, [
              { label: "Fetch sources", run: () => void sources(false) },
              { label: "Fetch sources and documentation", run: () => void sources(true) },
            ])
          }
        />
        <span class="build-gap" />
        <Button
          icon="play"
          label="Run what is chosen"
          disabled={!picked().length}
          run={() => runRows(picked())}
        />
        <Button
          icon="command"
          label="Run a goal or task…"
          disabled={!projects()?.length}
          run={() => {
            const r = rows().find((x) => x.id === at()) ?? rows()[0];
            void askGoals(
              r?.project ? { root: r.project.root, module: where(r).module } : undefined,
            );
          }}
        />
        <span class="build-gap" />
        <Button
          icon="offline"
          label={offline() ? "Work with the network again" : "Work offline"}
          on={offline()}
          disabled={!tools().length || tools().every((t) => locked().includes(OFFLINE[t]))}
          run={() => void goOffline(!offline())}
        />
        <Button
          icon="flask"
          label={skipTests() ? "Run tests again" : "Skip tests"}
          on={skipTests()}
          run={() => setSkipTests(!skipTests())}
        />
        <Button
          icon="warning"
          label={clashes() ? "Show all dependencies" : "Show only dependencies with a conflict"}
          on={clashes()}
          run={() => setClashes(!clashes())}
        />
        <span class="grow" />
        <Button icon="fold" label="Close all" run={() => setOpen(new Set())} />
        <Button
          icon="settings"
          label="Settings of Maven and Gradle"
          run={() => openSettings("Build tools")}
        />
      </div>
      <div class="build-find">
        <Icon name="search" size={13} />
        <input
          class="input grow"
          value={words()}
          placeholder="Find a goal, task or library"
          aria-label="Find a goal, task or library"
          onInput={(e) => setWords(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && words()) {
              e.stopPropagation();
              setWords("");
            } else if (e.key === "ArrowDown") list?.focus();
          }}
        />
      </div>
      <Switch>
        <Match when={rows().length}>
          <VirtualList
            items={rows()}
            rowHeight={ROW}
            class="grow build-tree"
            role="tree"
            label="Maven and Gradle projects"
            multi
            ref={(e) => {
              list = e;
            }}
            onKeyDown={keys}
          >
            {(r) => (
              // biome-ignore lint/a11y/useKeyWithClickEvents lint/a11y/useFocusableInteractive: the list has the keyboard and moves its active row
              <div
                role="treeitem"
                aria-level={r.depth + 1}
                aria-expanded={r.open}
                aria-selected={chosen().has(r.id)}
                class="row build-row"
                classList={{ on: chosen().has(r.id), off: r.off, head: r.depth === 0 }}
                style={{ "--depth": r.depth }}
                title={[r.text, r.about ?? r.note].filter(Boolean).join("\n")}
                onClick={(e) => {
                  choose(r, e);
                  if (r.profile || r.act) act(r);
                }}
                onDblClick={() => (r.goals ? act(r) : flip(r))}
                onContextMenu={(e) => menuAt(e, r)}
              >
                <button
                  type="button"
                  tabIndex={-1}
                  class="build-twisty"
                  classList={{ none: r.open === undefined }}
                  aria-label={r.open ? "Close" : "Open"}
                  onClick={(e) => {
                    e.stopPropagation();
                    setAt(r.id);
                    flip(r);
                  }}
                  onDblClick={(e) => e.stopPropagation()}
                >
                  <Icon name="chevron" size={11} class={r.open ? "" : "rot"} />
                </button>
                <Show
                  when={r.profile}
                  fallback={
                    <Show when={r.icon || r.busy}>
                      <span class={`build-sign ${r.tone ?? ""}`} classList={{ spins: r.busy }}>
                        <Icon name={r.busy ? "reload" : (r.icon ?? "box")} size={14} />
                      </span>
                    </Show>
                  }
                >
                  {(p) => (
                    <span
                      class="build-tick"
                      classList={{ on: p().state !== "off", quiet: p().state === "default" }}
                    >
                      <Show when={p().state !== "off"}>
                        <Icon name="check" size={11} />
                      </Show>
                    </span>
                  )}
                </Show>
                <span class="build-text">{r.text}</span>
                <Show when={r.note}>
                  <span class="meta truncate">{r.note}</span>
                </Show>
                <Show when={r.mark}>
                  {(m) => <span class={`build-mark meta ${m().tone}`}>{m().text}</span>}
                </Show>
                <Show when={r.depth === 0 && running().has(r.id)}>
                  <span class="build-live" title="A build runs" />
                </Show>
              </div>
            )}
          </VirtualList>
        </Match>
        <Match when={projects.error}>
          <div class="view-empty">{message(projects.error)}</div>
        </Match>
        <Match when={projects.loading}>
          <div class="view-empty">Reading the build files…</div>
        </Match>
        <Match when={words().trim()}>
          <div class="view-empty">Nothing fits “{words().trim()}”.</div>
        </Match>
        <Match when={true}>
          <div class="view-empty">No Maven or Gradle project is in the open folder.</div>
        </Match>
      </Switch>
      <For
        each={(projects() ?? [])
          .flatMap((p) => p.notes.filter((n) => n.startsWith("module skipped")))
          .slice(0, 2)}
      >
        {(n) => <p class="build-note meta">{n}</p>}
      </For>
    </div>
  );
}
