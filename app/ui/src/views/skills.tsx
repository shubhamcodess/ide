/** Skills in one place: which there are, where they come from, which count, and what is in them. */
import { createEffect, createMemo, createSignal, For, on, onMount, Show } from "solid-js";
import { folderHere } from "../core/agents";
import { askConfirm } from "../core/confirm";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openWeb, pickFile, pickFolder } from "../core/os";
import { lastPart, tidy } from "../core/places";
import { locked } from "../core/prefs";
import { call } from "../core/rpc";
import {
  alwaysLocked,
  askForOne,
  forLocked,
  lent,
  refresh,
  type Skill,
  saidOf,
  setAlways,
  setFor,
  setOn,
  setShown,
  shown,
  skills,
  TEMPLATE,
  trouble,
  watchSkills,
  whence,
} from "../core/skills";
import { VendorMark } from "../kit/agentMarks";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Markdown } from "../kit/Markdown";
import { Rows } from "../kit/Rows";
import { OnOff } from "./agentParts";
import { bodyOf, SkillFiles } from "./skillFiles";
import { Thing, ThingGroup, Things } from "./things";
import { inWords, Whom } from "./whom";
import "./agents.css";
import "./kafka.css";
import "./toolsPage.css";
import "./mcp.css";
import "./skills.css";

const [width, setWidth] = remembered("skills.detail", 520);
const OFF = "ai.skills.off";
const WHICH = [
  ["all", "All"],
  ["always", "Always on"],
  ["some", "Only for some"],
] as const;
/** Which are listed; it stays while one goes to another page and back. */
const [which, setWhich] = createSignal<(typeof WHICH)[number][0]>("all");
const vendorNamed = (of: string) => (/claude/i.test(of) ? "claude" : of.toLowerCase());
const roots = () => {
  const r = folderHere();
  return r ? [r] : [];
};
async function quietly(cmd: string, params: object): Promise<boolean> {
  try {
    await call(cmd, { roots: roots(), ...params }, 60_000);
    await refresh();
    return true;
  } catch (e) {
    notify({ kind: "error", text: saidOf(e) });
    return false;
  }
}
async function take(s: Skill, replace = false) {
  const had = skills()?.some((x) => x.from === "own" && x.name === s.name);
  if (had && !replace) {
    const yes = await askConfirm({
      title: `Replace your ${s.name}?`,
      body: "You have a skill of this name. What is in it now is deleted.",
      action: "Replace",
    });
    if (!yes) return;
  }
  if (await quietly("ai.skills.take", { dir: s.dir, sum: s.sum, replace: !!had }))
    setShown(skills()?.find((x) => x.from === "own" && x.name === s.name)?.dir ?? "");
}
async function remove(s: Skill) {
  if (s.from === "project") {
    const root = s.root ?? "";
    const yes = await askConfirm({
      title: `Delete ${s.name} from ${lastPart(root)}?`,
      body: `Its folder ${tidy(s.dir)} goes to the trash. If the project is shared, it is gone for the others too once you commit that.`,
      action: "Delete",
    });
    if (!yes) return;
    const below = s.dir.slice(root.length).replace(/^[\\/]+/, "");
    const files = await import("./treeActions");
    await files.remove(root, [below], () => void refresh());
    return;
  }
  const yes = await askConfirm({
    title: `Delete ${s.name}?`,
    body: "Its folder is deleted from this computer, and agents get it no more.",
    action: "Delete",
  });
  if (yes) await quietly("ai.skills.remove", { name: s.name });
}
const switchable = (s: Skill) => s.stands === "on" || s.stands === "off";
/** What is to know about it beside its purpose. */
const word = (s: Skill): [string, string] | null =>
  s.problem
    ? ["bad", s.problem]
    : s.stands === "asks"
      ? ["warn", "Has programs: look at it once before agents get it"]
      : s.stands === "barred"
        ? ["", "Not used: it has programs, and Settings, Skills lets none with programs be used"]
        : s.stands === "behind"
          ? ["", "Not used: another one of this name goes first"]
          : null;

