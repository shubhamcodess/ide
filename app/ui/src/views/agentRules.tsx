/** Instructions: one's own, the files that are read, and the whole as one agent gets it (ADR-0130). */

import { createEffect, createMemo, createSignal, For, on, onMount, Show } from "solid-js";
import { accounts, current, folderHere, loadAccounts, nameOf } from "../core/agents";
import { askConfirm } from "../core/confirm";
import { ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { lastPart, tidy } from "../core/places";
import { setPlugin } from "../core/plugins";
import { call } from "../core/rpc";
import {
  aboutTokens,
  askForDraft,
  asWhom,
  counts,
  drop,
  FROM,
  globsOf,
  keep,
  type Merged,
  NEW,
  ofPlugins,
  type Part,
  type Rule,
  refresh,
  rootsHere,
  rules,
  SENT,
  setAsWhom,
  tick,
  trouble,
  watchRules,
} from "../core/rules";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Markdown } from "../kit/Markdown";
import { Rows } from "../kit/Rows";
import { Select } from "../kit/Select";
import { Group, OnOff } from "./agentParts";
import { ReadyGroup } from "./ready";
import { Thing, ThingGroup, Things } from "./things";
import { inWords, Whom } from "./whom";
import "./agents.css";
import "./kafka.css";
import "./toolsPage.css";
import "./mcp.css";
import "./skills.css";

const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));
const quietly = (work: Promise<unknown>) =>
  work.catch((e) => notify({ kind: "error", text: saidOf(e) }));
