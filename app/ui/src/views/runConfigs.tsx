/**
 * Run settings, repository by repository: what is started and with what, as
 * IntelliJ's "Run/Debug Configurations". Secrets go to the keychain and are
 * never shown again.
 */
import { createEffect, createMemo, createSignal, For, type JSX, on, Show } from "solid-js";
import { createStore, unwrap } from "solid-js/store";
import { askConfirm } from "../core/confirm";
import { setViewProps } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import {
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
} from "../core/running";
import { Icon } from "../kit/icons";
import type { ViewProps } from "./registry";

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

interface Var {
  name: string;
  value: string;
  secret: boolean;
  /** Its value is in the keychain already. */
  kept: string;
}
const SECRET = /pass(?:word|wd)?|secret|token|credential|private|api_?key/i;
const ACTIVE = "spring.profiles.active";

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
  vm: line([
    ...p.vm_args,
    ...Object.entries(p.props)
      .filter(([k]) => k !== ACTIVE)
      .map(([k, v]) => `-D${k}=${v}`),
  ]),
  vars: [
    ...Object.entries(p.env).map(([name, value]) => ({ name, value, secret: false, kept: "" })),
    ...Object.entries(p.secret_env).map(([name, kept]) => ({
      name,
      value: "",
      secret: true,
      kept,
    })),
  ],
  active: p.props[ACTIVE] ?? "",
  port: String(p.ports.find((x) => x.name === "http")?.fixed ?? ""),
  after: p.depends_on.join(", "),
});

/** Where a value is in the keychain: small letters only, as every key there. */
const secretKey = (run: string, name: string) =>
  `run/${run}/${name}`.toLowerCase().replace(/[^a-z0-9._/-]/g, "_");