export function Skills() {
  const [words, setWords] = createSignal("");
  const [form, setForm] = createSignal<{ of?: Skill; text: string } | null>(null);
  const [bring, setBring] = createSignal(false);
  const [brought, setBrought] = createSignal<{ from: string; list: Skill[] } | null>(null);
  onMount(watchSkills);
  createEffect(on(folderHere, () => void refresh(), { defer: true }));
  const fits = (s: Skill) => {
    const w = words().trim().toLowerCase();
    if (which() === "always" && !(s.always && s.stands === "on")) return false;
    if (which() === "some" && !(inWords(s.for) && s.stands !== "elsewhere")) return false;
    return !w || `${s.name} ${s.about}`.toLowerCase().includes(w);
  };
  const all = createMemo(() => (skills() ?? []).filter(fits));
  const own = () => all().filter((s) => s.from === "own");
  const ides = () => all().filter((s) => s.from === "ide");
  const projects = () => [
    ...new Set(
      all()
        .filter((s) => s.from === "project")
        .map((s) => s.root ?? ""),
    ),
  ];
  const tools = () => [
    ...new Set(
      all()
        .filter((s) => s.from === "tool")
        .map((s) => s.of),
    ),
  ];
  const one = createMemo(() =>
    [...(skills() ?? []), ...(brought()?.list ?? [])].find((s) => s.dir === shown()),
  );
  const edit = async (s: Skill) => {
    try {
      const r = await call<{ text: string }>("ai.skills.read", { roots: roots(), dir: s.dir });
      setForm({ of: s, text: r.text });
    } catch (e) {
      notify({ kind: "error", text: saidOf(e) });
    }
  };
  const lasts = (s: Skill): MenuEntry[] =>
    s.stands === "on"
      ? [
          {
            label: "Always on",
            about: "Counts for every message, in every session",
            checked: !!s.always,
            disabled: alwaysLocked(),
            reason: "Your organisation decides this",
            run: () => void setAlways(s.name, !s.always),
          },
          "-",
        ]
      : [];
  const menu = (s: Skill): MenuEntry[] => [...lasts(s), ...deeds(s)];
  const deeds = (s: Skill): MenuEntry[] =>
    s.from === "own"
      ? [
          { label: "Change it…", icon: "edit", run: () => void edit(s) },
          {
            label: folderHere() ? `Copy to ${lastPart(folderHere())}` : "Copy to the project",
            about: "Whoever has the project gets it too",
            disabled: !folderHere(),
            reason: "Open a project first",
            run: () => void quietly("ai.skills.give", { name: s.name, root: folderHere() }),
          },
          "-",
          { label: "Delete…", danger: true, run: () => void remove(s) },
        ]
      : [
          { label: "Copy to yours", icon: "plus", run: () => void take(s) },
          ...(s.from === "project" && s.root
            ? (["-", { label: "Delete…", danger: true, run: () => void remove(s) }] as MenuEntry[])
            : []),
        ];
  const row = (s: () => Skill) => (
    <Thing
      name={s().name}
      sign={<Icon name="skill" size={14} />}
      says={
        <Show when={word(s())} fallback={s().about}>
          {(w) => <span class={`mcp-word ${w()[0]}`}>{w()[1]}</span>}
        </Show>
      }
      hint={[word(s())?.[1], s().about, tidy(s().dir)].filter(Boolean).join("\n")}
      dim={["off", "behind", "barred"].includes(s().stands)}
      chosen={shown() === s().dir}
      open={() => setShown(shown() === s().dir ? "" : s().dir)}
      remove={
        s().from === "own" || (s().from === "project" && s().root)
          ? () => void remove(s())
          : undefined
      }
      menu={
        s().from === "tool"
          ? undefined
          : (x, y, by) => openContextMenu(x, y, menu(s()), by ? { back: by } : undefined)
      }
    >
      <Show when={switchable(s()) && inWords(s().for)}>
        {(w) => (
          <span class="meta truncate skills-for" title={w()}>
            {w()}
          </span>
        )}
      </Show>
      <Show when={s().always && s().stands === "on"}>
        <span class="meta" title="Counts for every message, in every session">
          Always on
        </span>
      </Show>
      <Show when={s().stands === "elsewhere"}>
        <button
          type="button"
          class="btn sm"
          aria-label={`Look at ${s().name}`}
          onClick={() => setShown(s().dir)}
        >
          Look…
        </button>
      </Show>
      <Show when={s().stands === "asks"}>
        <button type="button" class="btn sm" onClick={() => setShown(s().dir)}>
          Look…
        </button>
      </Show>
      <Show when={switchable(s())}>
        <OnOff
          label={`${s().name} for agents`}
          on={s().stands === "on"}
          off={locked().includes(OFF)}
          set={(on) =>
            void setOn(
              s().name,
              on,
              (skills() ?? []).filter((x) => x.stands === "off").map((x) => x.name),
            ).then(refresh)
          }
        />
      </Show>
    </Thing>
  );
  const rows = (list: Skill[]) => (
    <Rows each={list} by={(s) => s.dir}>
      {(s) => row(s)}
    </Rows>
  );
  const anew = (by: HTMLElement) => {
    const r = by.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "Write one", icon: "edit", run: () => setForm({ text: TEMPLATE }) },
        {
          label: "Let an agent write one",
          icon: "agent",
          about: "You read it before it is kept",
          run: askForOne,
        },
        {
          label: "Bring one in…",
          icon: "folder",
          about: "From a folder, an archive or a Git address",
          run: () => setBring(true),
        },
      ],
      { back: by },
    );
  };
  return (
    <Show
      when={form()}
      keyed
      fallback={
        <div class="mcp">
          <div class="mcp-in">
            <div class="mcp-list scroll">
              <div class="things-page">
                <Show when={trouble()}>
                  <p class="view-empty s-danger">{trouble()}</p>
                </Show>
                <Show when={!lent()}>
                  <p class="view-empty">
                    Skills are switched off for agents in Settings, Agents, at the tools they get.
                  </p>
                </Show>
                <div class="skills-search">
                  <Icon name="search" size={14} />
                  <input
                    aria-label="Search the skills"
                    placeholder="Search the skills"
                    spellcheck={false}
                    value={words()}
                    onInput={(e) => setWords(e.currentTarget.value)}
                  />
                  <fieldset class="segmented" aria-label="Which skills">
                    <For each={WHICH}>
                      {([id, title]) => (
                        <button
                          type="button"
                          class="btn sm"
                          classList={{ on: which() === id }}
                          aria-pressed={which() === id}
                          onClick={() => setWhich(id)}
                        >
                          {title}
                        </button>
                      )}
                    </For>
                  </fieldset>
                </div>
                <Show when={bring()}>
                  <Bring
                    found={(from, list) => {
                      setBrought({ from, list });
                      setShown(list.length === 1 ? (list[0]?.dir ?? "") : "");
                    }}
                    close={() => {
                      setBring(false);
                      setBrought(null);
                    }}
                  />
                </Show>
                <Things label="Skills">
                  <Show when={brought()}>
                    {(b) => (
                      <ThingGroup
                        title={`In ${lastPart(b().from) || b().from}`}
                        says="Nothing of it is used before you look at one and take it."
                        count={b().list.length}
                      >
                        {rows(b().list)}
                      </ThingGroup>
                    )}
                  </Show>
                  <ThingGroup
                    title="Yours"
                    says="For every agent and project, unless you choose for whom."
                    count={own().length}
                    add={{ label: "New skill", run: anew, menu: true }}
                  >
                    <Show
                      when={own().length}
                      fallback={
                        <Show when={skills()}>
                          <p class="thing-none">
                            {words()
                              ? "None with these words."
                              : which() === "always"
                                ? "None of yours. One that is always on counts for every message: right-click a skill to choose it."
                                : which() === "some"
                                  ? "None of yours. Open a skill to choose which agents and projects get it."
                                  : "None yet. A skill tells agents once how you do a kind of work: a release note, a migration, a test of a Kafka listener in Java or Kotlin."}
                          </p>
                        </Show>
                      }
                    >
                      {rows(own())}
                    </Show>
                  </ThingGroup>
                  <For each={projects()}>
                    {(root) => {
                      const its = () =>
                        all().filter((s) => s.root === root && s.from === "project");
                      return (
                        <ThingGroup
                          title={`In ${lastPart(root)}`}
                          says="They come with the project, and go before yours of the same name."
                          count={its().length}
                        >
                          {rows(its())}
                        </ThingGroup>
                      );
                    }}
                  </For>
                  <Show when={ides().length}>
                    <ThingGroup
                      title="Come with this app"
                      says="They know its tools. Copy one to yours to change it; yours goes first."
                      count={ides().length}
                    >
                      {rows(ides())}
                    </ThingGroup>
                  </Show>
                  <For each={tools()}>
                    {(of) => {
                      const its = () => all().filter((s) => s.of === of && s.from === "tool");
                      return (
                        <ThingGroup
                          title={of === "Several agents" ? "In ~/.agents" : `In ${of}`}
                          says={
                            of === "Several agents"
                              ? "Some agents read these by themselves. Take one to give it to every agent."
                              : `Only ${of} has these. Take one to give it to every agent.`
                          }
                          sign={
                            of === "Several agents" ? undefined : (
                              <VendorMark vendor={vendorNamed(of)} size={14} />
                            )
                          }
                          count={its().length}
                        >
                          {rows(its())}
                        </ThingGroup>
                      );
                    }}
                  </For>
                </Things>
              </div>
            </div>
            <Show when={one()?.dir} keyed>
              <Grip
                label="Width of the details"
                size={width()}
                min={300}
                max={900}
                grows="left"
                set={setWidth}
              />
              <Detail
                s={one() as Skill}
                width={width()}
                edit={() => void edit(one() as Skill)}
                menu={menu}
              />
            </Show>
          </div>
        </div>
      }
    >
      {(f) => (
        <Edit
          of={f.of}
          text={f.text}
          done={(name) => {
            setForm(null);
            if (name)
              void refresh().then(() =>
                setShown(skills()?.find((s) => s.from === "own" && s.name === name)?.dir ?? ""),
              );
          }}
        />
      )}
    </Show>
  );
}