const firstLine = (text: string) =>
  text
    .split("\n")
    .map((l) => l.replace(/^[#>*\-\s]+/, "").trim())
    .find(Boolean) ?? "";
const open = (path: string) => {
  const at = relative(path);
  if (at) goTo(at.root, at.path, 1);
};

async function remove(r: Rule) {
  const yes = await askConfirm({
    title: `Delete ${r.title}?`,
    body: "Its file is deleted from this computer, and agents are told it no more.",
    action: "Delete",
  });
  if (yes) await quietly(drop(r.id));
}

export function AgentRules() {
  const [form, setForm] = createSignal<Rule | null>(null);
  onMount(() => {
    watchRules();
    if (!accounts()) void loadAccounts().catch(() => undefined);
  });
  createEffect(
    on([() => rootsHere().join("\n"), folderHere], () => void refresh(), { defer: true }),
  );
  const menu = (r: Rule): MenuEntry[] => [
    { label: "Change it…", icon: "edit", run: () => setForm(r) },
    {
      label: "Copy it",
      icon: "plus",
      run: () => setForm({ ...r, id: "", title: `${r.title} (copy)` }),
    },
    "-",
    { label: "Delete…", danger: true, run: () => void remove(r) },
  ];
  const row = (r: () => Rule) => (
    <Thing
      name={r().title}
      sign={<Icon name="page" size={14} />}
      says={
        <Show when={r().problem} fallback={firstLine(r().text)}>
          {(p) => <span class="mcp-word bad">Told to nobody: {p()}</span>}
        </Show>
      }
      hint={[r().problem, firstLine(r().text), tidy(r().path ?? "")].filter(Boolean).join("\n")}
      dim={r().off || !counts()}
      open={() => setForm(r())}
      remove={() => void remove(r())}
      menu={(x, y, by) => openContextMenu(x, y, menu(r()), by ? { back: by } : undefined)}
    >
      <Show when={[inWords(r()), r().files.join(", ")].filter(Boolean).join(", ")}>
        {(w) => (
          <span class="meta truncate skills-for" title={w()}>
            {w()}
          </span>
        )}
      </Show>
      <OnOff
        label={`${r().title} for agents`}
        on={!r().off}
        off={!!r().problem || !counts()}
        set={(is) => void quietly(keep({ ...r(), off: !is }))}
      />
    </Thing>
  );
  const anew = (by: HTMLElement) => {
    const r = by.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "Write one", icon: "edit", run: () => setForm(NEW) },
        {
          label: "Write it from this project",
          icon: "agent",
          about: "An agent drafts an AGENTS.md; you read it before it is kept",
          disabled: !folderHere(),
          reason: "Open a project first",
          run: askForDraft,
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
        <div class="scroll rules">
          <div class="things-page">
            <Show when={trouble()}>
              <p class="s-danger">{trouble()}</p>
            </Show>
            <Things label="Instructions">
              <ThingGroup
                title="Yours"
                says={
                  counts()
                    ? "For every agent and project, unless you choose for whom."
                    : "Not told: they are switched off in Settings, Instructions."
                }
                count={rules()?.length}
                add={{ label: "New instruction", run: anew, menu: true }}
              >
                <Show
                  when={rules()?.length}
                  fallback={
                    <Show when={rules()}>
                      <p class="thing-none">
                        None yet. Say once how you want agents to work: answer in short, no new
                        libraries without asking, tests in Java and Kotlin beside every change.
                      </p>
                    </Show>
                  }
                >
                  <Rows each={rules() ?? []} by={(r) => r.id}>
                    {(r) => row(r)}
                  </Rows>
                </Show>
              </ThingGroup>
              <ReadyGroup
                of="instructions"
                counts={counts()}
                again={refresh}
                copy={(title, text) => setForm({ ...NEW, title, text })}
              />
              <For each={ofPlugins()}>
                {(p) => (
                  <ThingGroup
                    title={`From the plugin ${p.title}`}
                    says="They count while it is on. Copy one to yours to change it."
                    sign={<Icon name="plugin" size={14} />}
                    count={p.rules.length}
                  >
                    <For each={p.rules}>
                      {(r, n) => (
                        <Thing
                          name={r.title}
                          sign={<Icon name="page" size={14} />}
                          says={r.problem || firstLine(r.text)}
                          hint={r.text}
                          dim={!p.on[n()] || !counts()}
                          menu={(x, y, by) =>
                            openContextMenu(
                              x,
                              y,
                              [
                                {
                                  label: "Copy to yours",
                                  icon: "plus",
                                  run: () => setForm({ ...NEW, title: r.title, text: r.text }),
                                },
                              ],
                              by ? { back: by } : undefined,
                            )
                          }
                        >
                          <OnOff
                            label={`${r.title} for agents`}
                            on={!!p.on[n()]}
                            off={!counts()}
                            set={(on) =>
                              void quietly(
                                setPlugin(p.name, { part: `text:${r.id}`, on }).then(refresh),
                              )
                            }
                          />
                        </Thing>
                      )}
                    </For>
                  </ThingGroup>
                )}
              </For>
            </Things>
            <Whole edit={(path) => setForm(rules()?.find((r) => r.path === path) ?? null)} />
          </div>
        </div>
      }
    >
      {(f) => <Edit of={f} done={() => setForm(null)} />}
    </Show>
  );
}

/** All of it, as one account is told it, or as this session was. */
function Whole(props: { edit: (path: string) => void }) {
  const known = () => (accounts() ?? []).filter((a) => a.allowed);
  const sent = () => asWhom() === SENT && !!current();
  const agent = () => {
    const here = current()?.agent ?? "";
    const all = known();
    return (all.find((a) => a.id === asWhom()) ?? all.find((a) => a.id === here) ?? all[0])?.id;
  };
  const place = createMemo(() => {
    const [repo, ...also] = rootsHere();
    return { repo, also, workspace: ws()?.root, agent: agent() };
  });
  const all = loaded(
    () => ({ ...place(), tick: tick() }),
    () => call<Merged>("ai.instructions", place()),
  );
  const was = loaded(
    () => (sent() ? { chat: current()?.chat, at: current()?.running, tick: tick() } : null),
    (q) => call<{ text: string | null }>("ai.chat.rules", { chat: q.chat }),
  );
  const itself = () => [
    ...new Set(
      all()
        ?.sections.filter((s) => s.itself && s.path)
        .map((s) => s.path as string),
    ),
  ];
  const at = (path: string | null, level: Part["level"]) =>
    path ? `${lastPart(path)} (${FROM[level].toLowerCase()})` : FROM[level].toLowerCase();
  return (
    <Group
      title="What an agent is told"
      says={
        sent()
          ? "As this session was told last."
          : "What is nearest counts: the project before yours."
      }
      end={
        <div class="rules-as">
          <Show when={all() && !sent()}>
            <span class="meta num" title="Reckoned at four letters a token">
              {aboutTokens(all()?.text.length ?? 0)}
            </span>
          </Show>
          <Select
            label="As whom"
            value={sent() ? SENT : (agent() ?? "")}
            options={[
              ...known().map((a) => ({ value: a.id, label: nameOf(a.id) })),
              ...(current()
                ? [{ value: SENT, label: "This session", about: "What was sent to it" }]
                : []),
            ]}
            onChange={setAsWhom}
          />
        </div>
      }
    >
      <div class="rules-whole">
        <Show
          when={!sent()}
          fallback={
            <Show
              when={was()?.text}
              fallback={
                <p class="meta">
                  {was()?.text === ""
                    ? "It was told no instructions."
                    : was()
                      ? "Nothing was sent yet, or it was before this could be seen."
                      : "Reading…"}
                </p>
              }
            >
              {(t) => <Markdown text={t()} open={(url) => void openWeb(url)} />}
            </Show>
          }
        >
          <div class="rules-files">
            <For
              each={all()?.sources.filter(
                (s, i, l) =>
                  s.path && s.level !== "own" && l.findIndex((x) => x.path === s.path) === i,
              )}
            >
              {(s) => (
                <button
                  type="button"
                  class="btn ghost sm"
                  disabled={!relative(s.path ?? "")}
                  title={s.path ?? ""}
                  onClick={() => open(s.path ?? "")}
                >
                  <Icon name="page" size={12} />
                  {FROM[s.level]}: {tidy(s.path ?? "")}
                </button>
              )}
            </For>
          </div>
          <For each={itself()}>
            {(p) => (
              <p class="meta">
                {nameOf(agent() ?? "")} reads {lastPart(p)} by itself, so it is not told twice.
              </p>
            )}
          </For>
          <For each={all()?.refused}>
            {(r) => (
              <p class="s-danger">
                {r.heading} of {FROM[r.level].toLowerCase()} is not used: your organisation has
                locked this heading.
              </p>
            )}
          </For>
          <For each={all()?.replaced}>
            {(r) => (
              <p class="s-warn">
                “{r.heading}” is said in two ways: that of {at(r.by_path, r.by)} counts, that of{" "}
                {at(r.path, r.level)} does not.
              </p>
            )}
          </For>
          <Show
            when={all()?.sections.length}
            fallback={
              <p class="meta">
                {all()
                  ? "Nothing yet. What every agent should know about a project goes into its AGENTS.md."
                  : "Reading…"}
              </p>
            }
          >
            <For each={all()?.sections.filter((s) => s.heading || s.body)}>
              {(s) => (
                <section class="rules-part" classList={{ dim: s.itself }}>
                  <header>
                    <h3 class="grow">{s.heading || "At the beginning"}</h3>
                    <Show when={s.itself}>
                      <span class="meta">Reads it by itself</span>
                    </Show>
                    <Show when={s.locked}>
                      <span class="meta">
                        <Icon name="lock" size={12} /> Locked
                      </span>
                    </Show>
                    <Show when={s.level === "own" && s.path}>
                      {(p) => (
                        <button
                          type="button"
                          class="btn ghost sm"
                          aria-label={`Change ${s.heading}`}
                          onClick={() => props.edit(p())}
                        >
                          Change
                        </button>
                      )}
                    </Show>
                    <span class="meta" title={s.path ?? ""}>
                      {FROM[s.level]}
                    </span>
                  </header>
                  <Markdown text={s.body} open={(url) => void openWeb(url)} />
                </section>
              )}
            </For>
          </Show>
        </Show>
      </div>
    </Group>
  );
}

function Edit(props: { of: Rule; done: () => void }) {
  const first = props.of;
  const [r, setR] = createSignal<Rule>({ ...first });
  const [globs, setGlobs] = createSignal(first.files.join(", "));
  const [look, setLook] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const put = (more: Partial<Rule>) => setR({ ...r(), ...more });
  const now = () => ({ ...r(), files: globsOf(globs()) });
  const save = async () => {
    try {
      await keep(now());
      props.done();
    } catch (e) {
      setWhy(saidOf(e));
    }
  };
  const leave = async () => {
    if (JSON.stringify(now()) !== JSON.stringify(first)) {
      const yes = await askConfirm({
        title: "Leave without keeping it?",
        body: "What you wrote is lost.",
        action: "Leave",
      });
      if (!yes) return;
    }
    props.done();
  };
  return (
    <form
      class="skills-edit rules-edit"
      aria-label={first.id ? `Change ${first.title}` : "New instruction"}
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
        <input
          class="input grow"
          aria-label="Title"
          placeholder="Title, such as Tests"
          maxlength={100}
          ref={(el) => requestAnimationFrame(() => !first.title && el.focus())}
          value={r().title}
          onInput={(e) => put({ title: e.currentTarget.value })}
        />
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
      </div>
      <Show when={r().problem}>
        <p class="s-warn">
          The head of its file cannot be read, so for whom it is was lost: {r().problem}
        </p>
      </Show>
      <Show
        when={!look()}
        fallback={
          <div class="scroll skills-text">
            <Markdown text={r().text} open={(url) => void openWeb(url)} />
          </div>
        }
      >
        <textarea
          class="input"
          aria-label="Words of the instruction"
          placeholder="What agents should do or leave, in few words. They get it with every session, so only what they cannot see in the code."
          value={r().text}
          onInput={(e) => put({ text: e.currentTarget.value })}
        />
      </Show>
      <section class="skills-whom" aria-label="Who is told">
        <h4>For</h4>
        <Whom at={r()} set={put} />
        <input
          class="input rules-globs"
          aria-label="Only for files like"
          placeholder="Only for files like *.java, *.kt (empty: all work)"
          spellcheck={false}
          value={globs()}
          onInput={(e) => setGlobs(e.currentTarget.value)}
        />
      </section>
      <Show when={why()}>
        <p class="s-danger" role="alert">
          {why()}
        </p>
      </Show>
      <div class="skills-line">
        <span class="meta num grow">{aboutTokens(r().text.length)}</span>
        <button type="button" class="btn" onClick={() => void leave()}>
          Cancel
        </button>
        <button type="submit" class="btn primary" disabled={!r().title.trim() || !r().text.trim()}>
          Keep it
        </button>
      </div>
    </form>
  );
}
