/**
 * Project structure: one repository at a time, with its JDK, language level, modules,
 * libraries and what is wrong with it. A choice counts at once; there is no Apply.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Index,
  type JSX,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { buildsHere } from "../core/builds";
import { openSettings } from "../core/commands";
import { askConfirm } from "../core/confirm";
import { openView, ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { pickFolder, showFile } from "../core/os";
import { tidy } from "../core/places";
import { locked } from "../core/prefs";
import {
  addFolder,
  addJdk,
  chooseJdk,
  chooseLevel,
  type Declared,
  dropJdk,
  type Folder,
  type FolderKind,
  type Jdk,
  jdkName,
  type Library,
  levelsFor,
  levelWords,
  type Module,
  projectAt,
  readChoice,
  readJdks,
  readStructure,
  setProjectAt,
  type Trouble,
  troubles,
} from "../core/project";
import { createRead } from "../core/read";
import { call, settingOf, status, subscribe } from "../core/rpc";
import { message, repoHere, repoName } from "../core/running";
import { has } from "../core/wild";
import { loadBuild, loadingBuilds } from "../editor/build";
import { copyText } from "../editor/fileActions";
import { goTo } from "../editor/goto";
import { setShowAt } from "../editor/state";
import { Icon, type IconName } from "../kit/icons";
import { Select } from "../kit/Select";
import { VirtualList } from "../kit/VirtualList";
import "./project.css";

const PARTS = [
  { id: "project", label: "Project", icon: "folder" },
  { id: "modules", label: "Modules", icon: "box" },
  { id: "libraries", label: "Libraries", icon: "layers" },
  { id: "jdks", label: "JDKs", icon: "cup" },
  { id: "problems", label: "Problems", icon: "warning" },
] as const satisfies { id: string; label: string; icon: IconName }[];
type Part = (typeof PARTS)[number]["id"];

const KINDS: Record<FolderKind, string> = {
  main: "Sources",
  test: "Tests",
  resources: "Resources",
  test_resources: "Test resources",
  generated: "Generated sources",
  test_generated: "Generated tests",
};
const SCOPES: Record<string, string> = {
  compile: "Compile",
  runtime: "Runtime",
  provided: "Provided",
  test: "Test",
  processor: "Processor",
  platform: "Platform",
  system: "System",
};

/** One line of a form: its name, and what is chosen. */
function Field(p: { label: string; says?: JSX.Element; children: JSX.Element }) {
  return (
    <div class="ps-field">
      <span class="ps-label">{p.label}</span>
      <div class="ps-value">
        <div class="ps-control">{p.children}</div>
        <Show when={p.says}>
          <div class="ps-says">{p.says}</div>
        </Show>
      </div>
    </div>
  );
}