/** A folder, an archive or an address; what is in it is shown, nothing is used yet. */
function Bring(props: { found: (from: string, list: Skill[]) => void; close: () => void }) {
  const [from, setFrom] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const look = async (source: string) => {
    if (!source.trim() || busy()) return;
    setFrom(source);
    setBusy(true);
    setWhy("");
    try {
      const r = await call<{ skills: Skill[] }>("ai.skills.fetch", { source }, 180_000);
      props.found(source, r.skills);
    } catch (e) {
      setWhy(saidOf(e));
    }
    setBusy(false);
  };
  const pick = async (what: typeof pickFile) => {
    const p = await what();
    if (p) void look(p);
  };
  return (
    <form
      class="skills-bring"
      aria-label="Bring a skill in"
      onSubmit={(e) => {
        e.preventDefault();
        void look(from());
      }}
    >
      <div class="skills-line">
        <input
          class="input grow"
          aria-label="Address or path"
          placeholder="https://github.com/team/skills, or a path"
          spellcheck={false}
          autofocus
          value={from()}
          onInput={(e) => setFrom(e.currentTarget.value)}
        />
        <button type="submit" class="btn primary" disabled={busy() || !from().trim()}>
          {busy() ? "Looking…" : "Look"}
        </button>
        <button type="button" class="btn" disabled={busy()} onClick={() => void pick(pickFolder)}>
          Folder…
        </button>
        <button type="button" class="btn" disabled={busy()} onClick={() => void pick(pickFile)}>
          Archive…
        </button>
        <button
          type="button"
          class="icon-btn"
          aria-label="Close"
          title="Close"
          onClick={props.close}
        >
          <Icon name="close" size={14} />
        </button>
      </div>
      <Show
        when={why()}
        fallback={<p class="meta">You see what is in it before anything is used.</p>}
      >
        <p class="s-danger selectable">{why()}</p>
      </Show>
    </form>
  );
}

