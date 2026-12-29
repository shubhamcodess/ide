/**
 * Run settings, repository by repository: what is started and with what, as
 * IntelliJ's "Run/Debug Configurations". Secrets go to the keychain and are
 * never shown again.
 */

import { createEffect, createMemo, createSignal, For, type JSX, on, Show } from "solid-js";
import { createStore, unwrap } from "solid-js/store";
import { askConfirm } from "../core/confirm";
import { renamedIn } from "../core/groups";
import { inFolder, setViewProps, ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { locked, savePref } from "../core/prefs";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import {
  alive,
  buildProfile,
  type Config,
  candidates,
  configs,
  configsOf,
  freeName,
  message,
  type Profile,
  pick,
  pickedFor,
  profileFor,
  profileOf,
  refreshRuns,
  repoHere,
  repoName,
  runningOf,
  saveProfile,
  start,
  startCovered,
} from "../core/running";
import {
  loadTemplates,
  SORTS,
  type Sort,
  shelves,
  sortOf,
  TEMPLATES,
  templateOf,
  templates,
  withTemplate,
} from "../core/runOptions";
import { keep, varsOf } from "../core/startValues";
import { has } from "../core/wild";
import { copyText } from "../editor/gitActions";
import { line, words } from "../editor/words";
import { Icon } from "../kit/icons";
import { type Option, Select } from "../kit/Select";
import { askName } from "./newFile";
import type { ViewProps } from "./registry";
import { type Around, type EditForm, type Form, RunForm } from "./runForm";
import { SharedValues } from "./sharedValues";
import { StartValuesOf } from "./startValues";
import "./runConfigs.css";

const ACTIVE = "spring.profiles.active";

const blank = { was: "", run: "", template: false };
export const formOf = (p: Profile, run: string): Form => ({
  ...blank,
  was: run ? p.name : "",
  run,
  profile: p,
  args: line(p.args),
  vm: line([
    ...p.vm_args,
    ...Object.entries(p.props)
      .filter(([k]) => k !== ACTIVE)
      .map(([k, v]) => `-D${k}=${v}`),
  ]),
  goals: line(p.goals ?? []),
  before: (p.before ?? []).map(line).join("\n"),
  vars: varsOf(p.env, p.secret_env),
  active: p.props[ACTIVE] ?? "",
  port: String(p.ports.find((x) => x.name === "http")?.fixed ?? ""),
  after: p.depends_on.join(", "),
  cover: (p.cover ?? []).join(", "),
});
/** The profile that a form stands for; the environment is put in when it is kept. */
export function profileFrom(f: Form): Profile {
  const p: Profile = structuredClone(unwrap(f.profile));
  const list = (v: string) =>
    v
      .split(",")
      .map((x) => x.trim())
      .filter(Boolean);
  p.name = p.name.trim();
  p.args = words(f.args);
  p.vm_args = words(f.vm);
  p.props = f.active.trim() ? { [ACTIVE]: f.active.trim() } : {};
  p.goals = p.kind === "build" ? words(f.goals) : [];
  p.before = f.before
    .split("\n")
    .map(words)
    .filter((w) => w.length);
  p.cover = list(f.cover);
  p.depends_on = list(f.after);
  if (p.kind !== "tests" && p.kind !== "build") {
    const others = p.ports.filter((x) => x.name !== "http");
    const port = Number(f.port);
    if (f.port && !(Number.isInteger(port) && port > 0 && port < 65536))
      throw new Error("The port is a number from 1 to 65535.");
    p.ports =
      p.kind === "spring_boot" || f.port
        ? [f.port ? { name: "http", fixed: port } : { name: "http", own: true }, ...others]
        : others;
  }
  for (const k of ["main", "module", "method", "cwd", "folder"] as const)
    p[k] = p[k]?.trim() || null;
  return p;
}

const NONE = { main: "", kind: "main" as const, file: "", line: 0, suggested_name: "" };

/** Where a value is in the keychain: small letters only, as every key there. */
const secretKey = (run: string, name: string) =>
  `run/${run}/${name}`.toLowerCase().replace(/[^a-z0-9._/-]/g, "_");

export function RunConfigs(props: ViewProps) {
  const root = () => props.view.props?.root || repoHere()?.root || configs()[0]?.root || "";
  const chosen = () => props.view.props?.run ?? "";
  /** The folder whose shared values are open, instead of a run setting. */
  const shared = () => props.view.props?.shared ?? "";
  const values = () => props.view.props?.show === "values" && !shared();
  const [version, setVersion] = createSignal(0);
  const [form, setForm] = createStore<{ at: Form | null }>({ at: null });
  const [dirty, setDirty] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  /** Fields asked for in "Modify options", which are empty still. */
  const [asked, setAsked] = createSignal<string[]>([]);
  /** The setting is a file of the repository, too: whether it is to be, and what it says. */
  const [inRepo, setInRepo] = createSignal(false);
  const [theirs, setTheirs] = createSignal<{ file: string; toml: string; other: boolean } | null>(
    null,
  );
  const [closed, setClosed] = createSignal<string[]>([]);
  const [offers, setOffers] = createSignal<{ title: string; from: string }[]>([]);
  void refreshRuns().catch((e) => setError(message(e)));
  const [jdks, setJdks] = createSignal<{ version: string; major: number; vendor?: string }[]>([]);
  call<{ jdks: { version: string; major: number; vendor?: string }[] }>("run.jdks", {}, 30_000)
    .then((r) => setJdks(r.jdks))
    .catch(() => undefined);
  /** What the repository has to choose from, read once for each. */
  const [around, { refetch: lookAgain }] = createRead(
    () => root() || null,
    (r) => call<Around>("run.detect", { root: r }, 60_000),
  );
  const javas = (): Option[] => {
    const newest = new Map<number, { version: string; vendor?: string }>();
    for (const j of jdks()) {
      const was = newest.get(j.major);
      if (!was || j.version.localeCompare(was.version, undefined, { numeric: true }) > 0)
        newest.set(j.major, j);
    }
    const now = form.at?.profile.runtime;
    const list = [...newest]
      .sort((a, b) => b[0] - a[0])
      .map(([major, j]) => ({
        value: String(major),
        label: `Java ${major}`,
        meta: [j.version, j.vendor].filter(Boolean).join(", "),
      }));
    return [
      { value: "repo", label: "What the repository asks for" },
      { value: "", label: "Newest here", meta: "uses the least memory" },
      ...list,
      // One that is set but gone is said, not lost.
      ...(now && now !== "repo" && !list.some((j) => j.value === now)
        ? [{ value: now, label: `Java ${now}`, meta: "not on this computer" }]
        : []),
    ];
  };

  const fileOf = (name: string) => `.run/${name}.run.toml`;
  /** Whether the repository has this setting, and says the same. */
  const lookAtFile = async (run: string, name: string) => {
    const at = root();
    const file = fileOf(name);
    const [f, mine] = await Promise.all([
      call<{ text: string }>("file.read", { root: at, path: file }).catch(() => null),
      call<{ toml: string }>("run.profile.export", { run }).catch(() => null),
    ]);
    if (form.at?.run !== run) return;
    setInRepo(!!f);
    setTheirs(f && { file, toml: f.text, other: !!mine && f.text.trim() !== mine.toml.trim() });
  };
  const writeFile = async (run: string, name: string) => {
    const { toml } = await call<{ toml: string }>("run.profile.export", { run });
    const at = { root: root(), path: fileOf(name), text: toml };
    const there = await call("file.info", { root: at.root, path: at.path }).catch(() => null);
    await call(there ? "file.write" : "file.create", at);
  };
  /** Takes what the repository says; secrets stay as they are here. */
  const takeTheirs = async () => {
    const f = form.at;
    const t = theirs();
    if (!f?.run || !t) return;
    try {
      const { secret_env } = f.profile;
      const r = await call<{ run: string }>("run.profile.import", {
        toml: t.toml,
        root: root(),
        ws: f.profile.ws ?? "",
        overwrite: true,
      });
      const p = await profileOf(r);
      const c = await saveProfile({ ...p, secret_env: { ...secret_env, ...p.secret_env } });
      setForm("at", formOf(await profileOf(c), c.run));
      setDirty(false);
      await lookAtFile(c.run, c.name);
    } catch (e) {
      setError(message(e));
    }
  };
  const openTemplate = async (kind: Sort) => {
    if (!(await leave())) return;
    const p = withTemplate({ ...profileFor(root(), NONE), kind, name: "" });
    setForm("at", { ...formOf(p, ""), template: true });
    setDirty(false);
    setError("");
    setAsked([]);
    if (shared()) go("");
  };
  const templateMenu = (e: MouseEvent) => {
    const { left, bottom } = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openContextMenu(left, bottom + 4, [
      { label: "New ones begin with", heading: true },
      ...SORTS.map((x) => ({
        label: x.label,
        icon: x.icon,
        meta: templates()[x.id] ? "changed" : undefined,
        run: () => void openTemplate(x.id),
      })),
    ]);
  };
  const saveTemplate = async (f: Form) => {
    const p = profileFrom(f);
    p.env = Object.fromEntries(f.vars.filter((v) => v.name).map((v) => [v.name, v.value]));
    const next = { ...templates(), [sortOf(p.kind)]: templateOf(p) };
    if (!(await savePref(TEMPLATES, next))) return;
    loadTemplates(next);
    setDirty(false);
  };

  const go = (run: string, at = root(), show = "") =>
    setViewProps(props.view.id, { root: at, run, show, shared: "", group: "" });
  const openShared = async (folder: string) => {
    const lost = dirty() && !shared();
    if (!(await leave())) return;
    if (lost) {
      const run = form.at?.run;
      setForm("at", run ? formOf(await profileOf({ run }), run) : null);
    }
    setDirty(false);
    setViewProps(props.view.id, { root: root(), run: form.at?.run || chosen(), shared: folder });
  };
  /** Folders that can share values: the repository, and the open folder around it. */
  const folders = () => {
    const open = ws()?.root ?? "";
    return [...new Set([root(), inFolder(root()) ? open : "", shared()].filter(Boolean))];
  };
  const leave = async () =>
    !dirty() ||
    (await askConfirm({
      title: "Leave without saving?",
      body: "What was changed in this run setting is lost.",
      action: "Leave",
    }));

  createEffect(
    on([root, chosen, () => configsOf(root()).length], async ([r, run]) => {
      // While one is saved the list changes under it: what is open stays open.
      if (busy() || (form.at?.run === run && run)) return;
      if (!run) {
        const first = pickedFor(r);
        if (first && !form.at) go(first.run);
        else if (form.at?.run) setForm("at", null);
        return;
      }
      try {
        const p = await profileOf({ run });
        setForm("at", formOf(p, run));
        setDirty(false);
        setError("");
        setAsked([]);
        setInRepo(false);
        setTheirs(null);
        void lookAtFile(run, p.name);
      } catch (e) {
        setForm("at", null);
        setError(message(e));
      }
    }),
  );
  createEffect(
    on(root, (r) => {
      setOffers([]);
      if (!r) return;
      call<{ found: { title: string; from: string }[] }>("run.ides", { root: r }, 60_000)
        .then((x) => root() === r && setOffers(x.found))
        .catch(() => undefined);
    }),
  );
  /** Those not taken over yet. */
  const offered = createMemo(() => {
    const have = new Set(configsOf(root()).map((c) => c.name));
    return offers().filter((o) => !have.has(freeName(o.title, o.title)));
  });

  const edit: EditForm = (key, value) => {
    setForm("at", key as never, value as never);
    setDirty(true);
  };
  const field = <K extends keyof Profile>(key: K, value: Profile[K]) => {
    setForm("at", "profile", key as never, value as never);
    setDirty(true);
  };

  const save = async (): Promise<Config | null> => {
    const f = form.at;
    if (!f) return null;
    // Of this setting; what is read meanwhile may belong to another.
    const shareIt = inRepo();
    const old = f.run ? theirs()?.file : undefined;
    setBusy(true);
    setError("");
    try {
      if (f.template) {
        await saveTemplate(f);
        return null;
      }
      const p = profileFrom(f);
      if (f.was !== p.name && configs().some((c) => c.name === p.name))
        throw new Error(`${p.name} is taken by another run setting.`);
      // A new value has the key of this setting: a copy must not change the other's.
      const kept = await keep(
        f.vars.map((v) => (v.value ? { ...v, kept: "" } : v)),
        (name) => secretKey(p.name, name),
      );
      p.env = kept.plain;
      p.secret_env = kept.secret;
      const c = await saveProfile(p);
      // A new name is a new setting: the old one goes, and its place is kept.
      if (f.was && f.was !== p.name) {
        await renamedIn(f.was, p.name);
        await call("run.profile.remove", { run: f.run });
        await refreshRuns();
      }
      if (old && (!shareIt || old !== fileOf(p.name)))
        await call("file.delete", { root: c.root, path: old });
      if (shareIt) await writeFile(c.run, p.name);
      setForm("at", formOf(await profileOf(c), c.run));
      setDirty(false);
      void lookAtFile(c.run, c.name);
      setVersion((n) => n + 1);
      go(c.run, c.root);
      return c;
    } catch (e) {
      setError(message(e));
      return null;
    } finally {
      setBusy(false);
    }
  };
  /** As it was when it was last kept. */
  const revert = async () => {
    const f = form.at;
    if (!f) return;
    setError("");
    setAsked([]);
    if (f.template) {
      setDirty(false);
      return openTemplate(sortOf(f.profile.kind));
    }
    if (!f.run) {
      setForm("at", null);
      setDirty(false);
      return go(configsOf(root())[0]?.run ?? "");
    }
    setForm("at", formOf(await profileOf({ run: f.run }), f.run));
    setDirty(false);
    setInRepo(!!theirs());
  };
  const run = async (debug: boolean) => {
    const f = form.at;
    const c = dirty() ? await save() : configs().find((x) => x.run === f?.run);
    if (c) void start(c, debug);
  };
  const add = async (p: Profile) => {
    if (!(await leave())) return;
    if (shared()) go("");
    setForm("at", formOf(p, ""));
    setDirty(true);
    setError("");
    setAsked([]);
    setInRepo(false);
    setTheirs(null);
  };
  const addMenu = async (e: MouseEvent) => {
    const { left, bottom } = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const r = root();
    const found = await candidates(r).catch(() => []);
    openContextMenu(left, bottom + 4, [
      { label: "Applications found here", heading: true },
      ...found.map((c) => ({
        label: c.main.split(".").pop() ?? c.main,
        meta: c.module ?? undefined,
        run: () => void add(profileFor(r, c)),
      })),
      {
        label: "Another class…",
        run: () => void add({ ...profileFor(r, NONE), name: freeName("application") }),
      },
      "-",
      {
        label: "One test or test class",
        run: () =>
          void add(withTemplate({ ...profileFor(r, NONE), kind: "tests", name: freeName("test") })),
      },
      {
        label: "For every test of this repository",
        run: () =>
          void add(
            withTemplate({
              ...profileFor(r, NONE),
              kind: "tests",
              name: freeName(`${repoName(r)}-tests`),
            }),
          ),
      },
      "-",
      {
        label: "Goals or tasks of Maven or Gradle",
        icon: "hammer",
        run: () =>
          void add(
            withTemplate(
              buildProfile({ name: freeName(`${repoName(r)}-build`), root: r, goals: [] }),
            ),
          ),
      },
    ]);
  };
  const copy = () => {
    const f = form.at;
    if (f) {
      const p = structuredClone(unwrap(f.profile));
      void add({ ...p, name: freeName(p.name) });
    }
  };
  const remove = async () => {
    const f = form.at;
    if (!f) return;
    if (f.run) {
      const yes = await askConfirm({
        title: `Delete ${f.was}?`,
        body: `The run setting is taken away. An application it started goes on.${theirs() ? ` ${theirs()?.file} stays in the repository.` : ""}`,
        action: "Delete",
      });
      if (!yes) return;
      await call("run.profile.remove", { run: f.run });
      await refreshRuns();
    }
    setForm("at", null);
    setDirty(false);
    go(configsOf(root())[0]?.run ?? "");
  };
  const command = async () => {
    const f = form.at;
    if (!f?.run) return;
    try {
      const r = await call<{ command: string[]; cwd: string }>("run.plan", { run: f.run }, 120_000);
      void copyText(
        `cd ${line([r.cwd])} && ${line(r.command)}`,
        "Command copied, without the secrets",
      );
    } catch (e) {
      setError(message(e));
    }
  };
  const moreMenu = (e: MouseEvent) => {
    const { left, bottom } = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const f = form.at;
    const c = configs().find((x) => x.run === f?.run);
    openContextMenu(left, bottom + 3, [
      { label: "Use in the top bar", disabled: !c, run: () => c && pick(c) },
      ...(f?.profile.kind === "tests"
        ? [
            {
              label: "Run with coverage",
              disabled: !c || dirty(),
              reason: "Save it first",
              run: () => c && void startCovered(c),
            },
          ]
        : []),
      { label: "Copy this setting", run: copy },
      {
        label: "Copy the command it starts",
        disabled: !c || dirty() || f?.profile.kind === "tests",
        reason: "Save it first",
        run: () => void command(),
      },
      "-",
      { label: f?.run ? "Delete…" : "Discard", danger: true, run: () => void remove() },
    ]);
  };
  const takeOver = async (titles: string[]) => {
    setBusy(true);
    try {
      const r = await call<{ saved: { run: string }[] }>(
        "run.adopt",
        { root: root(), titles },
        60_000,
      );
      await refreshRuns();
      setOffers((l) => l.filter((o) => !titles.includes(o.title)));
      notify({ kind: "success", text: `${r.saved.length} run settings were taken over.` });
      if (r.saved[0]?.run) go(r.saved[0].run);
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };
  const repos = createMemo(() => [
    ...new Set([root(), repoHere()?.root ?? "", ...configs().map((c) => c.root)].filter(Boolean)),
  ]);
  const chooseRepo = () =>
    openPicker({
      title: "Run settings of a repository",
      placeholder: "Repository",
      items: (q) =>
        repos()
          .filter((r) => has(repoName(r).toLowerCase(), q.toLowerCase()))
          .map((r) => ({
            id: r,
            label: repoName(r),
            description: `${configsOf(r).length}`,
            icon: "folder",
            run: async () => {
              if (!(await leave())) return;
              setForm("at", null);
              setDirty(false);
              go("", r);
            },
          })),
    });

  const Row = (p: { label: string; hint?: string; children: JSX.Element }) => (
    <div class="signin-row">
      <span class="fg2 signin-label">{p.label}</span>
      <div class="grow">
        {p.children}
        <Show when={p.hint}>
          <p class="meta">{p.hint}</p>
        </Show>
      </div>
    </div>
  );
  /** To a folder of the list, from the menu of a row. */
  const moveTo = async (c: Config, folder: string | null) => {
    try {
      await saveProfile({ ...(await profileOf(c)), folder });
      if (form.at?.run === c.run) setForm("at", "profile", "folder", folder);
    } catch (e) {
      setError(message(e));
    }
  };
  const rowMenu = (e: MouseEvent, c: Config) => {
    e.preventDefault();
    const folders = [...new Set(configs().flatMap((x) => (x.folder ? [x.folder] : [])))].sort();
    openContextMenu(e.clientX, e.clientY, [
      { label: "Run", icon: "play", run: () => void start(c) },
      ...(c.kind === "build"
        ? []
        : [{ label: "Debug", icon: "bug" as const, run: () => void start(c, true) }]),
      "-",
      { label: "Use in the top bar", run: () => pick(c) },
      {
        label: "Copy this setting",
        icon: "copy",
        run: async () => void add({ ...(await profileOf(c)), name: freeName(c.name) }),
      },
      "-",
      { label: "Folder", heading: true },
      ...folders.map((f) => ({
        label: f,
        checked: c.folder === f,
        run: () => void moveTo(c, c.folder === f ? null : f),
      })),
      {
        label: "New folder…",
        run: () => askName("Folder for run settings", "", "Move to", (n) => moveTo(c, n)),
      },
    ]);
  };
  const open = async (c: Config) => {
    if (form.at?.run === c.run && !shared()) return;
    if (!(await leave())) return;
    setDirty(false);
    if (form.at?.run !== c.run) setForm("at", null);
    go(c.run, c.root, values() ? "values" : "");
  };
  const toggle = (id: string) =>
    setClosed((l) => (l.includes(id) ? l.filter((x) => x !== id) : [...l, id]));
  const Line = (p: { c: Config; deep: boolean }) => {
    const on = () => form.at?.run === p.c.run && !shared();
    return (
      <button
        type="button"
        role="option"
        aria-selected={on()}
        class="row rs-row"
        classList={{ on: on(), deep: p.deep }}
        onClick={() => void open(p.c)}
        onContextMenu={(e) => rowMenu(e, p.c)}
      >
        <span class="truncate grow">{p.c.name}</span>
        <Show when={on() && dirty()}>
          <span class="rs-dot changed" title="Not saved yet" />
        </Show>
        <Show when={alive(runningOf(p.c))}>
          <span class="rs-dot" title="Running" />
        </Show>
      </button>
    );
  };
  /** Up and down go through the rows, as in every list. */
  const arrows = (e: KeyboardEvent & { currentTarget: HTMLElement }) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const rows = [...e.currentTarget.querySelectorAll<HTMLElement>("button.row")];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    const next = rows[at + (e.key === "ArrowDown" ? 1 : -1)];
    if (!next) return;
    e.preventDefault();
    next.focus();
  };

  return (
    <div class="run-configs">
      <aside class="run-configs-list">
        <div class="hier-head">
          <button type="button" class="btn ghost run-pick grow" onClick={chooseRepo}>
            <Icon name="folder" size={14} />
            <span class="truncate">{repoName(root()) || "Choose a repository"}</span>
            <Icon name="chevron" size={12} />
          </button>
        </div>
        <div class="rs-tools">
          <button
            type="button"
            class="icon-btn"
            title="Add"
            aria-label="Add a run setting"
            disabled={!root()}
            onClick={(e) => void addMenu(e)}
          >
            <Icon name="plus" size={14} />
          </button>
          <button
            type="button"
            class="icon-btn"
            title="Copy"
            aria-label="Copy this run setting"
            disabled={!form.at?.run || !!shared()}
            onClick={copy}
          >
            <Icon name="copy" size={14} />
          </button>
          <button
            type="button"
            class="icon-btn"
            title="Delete"
            aria-label="Delete this run setting"
            disabled={!form.at?.run || !!shared()}
            onClick={() => void remove()}
          >
            <Icon name="trash" size={14} />
          </button>
          <span class="grow" />
          <button type="button" class="btn ghost sm" onClick={templateMenu}>
            Templates
            <Icon name="chevron" size={11} />
          </button>
        </div>
        <Show when={root()}>
          <button
            type="button"
            class="row run-shared"
            classList={{ on: !!shared() }}
            title="Variables and properties for every application here"
            onClick={() => void openShared(root())}
          >
            <Icon name="layers" size={13} />
            <span class="truncate grow">Shared values</span>
          </button>
        </Show>
        <div
          class="scroll"
          role="listbox"
          aria-label="Run settings"
          tabindex={-1}
          onKeyDown={arrows}
        >
          <Show when={form.at && !form.at.run && !form.at.template && !shared() && form.at}>
            {(f) => (
              <div class="row rs-row rs-new on" role="option" aria-selected="true" tabindex={-1}>
                <span class="truncate grow">{f().profile.name || "New"}</span>
                <span class="meta">new</span>
              </div>
            )}
          </Show>
          <For each={SORTS}>
            {(sort) => {
              const mine = () => configsOf(root()).filter((c) => sortOf(c.kind) === sort.id);
              return (
                <Show when={mine().length}>
                  <button
                    type="button"
                    class="row rs-sort"
                    aria-expanded={!closed().includes(sort.id)}
                    onClick={() => toggle(sort.id)}
                  >
                    <Icon
                      name="chevron"
                      size={11}
                      class={closed().includes(sort.id) ? "rs-shut" : undefined}
                    />
                    <Icon name={sort.icon} size={13} />
                    <span class="truncate grow">{sort.label}</span>
                    <span class="meta">{mine().length}</span>
                  </button>
                  <Show when={!closed().includes(sort.id)}>
                    <For each={shelves(mine())}>
                      {(shelf) => {
                        const id = `${sort.id}/${shelf.folder}`;
                        return (
                          <>
                            <Show when={shelf.folder}>
                              <button
                                type="button"
                                class="row rs-row"
                                aria-expanded={!closed().includes(id)}
                                onClick={() => toggle(id)}
                              >
                                <Icon name="folder" size={13} />
                                <span class="truncate grow">{shelf.folder}</span>
                              </button>
                            </Show>
                            <Show when={!shelf.folder || !closed().includes(id)}>
                              <For each={shelf.items}>
                                {(c) => <Line c={c} deep={!!shelf.folder} />}
                              </For>
                            </Show>
                          </>
                        );
                      }}
                    </For>
                  </Show>
                </Show>
              );
            }}
          </For>
          <Show when={offered().length}>
            <div class="run-offers">
              <p class="meta">
                {offered().length} more, made in{" "}
                {[...new Set(offered().map((o) => o.from))].join(" and ")}
              </p>
              <For each={offered()}>
                {(o) => (
                  <button
                    type="button"
                    class="row"
                    disabled={busy()}
                    title={`Take over ${o.title}`}
                    onClick={() => void takeOver([o.title])}
                  >
                    <Icon name="plus" size={13} />
                    <span class="truncate grow">{o.title}</span>
                  </button>
                )}
              </For>
              <Show when={offered().length > 1}>
                <button
                  type="button"
                  class="btn sm"
                  disabled={busy()}
                  onClick={() => void takeOver(offered().map((o) => o.title))}
                >
                  Take over all
                </button>
              </Show>
            </div>
          </Show>
        </div>
      </aside>
      <Show when={shared()}>
        <div class="run-form">
          <div class="scroll org-form">
            <h3>Shared values</h3>
            <Row
              label="For"
              hint="Every application in the folder starts with them. What a run setting or its group says counts more. Tests do not get them."
            >
              <Select
                label="Folder"
                value={shared()}
                options={folders().map((f) => ({
                  value: f,
                  label: `Everything in ${repoName(f)}`,
                  meta: f === root() ? "this repository" : "the open folder",
                }))}
                onChange={(f) => void openShared(f)}
              />
            </Row>
            <SharedValues
              scope="folder"
              name={shared()}
              root={root()}
              files={around()?.env_files}
              dirty={setDirty}
              saved={() => setVersion((n) => n + 1)}
            />
          </div>
        </div>
      </Show>
      <Show
        when={!shared() && form.at}
        fallback={
          shared() ? null : (
            <div class="view-empty">
              {error() ||
                (root()
                  ? "Add a run setting with +."
                  : "Open a file of a Java or Kotlin repository first.")}
            </div>
          )
        }
      >
        {(f) => {
          const p = () => f().profile;
          const plain = () => p().kind === "tests" || p().kind === "build" || f().template;
          const badName = () =>
            !f().template && !/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(p().name.trim());
          return (
            <form
              class="run-form rs"
              onSubmit={(e) => {
                e.preventDefault();
                void save();
              }}
              onKeyDown={(e) => {
                if (e.altKey && e.code === "KeyM") {
                  e.preventDefault();
                  e.currentTarget.querySelector<HTMLElement>("[data-modify]")?.click();
                }
              }}
            >
              <header class="rs-top">
                <Show
                  when={!f().template}
                  fallback={
                    <div class="grow">
                      <h2>New settings: {SORTS.find((x) => x.id === sortOf(p().kind))?.label}</h2>
                      <p class="meta">
                        {locked().includes(TEMPLATES)
                          ? "Set by your organisation."
                          : "What is said here is filled in when one is added. Those that are there stay as they are."}
                      </p>
                    </div>
                  }
                >
                  <label class="rs-name">
                    <span class="rs-label">Name</span>
                    <input
                      class="input"
                      value={p().name}
                      aria-label="Name"
                      aria-invalid={badName()}
                      spellcheck={false}
                      onInput={(e) => field("name", e.currentTarget.value)}
                    />
                  </label>
                  <label
                    class="run-check"
                    title={`Kept as ${fileOf(p().name)}, without the secrets. Commit it to share it.`}
                  >
                    <input
                      type="checkbox"
                      checked={inRepo()}
                      onChange={(e) => {
                        setInRepo(e.currentTarget.checked);
                        setDirty(true);
                      }}
                    />
                    <span>Keep in the repository</span>
                  </label>
                </Show>
              </header>
              <Show when={badName() && p().name}>
                <p class="rs-note bad">A name has letters, digits, dots and dashes; no spaces.</p>
              </Show>
              <Show when={theirs()?.other && !dirty()}>
                <div class="rs-note">
                  <span class="grow">{theirs()?.file} says something else.</span>
                  <button type="button" class="btn sm" onClick={() => void takeTheirs()}>
                    Take it over
                  </button>
                  <button
                    type="button"
                    class="btn ghost sm"
                    onClick={() =>
                      void writeFile(f().run, p().name)
                        .then(() => lookAtFile(f().run, p().name))
                        .catch((e) => setError(message(e)))
                    }
                  >
                    Write mine
                  </button>
                </div>
              </Show>
              <Show when={f().run && !plain()}>
                <div class="git-tabs rs-tabs" role="tablist" aria-label="What is shown">
                  <button
                    type="button"
                    role="tab"
                    classList={{ on: !values() }}
                    aria-selected={!values()}
                    onClick={() => go(f().run)}
                  >
                    Settings
                  </button>
                  <button
                    type="button"
                    role="tab"
                    classList={{ on: values() }}
                    aria-selected={values()}
                    onClick={() => go(f().run, root(), "values")}
                  >
                    What it starts with
                  </button>
                  <Show when={values() && dirty()}>
                    <span class="meta">Without what is not saved yet</span>
                  </Show>
                </div>
              </Show>
              <Show when={values() && !plain() && configs().find((c) => c.run === f().run)}>
                {(c) => (
                  <StartValuesOf
                    config={c()}
                    group={props.view.props?.group}
                    version={version()}
                    editSetting={() => go(f().run)}
                    editFolder={(at) => void openShared(at)}
                  />
                )}
              </Show>
              <Show when={!values() || plain() || !f().run}>
                <div class="scroll rs-body">
                  <RunForm
                    form={f()}
                    root={root()}
                    javas={javas()}
                    around={around()}
                    lookAgain={lookAgain}
                    asked={asked()}
                    ask={(id, on) => setAsked((l) => (on ? [...l, id] : l.filter((x) => x !== id)))}
                    edit={edit}
                    field={field}
                    changeVar={(i, change) => {
                      setForm("at", "vars", i, change);
                      setDirty(true);
                    }}
                  />
                </div>
              </Show>
              <Show when={error()}>
                <pre class="run-failure selectable">{error()}</pre>
              </Show>
              <footer class="run-form-end">
                <Show when={!f().template}>
                  <button
                    type="button"
                    class="btn"
                    disabled={busy()}
                    onClick={() => void run(false)}
                  >
                    <Icon name="play" size={13} class="go" /> Run
                  </button>
                  <Show when={p().kind !== "build"}>
                    <button
                      type="button"
                      class="btn"
                      disabled={busy()}
                      onClick={() => void run(true)}
                    >
                      <Icon name="bug" size={13} class="go" /> Debug
                    </button>
                  </Show>
                  <button
                    type="button"
                    class="icon-btn"
                    title="More"
                    aria-label="More"
                    onClick={moreMenu}
                  >
                    <Icon name="more" size={14} />
                  </button>
                </Show>
                <span class="grow" />
                <Show when={dirty()}>
                  <button type="button" class="btn ghost" disabled={busy()} onClick={revert}>
                    {f().run || f().template ? "Revert" : "Discard"}
                  </button>
                </Show>
                <button
                  type="submit"
                  class="btn primary"
                  disabled={busy() || !dirty() || (f().template && locked().includes(TEMPLATES))}
                >
                  Save
                </button>
              </footer>
            </form>
          );
        }}
      </Show>
    </div>
  );
}
