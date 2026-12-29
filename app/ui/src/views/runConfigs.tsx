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
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import {
  type Candidate,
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
  saveProfile,
  start,
  startCovered,
} from "../core/running";
import { keep, varsOf } from "../core/startValues";
import { has } from "../core/wild";
import type { Var } from "../editor/envText";
import { copyText } from "../editor/gitActions";
import { Icon } from "../kit/icons";
import { Combo, type Option, Select } from "../kit/Select";
import { EnvEditor } from "./envEditor";
import type { ViewProps } from "./registry";
import { SharedValues } from "./sharedValues";
import { StartValuesOf } from "./startValues";

/** Splits a command line as a shell does, with both kinds of quotes. */
export function words(line: string): string[] {
  const out: string[] = [];
  let word = "";
  let open = false;
  let quote = "";
  for (let i = 0; i < line.length; i++) {
    const c = line[i] ?? "";
    if (quote) {
      if (c === quote) quote = "";
      else if (c === "\\" && quote === '"' && /["\\]/.test(line[i + 1] ?? "")) word += line[++i];
      else word += c;
    } else if (c === '"' || c === "'") {
      quote = c;
      open = true;
    } else if (/\s/.test(c)) {
      if (open || word) out.push(word);
      word = "";
      open = false;
    } else word += c;
  }
  if (open || word) out.push(word);
  return out;
}
export const line = (list: string[]) =>
  list
    .map((w) =>
      w && !/[\s"'\\]/.test(w)
        ? w
        : /^[^"\\]*$/.test(w)
          ? `"${w}"`
          : `"${w.replace(/["\\]/g, "\\$&")}"`,
    )
    .join(" ");

const ACTIVE = "spring.profiles.active";

/** Options people look up again and again. */
const OPTIONS: [string, string][] = [
  ["-Xmx1g", "At most 1 GB of heap"],
  ["-Duser.timezone=UTC", "Time zone"],
  ["-Dfile.encoding=UTF-8", "Text encoding (before Java 18)"],
  ["-ea", "Assertions on"],
  ["-XX:+UseZGC", "Collector with very short pauses"],
  ["-Xlog:gc", "Tell of every garbage collection"],
  ["-XX:+HeapDumpOnOutOfMemoryError", "Heap dump when memory runs out"],
  ["-Djavax.net.debug=ssl:handshake", "Show TLS handshakes"],
  ["-Djava.net.preferIPv4Stack=true", "IPv4 only"],
  ["-Ddebug=true", "Why Spring Boot configured what it did"],
];

interface Form {
  before: string;
  run: string;
  profile: Profile;
  args: string;
  vm: string;
  vars: Var[];
  active: string;
  port: string;
  after: string;
}
const formOf = (p: Profile, run: string): Form => ({
  before: run ? p.name : "",
  run,
  profile: p,
  args: line(p.args),
  // One on each line: that is how they are read and compared.
  vm: [
    ...p.vm_args,
    ...Object.entries(p.props)
      .filter(([k]) => k !== ACTIVE)
      .map(([k, v]) => `-D${k}=${v}`),
  ]
    .map((o) => line([o]))
    .join("\n"),
  vars: varsOf(p.env, p.secret_env),
  active: p.props[ACTIVE] ?? "",
  port: String(p.ports.find((x) => x.name === "http")?.fixed ?? ""),
  after: p.depends_on.join(", "),
});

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
  const [offers, setOffers] = createSignal<{ title: string; from: string }[]>([]);
  void refreshRuns().catch((e) => setError(message(e)));
  const [jdks, setJdks] = createSignal<{ version: string; major: number; vendor?: string }[]>([]);
  call<{ jdks: { version: string; major: number; vendor?: string }[] }>("run.jdks", {}, 30_000)
    .then((r) => setJdks(r.jdks))
    .catch(() => undefined);
  /** What the repository has to choose from, read once for each. */
  interface Around {
    candidates: Candidate[];
    profiles: string[];
    env_files: string[];
  }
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
      if (form.at?.run === run && run) return;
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

  const edit = <K extends keyof Form>(key: K, value: Form[K]) => {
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
    setBusy(true);
    setError("");
    try {
      const p: Profile = structuredClone(unwrap(f.profile));
      p.name = p.name.trim();
      if (f.before !== p.name && configs().some((c) => c.name === p.name))
        throw new Error(`${p.name} is taken by another run setting.`);
      p.args = words(f.args);
      p.vm_args = words(f.vm);
      p.props = f.active.trim() ? { [ACTIVE]: f.active.trim() } : {};
      // A new value has the key of this setting: a copy must not change the other's.
      const kept = await keep(
        f.vars.map((v) => (v.value ? { ...v, kept: "" } : v)),
        (name) => secretKey(p.name, name),
      );
      p.env = kept.plain;
      p.secret_env = kept.secret;
      if (p.kind !== "tests") {
        const others = p.ports.filter((x) => x.name !== "http");
        const port = Number(f.port);
        if (f.port && !(Number.isInteger(port) && port > 0 && port < 65536))
          throw new Error("The port is a number from 1 to 65535.");
        p.ports =
          p.kind === "spring_boot" || f.port
            ? [f.port ? { name: "http", fixed: port } : { name: "http", own: true }, ...others]
            : others;
      }
      p.depends_on = f.after
        .split(",")
        .map((x) => x.trim())
        .filter(Boolean);
      p.main = p.main?.trim() || null;
      p.module = p.module?.trim() || null;
      p.method = p.method?.trim() || null;
      p.cwd = p.cwd?.trim() || null;
      const c = await saveProfile(p);
      // A new name is a new setting: the old one goes, and its place is kept.
      if (f.before && f.before !== p.name) {
        await renamedIn(f.before, p.name);
        await call("run.profile.remove", { run: f.run });
        await refreshRuns();
      }
      setForm("at", formOf(await profileOf(c), c.run));
      setDirty(false);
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
  const run = async (debug: boolean) => {
    const f = form.at;
    const c = dirty() ? await save() : configs().find((x) => x.run === f?.run);
    if (c) void start(c, debug);
  };
  const add = async (p: Profile) => {
    if (!(await leave())) return;
    setForm("at", formOf(p, ""));
    setDirty(true);
    setError("");
  };
  const addMenu = async (e: MouseEvent) => {
    const { left, bottom } = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const r = root();
    const found = await candidates(r).catch(() => []);
    const empty = { main: "", kind: "main" as const, file: "", line: 0, suggested_name: "" };
    openContextMenu(left, bottom + 4, [
      { label: "Applications found here", heading: true },
      ...found.map((c) => ({
        label: c.main.split(".").pop() ?? c.main,
        meta: c.module ?? undefined,
        run: () => void add(profileFor(r, c)),
      })),
      {
        label: "Another class…",
        run: () => void add({ ...profileFor(r, empty), name: freeName("application") }),
      },
      "-",
      {
        label: "One test or test class",
        run: () => void add({ ...profileFor(r, empty), kind: "tests", name: freeName("test") }),
      },
      {
        label: "For every test of this repository",
        run: () =>
          void add({
            ...profileFor(r, empty),
            kind: "tests",
            name: freeName(`${repoName(r)}-tests`),
          }),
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
        title: `Delete ${f.before}?`,
        body: "The run setting is taken away. An application it started goes on.",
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
  const share = async () => {
    const f = form.at;
    if (!f?.run) return;
    try {
      const r = await call<{ toml: string; file_name: string }>("run.profile.export", {
        run: f.run,
      });
      const path = `.run/${r.file_name}`;
      const there = await call<{ hash?: string } | null>("file.info", {
        root: root(),
        path,
      }).catch(() => null);
      if (there) throw new Error(`${path} is there already. Delete it to write it again.`);
      await call("file.create", { root: root(), path, text: r.toml });
      notify({
        kind: "success",
        text: `${path} was written, without the secrets. Commit it to share it.`,
      });
    } catch (e) {
      setError(message(e));
    }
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
      {
        label: "Share as a file of the repository",
        disabled: !c || dirty(),
        reason: "Save it first",
        run: () => void share(),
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
  const Text = (p: {
    label: string;
    value: string;
    set: (v: string) => void;
    place?: string;
    hint?: string;
  }) => (
    <Row label={p.label} hint={p.hint}>
      <input
        class="input mono"
        value={p.value}
        placeholder={p.place}
        aria-label={p.label}
        spellcheck={false}
        onInput={(e) => p.set(e.currentTarget.value)}
      />
    </Row>
  );

  const Check = (p: { on: boolean; set: (v: boolean) => void; label: string; hint?: string }) => (
    <label class="run-check">
      <input type="checkbox" checked={p.on} onChange={(e) => p.set(e.currentTarget.checked)} />
      <span>{p.label}</span>
      <Show when={p.hint}>
        <span class="meta">{p.hint}</span>
      </Show>
    </label>
  );

  return (
    <div class="run-configs">
      <aside class="run-configs-list">
        <div class="hier-head">
          <button type="button" class="btn ghost run-pick grow" onClick={chooseRepo}>
            <Icon name="folder" size={14} />
            <span class="truncate">{repoName(root()) || "Choose a repository"}</span>
            <Icon name="chevron" size={12} />
          </button>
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
        <div class="scroll" role="listbox" aria-label="Run settings">
          <For each={configsOf(root())}>
            {(c) => (
              <button
                type="button"
                role="option"
                aria-selected={form.at?.run === c.run && !shared()}
                class="row"
                classList={{ on: form.at?.run === c.run && !shared() }}
                onClick={async () => {
                  if (form.at?.run === c.run && !shared()) return;
                  if (!(await leave())) return;
                  setDirty(false);
                  if (form.at?.run !== c.run) setForm("at", null);
                  go(c.run, c.root, values() ? "values" : "");
                }}
              >
                <Icon
                  name={c.kind === "tests" ? "flask" : c.kind === "spring_boot" ? "bean" : "play"}
                  size={13}
                />
                <span class="truncate grow">{c.name}</span>
                <Show when={pickedFor(root())?.run === c.run}>
                  <span class="meta">top bar</span>
                </Show>
              </button>
            )}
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
          const tests = () => p().kind === "tests";
          return (
            <form
              class="run-form"
              onSubmit={(e) => {
                e.preventDefault();
                void save();
              }}
            >
              <Show when={f().run && !tests()}>
                <div class="run-form-head">
                  <fieldset class="segmented" aria-label="What is shown">
                    <button
                      type="button"
                      class="btn sm"
                      classList={{ on: !values() }}
                      aria-pressed={!values()}
                      onClick={() => go(f().run)}
                    >
                      Settings
                    </button>
                    <button
                      type="button"
                      class="btn sm"
                      classList={{ on: values() }}
                      aria-pressed={values()}
                      onClick={() => go(f().run, root(), "values")}
                    >
                      What it starts with
                    </button>
                  </fieldset>
                  <Show when={values() && dirty()}>
                    <span class="meta">Without what is not saved yet</span>
                  </Show>
                </div>
              </Show>
              <Show when={values() && !tests() && configs().find((c) => c.run === f().run)}>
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
              <Show when={!values() || tests() || !f().run}>
                <div class="scroll org-form">
                  <h3>{tests() ? "Tests" : "Application"}</h3>
                  <Text
                    label="Name"
                    value={p().name}
                    set={(v) => field("name", v)}
                    hint={
                      /^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(p().name)
                        ? undefined
                        : "Letters, digits, dots, dashes; no spaces."
                    }
                  />
                  <Row label={tests() ? "Test class" : "Main class"}>
                    <Combo
                      label={tests() ? "Test class" : "Main class"}
                      value={p().main ?? ""}
                      place={tests() ? "Empty: every test" : "com.example.Application"}
                      onInput={(v) => {
                        field("main", v);
                        const c = around()?.candidates.find((x) => x.main === v);
                        if (c?.module && !tests()) field("module", c.module);
                      }}
                      options={async () => {
                        if (!tests()) {
                          await lookAgain();
                          return (around()?.candidates ?? []).map((c) => ({
                            value: c.main,
                            label: c.main.split(".").pop() ?? c.main,
                            meta: c.main.split(".").slice(0, -1).join("."),
                          }));
                        }
                        const d = await call<{ modules: { classes: { id: string }[] }[] }>(
                          "test.discover",
                          { path: root() },
                          120_000,
                        ).catch(() => null);
                        return (d?.modules ?? [])
                          .flatMap((m) => m.classes)
                          .map((c) => ({
                            value: c.id,
                            label: c.id.split(".").pop() ?? c.id,
                            meta: c.id.split(".").slice(0, -1).join("."),
                          }));
                      }}
                    />
                  </Row>
                  <Show when={tests()}>
                    <Text
                      label="Method"
                      value={p().method ?? ""}
                      place="Empty: the whole class"
                      set={(v) => field("method", v)}
                    />
                  </Show>
                  <Row label="Module">
                    <Combo
                      label="Module"
                      value={p().module ?? ""}
                      place="The module of the class"
                      onInput={(v) => field("module", v)}
                      options={() =>
                        [
                          ...new Set(
                            (around()?.candidates ?? []).flatMap((c) =>
                              c.module ? [c.module] : [],
                            ),
                          ),
                        ].map((m) => ({ value: m, label: m }))
                      }
                    />
                  </Row>
                  <Show when={p().kind === "spring_boot"}>
                    <Row label="Profiles">
                      <Combo
                        label="Profiles"
                        many
                        value={f().active}
                        place="local,dev"
                        onInput={(v) => edit("active", v)}
                        options={() =>
                          (around()?.profiles ?? []).map((x) => ({ value: x, label: x }))
                        }
                      />
                    </Row>
                  </Show>
                  <Show when={!tests()}>
                    <Text
                      label="Port"
                      value={f().port}
                      place="As the application says"
                      set={(v) => edit("port", v)}
                    />
                    <Text
                      label="Arguments"
                      value={f().args}
                      set={(v) => edit("args", v)}
                      place="--name=value other"
                    />
                  </Show>
                  <h3>Java</h3>
                  <Show when={!tests()}>
                    <Row label="Version">
                      <Select
                        label="Java"
                        value={p().runtime ?? ""}
                        options={javas()}
                        onChange={(v) => field("runtime", v || null)}
                      />
                    </Row>
                  </Show>
                  <Row label="JVM options">
                    <textarea
                      class="input mono run-vm"
                      aria-label="JVM options"
                      spellcheck={false}
                      rows={Math.min(10, Math.max(2, f().vm.split("\n").length))}
                      placeholder={"-Xmx1g\n-Dname=value"}
                      value={f().vm}
                      onInput={(e) => edit("vm", e.currentTarget.value)}
                    />
                    <button
                      type="button"
                      class="btn ghost sm"
                      onClick={(e) => {
                        const r = e.currentTarget.getBoundingClientRect();
                        const have = words(f().vm);
                        openContextMenu(
                          r.left,
                          r.bottom + 3,
                          OPTIONS.map(([o, what]) => ({
                            label: what,
                            meta: o,
                            checked: have.includes(o),
                            run: () =>
                              edit(
                                "vm",
                                (have.includes(o) ? have.filter((x) => x !== o) : [...have, o])
                                  .map((x) => line([x]))
                                  .join("\n"),
                              ),
                          })),
                        );
                      }}
                    >
                      Common options…
                    </button>
                  </Row>
                  <h3>Environment</h3>
                  <EnvEditor
                    vars={f().vars}
                    root={root()}
                    files={around()?.env_files ?? []}
                    secrets={!tests()}
                    set={(v) => edit("vars", v)}
                    change={(i, change) => {
                      setForm("at", "vars", i, change);
                      setDirty(true);
                    }}
                  />
                  <p class="meta">
                    {tests()
                      ? "Tests take no secrets: what is here is kept with the setting."
                      : "With the key on, a value goes to this computer's keychain and is not shown again."}
                  </p>
                  <Show when={!tests()}>
                    <h3>Start</h3>
                    <Text
                      label="Folder"
                      value={p().cwd ?? ""}
                      place="The module's folder"
                      set={(v) => field("cwd", v)}
                    />
                    <Row label="Start before">
                      <Combo
                        label="Start before"
                        many
                        value={f().after}
                        place="Other run settings that must run first"
                        onInput={(v) => edit("after", v)}
                        options={() =>
                          configs()
                            .filter((c) => c.name !== p().name && c.kind !== "tests")
                            .map((c) => ({ value: c.name, label: c.name, meta: repoName(c.root) }))
                        }
                      />
                    </Row>
                    <Row label="">
                      <Check
                        on={p().compile}
                        set={(v) => field("compile", v)}
                        label="Build before it starts"
                      />
                      <Check
                        on={p().dev_profile}
                        set={(v) => field("dev_profile", v)}
                        label="Use less memory and start faster"
                        hint="Off: exactly as in production"
                      />
                      <Check
                        on={p().launch === "build_tool"}
                        set={(v) => field("launch", v ? "build_tool" : "direct")}
                        label="Start through Maven or Gradle"
                      />
                    </Row>
                  </Show>
                </div>
              </Show>
              <Show when={error()}>
                <pre class="run-failure selectable">{error()}</pre>
              </Show>
              <footer class="run-form-end">
                <button type="submit" class="btn primary" disabled={busy() || !dirty()}>
                  Save
                </button>
                <button type="button" class="btn" disabled={busy()} onClick={() => void run(false)}>
                  <Icon name="play" size={13} class="go" /> Run
                </button>
                <button type="button" class="btn" disabled={busy()} onClick={() => void run(true)}>
                  <Icon name="bug" size={13} class="go" /> Debug
                </button>
                <span class="meta grow">{dirty() ? "Not saved yet" : ""}</span>
                <button
                  type="button"
                  class="icon-btn"
                  title="More"
                  aria-label="More"
                  onClick={moreMenu}
                >
                  <Icon name="more" size={14} />
                </button>
              </footer>
            </form>
          );
        }}
      </Show>
    </div>
  );
}