function Detail(props: {
  s: Skill;
  width: number;
  edit: () => void;
  menu: (s: Skill) => MenuEntry[];
}) {
  // The list may have lost it a moment ago.
  const s = createMemo<Skill>((was) => props.s ?? was, props.s);
  const foreign = () => s().stands === "elsewhere";
  const whom = () => ({ agents: s().for?.agents ?? [], projects: s().for?.projects ?? [] });
  return (
    <aside
      class="activity-detail mcp-detail"
      style={{ "--wide": `${props.width}px` }}
      aria-label={s().name}
    >
      <div class="activity-detail-head">
        <span class="strong truncate grow">
          {s().name} <span class="meta">{whence(s()) === "brought" ? "" : whence(s())}</span>
        </span>
        <Show when={s().from === "own"}>
          <button type="button" class="btn sm" onClick={props.edit}>
            Change
          </button>
        </Show>
        <Show when={foreign()}>
          <button type="button" class="btn primary sm" onClick={() => void take(s())}>
            Take it
          </button>
        </Show>
        <Show when={s().stands === "asks"}>
          <button
            type="button"
            class="btn primary sm"
            title="Agents may use it as it is now. When it changes you are asked again."
            onClick={() => void quietly("ai.skills.allow", { dir: s().dir, sum: s().sum })}
          >
            Allow it
          </button>
        </Show>
        <Show when={!foreign()}>
          <button
            type="button"
            class="icon-btn"
            aria-label="More"
            title="More"
            aria-haspopup="menu"
            onClick={(e) => {
              const b = e.currentTarget.getBoundingClientRect();
              openContextMenu(b.right, b.bottom, props.menu(s()), { back: e.currentTarget });
            }}
          >
            <Icon name="more" size={14} />
          </button>
        </Show>
      </div>
      <p>{s().about}</p>
      <p class="meta selectable">{tidy(s().dir)}</p>
      <Show when={s().problem}>
        <p class="s-danger">Its form is not right: {s().problem}</p>
      </Show>
      <Show when={s().programs.length && (foreign() || s().stands === "asks")}>
        <p class="s-warn">
          It has programs: {s().programs.join(", ")}. Read them first. An agent that runs one still
          asks as for any command.
        </p>
      </Show>
      <Show when={!foreign() && s().stands !== "behind"}>
        <section class="skills-whom" aria-label={`Who gets ${s().name}`}>
          <h4>For</h4>
          <Whom
            at={whom()}
            off={forLocked(s().name)}
            set={(w) => void setFor(s().name, { ...whom(), ...w })}
          />
          <p class="meta">
            {forLocked(s().name)
              ? "Your organisation decides this."
              : "Pick it for a message, or switch it on in a session, and that agent gets it all the same."}
          </p>
        </section>
      </Show>
      <SkillFiles dir={s().dir} files={s().files} programs={s().programs} sum={s().sum} />
    </aside>
  );
}