/** `NAME=value` lines, as people paste them. */
export const pastedVars = (text: string): [string, string][] =>
  text
    .split(/[\n;]/)
    .map((l) => /^\s*(?:export\s+)?([A-Za-z_][\w.]*)=(.*?)\s*$/.exec(l))
    .flatMap((m) => (m?.[1] ? [[m[1], (m[2] ?? "").replace(/^(["'])(.*)\1$/, "$2")]] : []));

export function RunConfigs(props: ViewProps) {
  const root = () => props.view.props?.root || repoHere()?.root || configs()[0]?.root || "";
  const chosen = () => props.view.props?.run ?? "";
  const [form, setForm] = createStore<{ at: Form | null }>({ at: null });
  const [dirty, setDirty] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const [offers, setOffers] = createSignal<{ title: string; from: string }[]>([]);
  void refreshRuns().catch((e) => setError(message(e)));

  const go = (run: string, at = root()) => setViewProps(props.view.id, { root: at, run });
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
      p.env = {};
      p.secret_env = {};
      for (const v of f.vars) {
        const name = v.name.trim();
        if (!name) continue;
        if (!v.secret) p.env[name] = v.value;
        else {
          const key = v.value || !v.kept ? secretKey(p.name, name) : v.kept;
          if (v.value) await call("run.secret.set", { key, value: v.value });
          p.secret_env[name] = key;
        }
      }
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
        await call("run.profile.remove", { run: f.run });
        await refreshRuns();
      }
      setForm("at", formOf(await profileOf(c), c.run));
      setDirty(false);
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
          .filter((r) => repoName(r).toLowerCase().includes(q.toLowerCase()))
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
        <div class="scroll" role="listbox" aria-label="Run settings">
          <For each={configsOf(root())}>
            {(c) => (
              <button
                type="button"
                role="option"
                aria-selected={form.at?.run === c.run}
                class="row"
                classList={{ on: form.at?.run === c.run }}
                onClick={async () => {
                  if (form.at?.run !== c.run && (await leave())) {
                    setForm("at", null);
                    go(c.run, c.root);
                  }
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
      <Show
        when={form.at}
        fallback={
          <div class="view-empty">
            {error() ||
              (root()
                ? "Add a run setting with +."
                : "Open a file of a Java or Kotlin repository first.")}
          </div>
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
              <div class="scroll org-form">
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
                <Text
                  label={tests() ? "Test class" : "Main class"}
                  value={p().main ?? ""}
                  place={tests() ? "Empty: every test" : "com.example.Application"}
                  set={(v) => field("main", v)}
                />
                <Show when={tests()}>
                  <Text
                    label="Method"
                    value={p().method ?? ""}
                    place="Empty: the whole class"
                    set={(v) => field("method", v)}
                  />
                </Show>
                <Text
                  label="Module"
                  value={p().module ?? ""}
                  place="The module of the class"
                  set={(v) => field("module", v)}
                />
                <Show when={p().kind === "spring_boot"}>
                  <Text
                    label="Profiles"
                    value={f().active}
                    place="local,dev"
                    set={(v) => edit("active", v)}
                  />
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
                    place="Program arguments"
                  />
                </Show>
                <Text
                  label="JVM options"
                  value={f().vm}
                  place="-Xmx1g -Dname=value"
                  set={(v) => edit("vm", v)}
                />
                <Row
                  label="Environment"
                  hint={
                    tests()
                      ? "Tests take no secrets: what is here is kept with the setting."
                      : "With the key on, the value goes to this computer's keychain and is not shown again."
                  }
                >
                  <div class="run-vars">
                    <For each={f().vars}>
                      {(v, i) => {
                        const at = (change: Partial<Var>) => {
                          setForm("at", "vars", i(), change);
                          setDirty(true);
                        };
                        return (
                          <div class="run-var">
                            <input
                              class="input mono"
                              value={v.name}
                              placeholder="NAME"
                              aria-label="Variable name"
                              spellcheck={false}
                              onInput={(e) => at({ name: e.currentTarget.value })}
                              onChange={(e) => {
                                if (!tests() && SECRET.test(e.currentTarget.value))
                                  at({ secret: true });
                              }}
                              onPaste={(e) => {
                                const list = pastedVars(e.clipboardData?.getData("text") ?? "");
                                if (!list.length) return;
                                e.preventDefault();
                                edit("vars", [
                                  ...f().vars.filter((x) => x.name),
                                  ...list.map(([name, value]) => ({
                                    name,
                                    value,
                                    secret: !tests() && SECRET.test(name),
                                    kept: "",
                                  })),
                                ]);
                              }}
                            />
                            <input
                              class="input mono grow"
                              type={v.secret ? "password" : "text"}
                              autocomplete="off"
                              value={v.value}
                              placeholder={v.kept ? "Kept in the keychain" : "Value"}
                              aria-label={`Value of ${v.name}`}
                              onInput={(e) => at({ value: e.currentTarget.value })}
                            />
                            <Show when={!tests()}>
                              <button
                                type="button"
                                class="icon-btn"
                                classList={{ on: v.secret }}
                                aria-pressed={v.secret}
                                title={v.secret ? "Kept in the keychain" : "Keep in the keychain"}
                                aria-label="Keep in the keychain"
                                onClick={() => at({ secret: !v.secret, kept: "" })}
                              >
                                <Icon name="key" size={13} />
                              </button>
                            </Show>
                            <button
                              type="button"
                              class="icon-btn"
                              title="Remove"
                              aria-label={`Remove ${v.name}`}
                              onClick={() =>
                                edit(
                                  "vars",
                                  f().vars.filter((_, n) => n !== i()),
                                )
                              }
                            >
                              <Icon name="close" size={12} />
                            </button>
                          </div>
                        );
                      }}
                    </For>
                    <button
                      type="button"
                      class="btn ghost sm"
                      onClick={() =>
                        edit("vars", [
                          ...f().vars,
                          { name: "", value: "", secret: false, kept: "" },
                        ])
                      }
                    >
                      Add a variable
                    </button>
                  </div>
                </Row>
                <Show when={!tests()}>
                  <Text
                    label="Folder"
                    value={p().cwd ?? ""}
                    place="The module's folder"
                    set={(v) => field("cwd", v)}
                  />
                  <Row label="Java">
                    <select
                      class="input"
                      aria-label="Java"
                      value={p().runtime ?? ""}
                      onChange={(e) => field("runtime", e.currentTarget.value || null)}
                    >
                      <option value="repo">What the repository asks for</option>
                      <option value="">Newest on this computer (leanest)</option>
                      <For each={["25", "21", "17", "11", "8"]}>
                        {(v) => <option value={v}>{v}</option>}
                      </For>
                    </select>
                  </Row>
                  <Text
                    label="Start before"
                    value={f().after}
                    place="Other run settings, with commas"
                    set={(v) => edit("after", v)}
                  />
                  <Row label="Start">
                    <label class="run-check">
                      <input
                        type="checkbox"
                        checked={p().compile}
                        onChange={() => field("compile", !p().compile)}
                      />{" "}
                      Build before it starts
                    </label>
                    <label class="run-check">
                      <input
                        type="checkbox"
                        checked={p().dev_profile}
                        onChange={() => field("dev_profile", !p().dev_profile)}
                      />{" "}
                      Use less memory and start faster (off: exactly as in production)
                    </label>
                    <label class="run-check">
                      <input
                        type="checkbox"
                        checked={p().launch === "build_tool"}
                        onChange={() =>
                          field("launch", p().launch === "build_tool" ? "direct" : "build_tool")
                        }
                      />{" "}
                      Start through Maven or Gradle
                    </label>
                  </Row>
                </Show>
              </div>
              <Show when={error()}>
                <pre class="run-failure selectable">{error()}</pre>
              </Show>
              <footer class="run-form-end">
                <button type="submit" class="btn primary" disabled={busy() || !dirty()}>
                  Save
                </button>
                <button type="button" class="btn" disabled={busy()} onClick={() => void run(false)}>
                  <Icon name="play" size={13} /> Run
                </button>
                <button type="button" class="btn" disabled={busy()} onClick={() => void run(true)}>
                  <Icon name="bug" size={13} /> Debug
                </button>
                <span class="grow" />
                <Show when={f().run}>
                  <button
                    type="button"
                    class="btn ghost"
                    onClick={() => {
                      const c = configs().find((x) => x.run === f().run);
                      if (c) pick(c);
                    }}
                  >
                    Use in the top bar
                  </button>
                  <button type="button" class="btn ghost" onClick={() => void share()}>
                    Write to a file
                  </button>
                  <button type="button" class="btn ghost" onClick={copy}>
                    Copy
                  </button>
                </Show>
                <button type="button" class="btn ghost" onClick={() => void remove()}>
                  {f().run ? "Delete" : "Discard"}
                </button>
              </footer>
            </form>
          );
        }}
      </Show>
    </div>
  );
}