export function ProjectStructure() {
  const [part, setPart] = createSignal<Part>("project");
  const [root, setRoot] = createSignal("");
  const [dir, setDir] = createSignal("");
  const [find, setFind] = createSignal("");
  const [tab, setTab] = createSignal<"folders" | "dependencies" | "paths">("folders");
  const [repos] = createRead(
    () => status() === "connected",
    () => buildsHere(ws()?.root),
  );
  createEffect(() => {
    const at = projectAt();
    if (at) {
      setProjectAt(null);
      setRoot(at.root);
      setPart((at.part as Part) ?? "project");
      setDir(at.dir ?? "");
      return;
    }
    if (!root()) setRoot(repoHere()?.root ?? repos()?.[0] ?? "");
  });
  const [data, { refetch }] = createRead(
    () => (status() === "connected" ? root() : ""),
    (r: string) => readStructure(r).then((s) => ({ ...s, of: r })),
  );
  const [choice, { refetch: chooseAgain }] = createRead(
    () => (status() === "connected" ? root() : ""),
    (r: string) => readChoice(r),
  );
  const [jdks, { refetch: lookAgain }] = createRead(
    () => status() === "connected",
    () => readJdks(),
  );
  const s = () => (data.error ? undefined : data.latest?.of === root() ? data.latest : undefined);
  createEffect(
    on(
      () => loadingBuilds[root()],
      (busy, was) => was && !busy && void refetch(),
      { defer: true },
    ),
  );
  createEffect(on(root, () => setFind(""), { defer: true }));
  // An agent may change it, too.
  let gone = false;
  let end: (() => void) | undefined;
  void subscribe(["settings.changed", "jdk."], (e) => {
    const key = settingOf(e);
    if (key && !/^(project|jdk)\./.test(key)) return;
    void lookAgain();
    void chooseAgain();
  })
    .then((off) => {
      end = off;
      if (gone) end();
    })
    .catch(() => undefined);
  onCleanup(() => {
    gone = true;
    end?.();
  });
  const wrong = createMemo(() => {
    const now = s();
    return now ? troubles(now, choice.latest ?? null) : [];
  });
  const modules = () => s()?.modules ?? [];
  const module = () => modules().find((m) => m.dir === dir()) ?? modules()[0];
  const file = () => `${root()}/${modules()[0]?.file ?? "pom.xml"}`;
  const toolIs = () => (s()?.tool === "gradle" ? "Gradle" : "Maven");
  const busy = () => !!loadingBuilds[root()];
  const lockedJdk = () => locked().some((k) => k === "project.jdk" || k === "project");

  // ---- JDK and language level -------------------------------------------
  const own = () => choice.latest?.fit === "chosen";
  const jdkOptions = () => {
    const by = choice.latest?.requirement;
    return [
      {
        value: "",
        label: "The one that fits",
        about: by ? `${by.file} asks for Java ${by.major}` : "The files ask for none",
      },
      ...(jdks.latest ?? [])
        .filter((j) => !j.jre_only)
        .map((j) => ({ value: j.home, label: jdkName(j), about: tidy(j.home) })),
      { value: "+", label: "Add a JDK of this computer…" },
      { value: "get", label: "Download a JDK…" },
    ];
  };
  const pickJdk = async (home: string) => {
    if (home === "+") return addOne();
    if (home === "get") return setPart("jdks");
    if (await chooseJdk(root(), home)) void chooseAgain();
  };
  async function addOne() {
    const f = await pickFolder();
    if (f && (await addJdk(f))) await lookAgain();
  }
  const LevelPick = (p: { m: Module }) => {
    const now = () => p.m.level?.release;
    return (
      <Field
        label="Language level"
        says={
          <Show when={p.m.level} fallback="The build file says none; the JDK's own is used.">
            {(l) => (
              <>
                {l().outside ? `From ${l().file}` : l().inherited ? "Taken over from " : "Said in "}
                <Show when={!l().outside}>
                  <button
                    type="button"
                    class="link"
                    onClick={() => goTo(root(), l().file, l().line)}
                  >{`${l().file}:${l().line}`}</button>
                </Show>
                {` (${l().by})`}
                <Show when={l().toolchain}>; this JDK compiles it, too</Show>
              </>
            )}
          </Show>
        }
      >
        <Select
          label="Language level"
          value={now() ? String(now()) : ""}
          empty={p.m.level ? "An expression" : "Not said"}
          off={!!p.m.level && !p.m.level.release}
          options={levelsFor(jdks.latest ?? [], now()).map((n) => ({
            value: String(n),
            label: `Java ${n}`,
            about: levelWords(n),
          }))}
          onChange={async (v) => {
            const now = s();
            if (now && (await chooseLevel(now, p.m, Number(v)))) {
              void refetch();
              void chooseAgain();
            }
          }}
        />
      </Field>
    );
  };

  const JdkPick = () => (
    <Field
      label="JDK"
      says={
        <Show when={choice.latest?.jdk} fallback="None on this computer fits.">
          {(j) => (
            <>
              {own() ? "Chosen for this repository: " : `Found by itself: ${jdkName(j())}, `}
              <span class="mono">{j().home}</span>
              <Show when={choice.latest?.build_jdk}>
                {(b) => (
                  <div>
                    The Gradle of this project does not run with it, so builds run with{" "}
                    {jdkName(b())}.
                  </div>
                )}
              </Show>
            </>
          )}
        </Show>
      }
    >
      <Select
        label="JDK"
        value={own() ? (choice.latest?.jdk?.home ?? "") : ""}
        empty={own() ? "It is gone" : undefined}
        options={jdkOptions()}
        off={lockedJdk()}
        onChange={(v) => void pickJdk(v)}
      />
      <Show when={lockedJdk()}>
        <span class="pref-lock" title="Set by your organisation">
          <Icon name="lock" size={12} /> Set by your organisation
        </span>
      </Show>
    </Field>
  );

  /** The levels of the modules, in few words. */
  const said = () => {
    const all = new Set(
      modules()
        .map((m) => m.level?.release)
        .filter((n) => !!n),
    );
    return all.size ? [...all].map((n) => `Java ${n}`).join(", ") : "Not said";
  };
  const Project = () => (
    <div class="ps-page scroll">
      <h2>Project</h2>
      <Field label="Name">
        <span>{repoName(root())}</span>
      </Field>
      <Field label="Folder">
        <span class="mono ps-path">{root()}</span>
        <button
          type="button"
          class="icon-btn"
          title="Copy the path"
          aria-label="Copy the path"
          onClick={() => void copyText(root(), "Path copied")}
        >
          <Icon name="copy" size={14} />
        </button>
      </Field>
      <JdkPick />
      <Show
        when={modules().find((m) => !m.dir && !(m.holds && s()?.tool === "gradle"))}
        fallback={
          <Field label="Language level" says="Each module has its own.">
            <button type="button" class="link" onClick={() => setPart("modules")}>
              {said()}
            </button>
          </Field>
        }
      >
        {(m) => <LevelPick m={m()} />}
      </Show>
      <Field
        label="Build tool"
        says={
          s()?.wrapper
            ? "The repository brings its own version (wrapper)."
            : "Without a wrapper: the one of this computer is used."
        }
      >
        <span>{toolIs()}</span>
        <button type="button" class="btn ghost sm" onClick={() => openSettings("Build tools")}>
          Settings
        </button>
      </Field>
      <Field label="Compiler output" says={`Decided by ${toolIs()}; each module has its own.`}>
        <span class="mono">{module()?.output ? (modules()[0]?.output ?? "") : ""}</span>
      </Field>
      <Field label="Contents">
        <button type="button" class="link" onClick={() => setPart("modules")}>
          {modules().length} {modules().length === 1 ? "module" : "modules"}
        </button>
        <button type="button" class="link" onClick={() => setPart("libraries")}>
          {s()?.libraries ? `${s()?.libraries?.length} libraries` : "Libraries not loaded"}
        </button>
      </Field>
    </div>
  );

  // ---- modules ------------------------------------------------------------
  const seen = createMemo(() => {
    const q = find().trim().toLowerCase();
    return modules().filter((m) => !q || has(`${m.name} ${m.dir}`.toLowerCase(), q));
  });
  const reveal = (path: string) => {
    openView("files", { singleton: true, where: "left" });
    setShowAt({ root: root(), path });
  };
  async function make(f: Folder) {
    try {
      await call("file.create", { root: root(), path: f.path, dir: true });
      void refetch();
    } catch (e) {
      notify({ kind: "error", text: `${f.path} was not made: ${message(e)}` });
    }
  }
  const lineOf = async (m: Module, d: Declared) => {
    const r = await call<{ text: string | null }>("file.read", { root: root(), path: m.file });
    const at = (r.text ?? "").split("\n").findIndex((l) => l.includes(d.artifact));
    goTo(root(), m.file, Math.max(1, at + 1));
  };
  const Tab = (p: { id: ReturnType<typeof tab>; label: string }) => (
    <button
      type="button"
      role="tab"
      aria-selected={tab() === p.id}
      onClick={() => setTab(p.id)}
      onKeyDown={(e) => {
        const all = ["folders", "dependencies", "paths"] as const;
        const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? 2 : 0;
        const to = all[(all.indexOf(tab()) + by) % 3];
        if (!by || !to) return;
        setTab(to);
        e.currentTarget.parentElement?.querySelectorAll("button")[all.indexOf(to)]?.focus();
      }}
      tabIndex={tab() === p.id ? 0 : -1}
    >
      {p.label}
    </button>
  );
  const oneMore = async (m: Module, x: number, y: number) => {
    const at = await pickFolder();
    if (!at) return;
    const inside = `${root()}/${m.dir ? `${m.dir}/` : ""}`;
    const path = at.replace(/\\/g, "/");
    if (!path.startsWith(inside))
      return notify({ kind: "info", text: `Choose a folder inside ${m.name}: ${tidy(inside)}` });
    const now = s();
    if (!now) return;
    const kinds: FolderKind[] = ["main", "test", "resources", "test_resources"];
    openContextMenu(
      x,
      y,
      kinds.map((k) => ({
        label: KINDS[k],
        icon: "folder" as const,
        run: () =>
          void addFolder(now, m, path.slice(root().length + 1), k).then((ok) => {
            if (ok) void refetch();
          }),
      })),
    );
  };
  const Folders = (p: { m: Module }) => (
    <div class="ps-rows">
      <Show when={!p.m.holds}>
        <div class="ps-tools">
          <button
            type="button"
            class="btn sm"
            onClick={(e) => {
              const { left, bottom } = e.currentTarget.getBoundingClientRect();
              void oneMore(p.m, left, bottom + 3);
            }}
          >
            Add a folder…
          </button>
        </div>
      </Show>
      <For each={p.m.sources}>
        {(f) => (
          <div class="ps-row">
            <span class={`ps-mark k-${f.kind}`}>
              <Icon name="folder" size={14} />
            </span>
            <button
              type="button"
              class="ps-name mono"
              disabled={!f.there}
              title="Show in the files"
              onClick={() => reveal(f.path)}
            >
              {f.path}
            </button>
            <span class="meta">{KINDS[f.kind]}</span>
            <Show when={!f.there}>
              <button type="button" class="btn ghost sm" onClick={() => void make(f)}>
                Create
              </button>
            </Show>
          </div>
        )}
      </For>
      <Show when={p.m.missing.length}>
        <div class="ps-sub">Usual folders that are not there</div>
        <For each={p.m.missing}>
          {(f) => (
            <div class="ps-row quiet">
              <span class={`ps-mark k-${f.kind}`}>
                <Icon name="folder" size={14} />
              </span>
              <span class="ps-name mono">{f.path}</span>
              <span class="meta">{KINDS[f.kind]}</span>
              <button type="button" class="btn ghost sm" onClick={() => void make(f)}>
                Create
              </button>
            </div>
          )}
        </For>
      </Show>
      <p class="ps-hint">
        {toolIs()} finds the usual folders by itself. Others are named in{" "}
        <button type="button" class="link" onClick={() => goTo(root(), p.m.file, 1)}>
          {p.m.file}
        </button>
        .
      </p>
    </div>
  );
  const Dependencies = (p: { m: Module }) => (
    <div class="ps-rows">
      <div class="ps-tools">
        <button
          type="button"
          class="btn sm"
          onClick={() =>
            void import("../editor/addLibrary").then((a) =>
              a.addLibrary({ root: root(), path: p.m.file }),
            )
          }
        >
          <Icon name="plus" size={13} /> Add…
        </button>
        <button
          type="button"
          class="btn ghost sm"
          onClick={() => openView("build", { singleton: true, where: "right" })}
        >
          Whole tree
        </button>
      </div>
      <For each={p.m.depends_on}>
        {(d) => (
          <div class="ps-row">
            <span class="ps-mark">
              <Icon name="box" size={14} />
            </span>
            <button
              type="button"
              class="ps-name"
              onClick={() => setDir(modules().find((m) => m.name === d)?.dir ?? dir())}
            >
              {d}
            </button>
            <span class="meta">Module</span>
          </div>
        )}
      </For>
      <For each={p.m.dependencies}>
        {(d) => (
          <div class="ps-row">
            <span class="ps-mark">
              <Icon name="layers" size={14} />
            </span>
            <button
              type="button"
              class="ps-name"
              title="Show in the build file"
              onClick={() => void lineOf(p.m, d)}
            >
              {d.group}:{d.artifact}
              <span class="meta">{d.version ?? "version from elsewhere"}</span>
            </button>
            <span class="meta">{SCOPES[d.scope] ?? d.scope}</span>
          </div>
        )}
      </For>
      <Show when={!p.m.dependencies.length && !p.m.depends_on.length}>
        <p class="ps-hint">This module names none.</p>
      </Show>
    </div>
  );
  const Paths = (p: { m: Module }) => (
    <div class="ps-rows">
      <Field label="Output">
        <span class="mono">{p.m.output}</span>
      </Field>
      <Field label="Test output">
        <span class="mono">{p.m.test_output}</span>
      </Field>
      <p class="ps-hint">
        {toolIs()} decides these, so that a build here and in a terminal is the same.
      </p>
    </div>
  );
  const Modules = () => (
    <div class="ps-two">
      <div class="ps-list">
        <Find words={find()} set={setFind} label="Find a module" />
        <div class="scroll" role="listbox" aria-label="Modules">
          <For each={seen()} fallback={<p class="ps-hint">No module matches.</p>}>
            {(m) => (
              <button
                type="button"
                class="row"
                role="option"
                aria-selected={module()?.dir === m.dir}
                classList={{ on: module()?.dir === m.dir }}
                onClick={() => setDir(m.dir)}
              >
                <Icon name="box" size={14} />
                <span class="grow">{m.name === ":" ? repoName(root()) : m.name}</span>
                <Show when={wrong().some((w) => w.module === m.dir)}>
                  <Icon name="warning" size={13} />
                </Show>
              </button>
            )}
          </For>
        </div>
      </div>
      <Show when={module()} keyed>
        {(m) => (
          <div class="ps-page scroll">
            <h2>
              {m.name === ":" ? repoName(root()) : m.name}
              <span class="meta">
                {m.packaging === "pom" ? "holds other modules" : m.kotlin ? "Java and Kotlin" : ""}
              </span>
            </h2>
            <Field label="Build file">
              <button type="button" class="link" onClick={() => goTo(root(), m.file, 1)}>
                {m.file}
              </button>
            </Field>
            <Show when={m.coords}>
              {(c) => (
                <Field label="Published as">
                  <span class="mono">
                    {[c().group, c().artifact, c().version].filter(Boolean).join(":")}
                  </span>
                </Field>
              )}
            </Show>
            <LevelPick m={m} />
            <div class="git-tabs ps-tabs" role="tablist" aria-label="Parts of the module">
              <Tab id="folders" label="Folders" />
              <Tab
                id="dependencies"
                label={`Dependencies ${m.dependencies.length + m.depends_on.length}`}
              />
              <Tab id="paths" label="Paths" />
            </div>
            <Switch>
              <Match when={tab() === "folders"}>
                <Folders m={m} />
              </Match>
              <Match when={tab() === "dependencies"}>
                <Dependencies m={m} />
              </Match>
              <Match when={tab() === "paths"}>
                <Paths m={m} />
              </Match>
            </Switch>
          </div>
        )}
      </Show>
    </div>
  );

  // ---- libraries ------------------------------------------------------------
  const libs = createMemo(() => {
    const q = find().trim().toLowerCase();
    return (s()?.libraries ?? []).filter(
      (l) => !q || has(`${l.name}:${l.version ?? ""}`.toLowerCase(), q),
    );
  });
  const libMenu = (e: MouseEvent, l: Library) => {
    e.preventDefault();
    const id = [l.name, l.version].filter(Boolean).join(":");
    const items: MenuEntry[] = [
      { label: "Copy the name", run: () => void copyText(id, "Name copied") },
      { label: "Copy the path of the jar", run: () => void copyText(l.jar, "Path copied") },
      { label: "Show the jar in its folder", run: () => void showFile(l.jar) },
    ];
    openContextMenu(e.clientX, e.clientY, items);
  };
  const Libraries = () => (
    <div class="ps-whole">
      <div class="ps-head">
        <Find words={find()} set={setFind} label="Find a library" />
        <span class="meta num">{libs().length}</span>
        <LoadButton />
      </div>
      <Show
        when={s()?.libraries}
        fallback={
          <p class="ps-hint">
            The libraries are known once {toolIs()} ran. Load the project to see them.
          </p>
        }
      >
        <VirtualList
          items={libs()}
          rowHeight={28}
          class="scroll ps-libs"
          role="list"
          label="Libraries"
        >
          {(l) => (
            // biome-ignore lint/a11y/noStaticElementInteractions: the same is in its menu
            <div class="ps-row" classList={{ gone: !l.there }} onContextMenu={(e) => libMenu(e, l)}>
              <span class="ps-mark">
                <Icon name="layers" size={14} />
              </span>
              <span class="ps-name" title={l.jar}>
                {l.name}
                <span class="meta">{l.version}</span>
              </span>
              <span class="meta ps-used" title={l.modules.join(", ")}>
                {l.modules.length === 1 ? l.modules[0] : `${l.modules.length} modules`}
                {l.tests ? ", tests only" : ""}
              </span>
              <span class="meta ps-src">{l.there ? (l.sources ? "Sources" : "") : "Missing"}</span>
              <button
                type="button"
                class="icon-btn"
                aria-label={`More for ${l.name}`}
                onClick={(e) => libMenu(e, l)}
              >
                <Icon name="more" size={14} />
              </button>
            </div>
          )}
        </VirtualList>
      </Show>
    </div>
  );
  const LoadButton = () => (
    <button type="button" class="btn sm" disabled={busy()} onClick={() => void loadBuild(file())}>
      <Show when={busy()} fallback={<Icon name="reload" size={13} />}>
        <span class="busy-ring" />
      </Show>
      {busy() ? "Loading…" : "Load the project"}
    </button>
  );

  // ---- JDKs ---------------------------------------------------------------
  const [getting, setGetting] = createSignal(0);
  const [offered, setOffered] = createSignal<{ value: string; label: string; meta?: string }[]>([]);
  const [why, setWhy] = createSignal("");
  createEffect(() => {
    if (part() !== "jdks" || offered().length || why()) return;
    void call<{ releases: number[]; lts: number[]; downloads_allowed: boolean }>(
      "jdk.available",
      {},
      30_000,
    )
      .then((a) => {
        if (!a.downloads_allowed) setWhy("Downloads are turned off in the settings.");
        else
          setOffered(
            [...a.releases].reverse().map((n) => ({
              value: String(n),
              label: `Java ${n}`,
              meta: a.lts.includes(n) ? "long support" : undefined,
            })),
          );
      })
      .catch((e) => setWhy(`The list of downloads cannot be reached: ${message(e)}`));
  });
  async function get(n: number) {
    setGetting(n);
    try {
      const r = await call<{ jdk: Jdk }>("jdk.install", { feature: n }, 900_000);
      notify({ kind: "success", text: `${jdkName(r.jdk)} is installed.` });
      await lookAgain();
      void chooseAgain();
    } catch (e) {
      notify({ kind: "error", text: `Java ${n} was not installed: ${message(e)}` });
    } finally {
      setGetting(0);
    }
  }
  async function away(j: Jdk) {
    if (j.sources.includes("added by hand")) await dropJdk(j.home);
    else {
      const yes = await askConfirm({
        title: `Remove ${jdkName(j)}?`,
        body: "It was downloaded by this app and is deleted from the disk",
        action: "Remove it",
      });
      if (!yes) return;
      try {
        await call("jdk.remove", { home: j.home });
      } catch (e) {
        notify({ kind: "error", text: `It was not removed: ${message(e)}` });
      }
    }
    await lookAgain();
    void chooseAgain();
  }
  const Jdks = () => (
    <div class="ps-page scroll">
      <h2>JDKs of this computer</h2>
      <div class="ps-tools">
        <button type="button" class="btn sm" onClick={() => void addOne()}>
          <Icon name="plus" size={13} /> Add from disk…
        </button>
        <Show when={offered().length}>
          <Select
            label="Download a JDK"
            value=""
            empty={getting() ? `Downloading Java ${getting()}…` : "Download Temurin…"}
            off={!!getting()}
            options={offered()}
            onChange={(v) => void get(Number(v))}
          />
        </Show>
        <Show when={why()}>
          <span class="meta">{why()}</span>
        </Show>
      </div>
      <div class="ps-rows">
        <Index each={jdks.latest ?? []} fallback={<p class="ps-hint">None was found.</p>}>
          {(j) => (
            <div class="ps-row tall">
              <span class="ps-mark">
                <Icon name="cup" size={15} />
              </span>
              <div class="ps-name">
                <div>
                  {jdkName(j())}
                  <Show when={choice.latest?.jdk?.home === j().home}>
                    <span class="ps-used-here">Used by {repoName(root())}</span>
                  </Show>
                </div>
                <div class="meta mono">{j().home}</div>
              </div>
              <span class="meta">
                {j().sources.includes("added by hand")
                  ? "Added by hand"
                  : j().sources.includes("managed")
                    ? "Downloaded here"
                    : ""}
              </span>
              <Show when={j().sources.some((x) => x === "added by hand" || x === "managed")}>
                <button
                  type="button"
                  class="icon-btn"
                  title="Remove"
                  aria-label={`Remove ${jdkName(j())}`}
                  onClick={() => void away(j())}
                >
                  <Icon name="trash" size={14} />
                </button>
              </Show>
            </div>
          )}
        </Index>
      </div>
    </div>
  );

  // ---- problems -------------------------------------------------------------
  const help = (t: Trouble) => {
    if (t.act === "jdk") setPart(jdks.latest?.length ? "project" : "jdks");
    if (t.act === "load") void loadBuild(file());
    if (t.act === "help" && s()?.trouble)
      void import("../core/builds").then((b) =>
        b.helps(s()?.trouble ?? {}, root(), s()?.tool ?? "maven")[0]?.run(),
      );
    if (t.act === "file" && t.file) goTo(root(), t.file, t.line ?? 1);
    if (t.act === "wrapper")
      void import("../core/builds").then((b) => {
        const goals = s()?.tool === "gradle" ? ["wrapper"] : ["wrapper:wrapper"];
        const at = { root: root(), tool: s()?.tool ?? ("maven" as const), goals };
        void b.runGoals(at);
      });
  };
  const DOES = {
    help: "Fix",
    jdk: "Choose a JDK",
    load: "Load the project",
    wrapper: "Add one",
    file: "Show",
  };
  const Problems = () => (
    <div class="ps-page scroll">
      <h2>Problems</h2>
      <div class="ps-rows">
        <For each={wrong()} fallback={<p class="ps-hint">Nothing is wrong with this project.</p>}>
          {(t) => (
            <div class="ps-row tall">
              <span class={`ps-mark ${t.kind}`}>
                <Icon name={t.kind === "error" ? "error" : "warning"} size={15} />
              </span>
              <div class="ps-name">
                <div>{t.text}</div>
                <div class="meta">{t.about}</div>
              </div>
              <Show when={t.act === "help"}>
                <button
                  type="button"
                  class="btn ghost sm"
                  disabled={busy()}
                  onClick={() => help({ ...t, act: "load" })}
                >
                  Try again
                </button>
              </Show>
              <Show when={t.act}>
                {(a) => (
                  <button
                    type="button"
                    class="btn ghost sm"
                    disabled={a() === "load" && busy()}
                    onClick={() => help(t)}
                  >
                    {DOES[a()]}
                  </button>
                )}
              </Show>
            </div>
          )}
        </For>
        <Show when={s()?.notes.length}>
          <div class="ps-sub">What could not be read from the build files</div>
          <For each={s()?.notes}>{(n) => <p class="ps-note">{n}</p>}</For>
        </Show>
      </div>
    </div>
  );

  return (
    <div class="ps">
      <nav class="ps-nav" aria-label="Project structure">
        <Select
          label="Repository"
          value={root()}
          empty="No repository"
          options={[...new Set([root(), ...(repos() ?? [])])]
            .filter(Boolean)
            .map((r) => ({ value: r, label: repoName(r) }))}
          onChange={(r) => {
            setDir("");
            setRoot(r);
          }}
        />
        <For each={PARTS}>
          {(p) => (
            <button
              type="button"
              class="row"
              classList={{ on: part() === p.id }}
              aria-current={part() === p.id ? "page" : undefined}
              onClick={() => {
                setFind("");
                setPart(p.id);
              }}
            >
              <Icon name={p.icon} size={14} />
              <span class="grow">{p.label}</span>
              <Show when={p.id === "problems" && wrong().length}>
                <span class="thing-count num">{wrong().length}</span>
              </Show>
            </button>
          )}
        </For>
      </nav>
      <Switch>
        <Match when={part() === "jdks"}>
          <Jdks />
        </Match>
        <Match when={data.error && !s()}>
          <div class="ps-page">
            <h2>{repoName(root())}</h2>
            <p class="ps-hint">{message(data.error)}</p>
            <JdkPick />
          </div>
        </Match>
        <Match when={!s()}>
          <div class="ps-page">
            <p class="ps-hint">
              {root() ? "Reading the build files…" : "Open a Maven or Gradle project first."}
            </p>
          </div>
        </Match>
        <Match when={part() === "project"}>
          <Project />
        </Match>
        <Match when={part() === "modules"}>
          <Modules />
        </Match>
        <Match when={part() === "libraries"}>
          <Libraries />
        </Match>
        <Match when={part() === "problems"}>
          <Problems />
        </Match>
      </Switch>
    </div>
  );
}

function Find(p: { words: string; set: (w: string) => void; label: string }) {
  return (
    <label class="ps-find">
      <Icon name="search" size={13} />
      <input
        value={p.words}
        placeholder={p.label}
        aria-label={p.label}
        spellcheck={false}
        onInput={(e) => p.set(e.currentTarget.value)}
        onKeyDown={(e) => e.key === "Escape" && p.set("")}
      />
    </label>
  );
}