interface Beside {
  path: string;
  /** Its text, once it was read or written. */
  text?: string;
  /** A file of this computer that is copied when the skill is kept. */
  from?: string;
  /** It is not kept as it is now. */
  fresh?: boolean;
  /** It cannot be shown as text. */
  why?: string;
}
const MAIN = "SKILL.md";
const isWords = (path: string) => /\.(md|markdown)$/i.test(path);
const isProgram = (path: string) =>
  /\.(sh|bash|zsh|ps1|bat|cmd|py|rb|m?[jt]s|kts|java|groovy)$/i.test(path);

/** One's own, as the files it is: whatever else stands in its head stays. */
function Edit(props: { of?: Skill; text: string; done: (name?: string) => void }) {
  const [text, setText] = createSignal(props.text);
  const [files, setFiles] = createSignal<Beside[]>(
    (props.of?.files ?? []).map((path) => ({ path })),
  );
  const [gone, setGone] = createSignal<string[]>([]);
  const [at, setAt] = createSignal(MAIN);
  /** The name of a file that is about to be added; `from` when it is copied. */
  const [adding, setAdding] = createSignal<{ path: string; from?: string } | null>(null);
  const [look, setLook] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const file = () => files().find((f) => f.path === at());
  const now = () => (at() === MAIN ? text() : file()?.text);
  const put = (path: string, more: Partial<Beside>) =>
    setFiles((l) => l.map((f) => (f.path === path ? { ...f, ...more } : f)));
  const open = (path: string) => {
    setAt(path);
    if (!isWords(path)) setLook(false);
    const f = files().find((x) => x.path === path);
    if (!f || f.text !== undefined || f.from || !props.of) return;
    call<{ text: string }>("ai.skills.read", {
      roots: roots(),
      dir: props.of.dir,
      file: path,
    }).then(
      (r) => put(path, { text: r.text }),
      (e) => put(path, { why: saidOf(e) }),
    );
  };
  const pick = async () => {
    const from = await pickFile();
    if (!from) return;
    const name = from.split(/[\\/]/).pop() ?? "";
    setAdding({ path: isProgram(name) ? `scripts/${name}` : name, from });
  };
  const add = () => {
    const a = adding();
    const path = a?.path.trim() ?? "";
    if (!a || !path) return;
    if (path === MAIN || files().some((f) => f.path === path))
      return setWhy(`There is a file ${path} already`);
    const text = a.from
      ? undefined
      : /\.(sh|bash)$/.test(path)
        ? "#!/usr/bin/env bash\nset -euo pipefail\n\n"
        : "";
    setFiles((l) => [...l, { path, from: a.from, text, fresh: true }]);
    setAdding(null);
    setWhy("");
    open(path);
  };
  const drop = (path: string) => {
    if (props.of?.files.includes(path)) setGone((l) => [...new Set([...l, path])]);
    setFiles((l) => l.filter((f) => f.path !== path));
    if (at() === path) setAt(MAIN);
  };
  const save = async () => {
    try {
      const r = await call<{ name: string }>("ai.skills.save", {
        text: text(),
        was: props.of?.name,
        files: files()
          .filter((f) => f.fresh)
          .map(({ path, text, from }) => ({ path, text, from })),
        gone: gone(),
      });
      props.done(r.name);
    } catch (e) {
      setWhy(saidOf(e));
    }
  };
  const leave = async () => {
    if (text() !== props.text || gone().length || files().some((f) => f.fresh)) {
      const yes = await askConfirm({
        title: "Leave without keeping it?",
        body: "What you wrote is lost.",
        action: "Leave",
      });
      if (!yes) return;
    }
    props.done();
  };
  const more = (by: HTMLElement) => {
    const r = by.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        {
          label: "New file…",
          icon: "plus",
          about: "A script, a template, more words",
          run: () => setAdding({ path: "scripts/" }),
        },
        {
          label: "From this computer…",
          icon: "attach",
          about: "It is copied into the skill",
          run: () => void pick(),
        },
      ],
      { back: by },
    );
  };
  return (
    <form
      class="skills-edit"
      aria-label={props.of ? `Change ${props.of.name}` : "New skill"}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if (e.key === "s" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          e.stopPropagation();
          void save();
        }
      }}
    >
      <div class="skills-line">
        <h3 class="grow truncate">{props.of ? props.of.name : "New skill"}</h3>
        <Show when={isWords(at())}>
          <div class="segmented">
            <button
              type="button"
              class="btn sm"
              classList={{ on: !look() }}
              aria-pressed={!look()}
              onClick={() => setLook(false)}
            >
              Text
            </button>
            <button
              type="button"
              class="btn sm"
              classList={{ on: look() }}
              aria-pressed={look()}
              onClick={() => setLook(true)}
            >
              Preview
            </button>
          </div>
        </Show>
      </div>
      <fieldset class="mcp-links skills-files" aria-label="Files of the skill">
        <For each={[MAIN, ...files().map((f) => f.path)]}>
          {(f) => (
            <span class="skills-file" classList={{ on: at() === f }}>
              <button
                type="button"
                class="btn ghost sm"
                aria-pressed={at() === f}
                onClick={() => open(f)}
              >
                <Icon name={isProgram(f) ? "terminal" : "page"} size={12} />
                <span class="truncate">{f}</span>
              </button>
              <Show when={f !== MAIN}>
                <button
                  type="button"
                  class="icon-btn"
                  title="Take it out of the skill"
                  aria-label={`Remove ${f}`}
                  onClick={() => drop(f)}
                >
                  <Icon name="close" size={10} />
                </button>
              </Show>
            </span>
          )}
        </For>
        <button
          type="button"
          class="btn ghost sm"
          aria-haspopup="menu"
          onClick={(e) => more(e.currentTarget)}
        >
          <Icon name="plus" size={12} />
          Add a file
        </button>
      </fieldset>
      <Show when={adding()}>
        {(a) => (
          <div class="skills-line">
            <input
              class="input mono grow"
              aria-label="Name of the file in the skill"
              placeholder="scripts/check.sh"
              spellcheck={false}
              ref={(el) => requestAnimationFrame(() => el.focus())}
              value={a().path}
              onInput={(e) => setAdding({ ...a(), path: e.currentTarget.value })}
              onKeyDown={(e) => {
                if (e.key === "Enter") add();
                else if (e.key === "Escape") setAdding(null);
                else return;
                e.preventDefault();
                e.stopPropagation();
              }}
            />
            <button type="button" class="btn" onClick={add}>
              Add
            </button>
            <button type="button" class="btn ghost" onClick={() => setAdding(null)}>
              Cancel
            </button>
          </div>
        )}
      </Show>
      <p class="meta">
        {at() === MAIN
          ? files().length
            ? "Name each file in the text, and say when it is of use: an agent reads or runs it only then."
            : "The description is all an agent sees until the skill fits its task: say what it does and when to use it. The name has small letters, digits and hyphens."
          : isProgram(at())
            ? "An agent that runs it asks you, as for any command."
            : "An agent reads it when the text of the skill names it."}
      </p>
      <Show
        when={now() !== undefined}
        fallback={
          <p class="meta grow selectable">
            {file()?.from
              ? `${tidy(file()?.from ?? "")} is copied when you keep the skill.`
              : file()?.why}
          </p>
        }
      >
        <Show
          when={look() && isWords(at())}
          fallback={
            <textarea
              class="input mono"
              aria-label={at() === MAIN ? "Text of the skill" : `Text of ${at()}`}
              spellcheck={false}
              value={now()}
              onInput={(e) => {
                const t = e.currentTarget.value;
                if (at() === MAIN) setText(t);
                else put(at(), { text: t, fresh: true });
                setWhy("");
              }}
            />
          }
        >
          <div class="skills-text scroll">
            <Markdown
              text={at() === MAIN ? bodyOf(text()) : (now() ?? "")}
              open={(u) => void openWeb(u)}
              code
            />
          </div>
        </Show>
      </Show>
      <Show when={why()}>
        <p class="s-danger" role="alert">
          It cannot be kept: {why()}
        </p>
      </Show>
      <div class="mcp-links">
        <button type="submit" class="btn primary">
          Keep it
        </button>
        <button type="button" class="btn ghost" onClick={() => void leave()}>
          Cancel
        </button>
      </div>
    </form>
  );
}
