/** Settings, Agents: what the app does or says when an agent starts, acts, changes files or ends. */
import { createSignal, For, Show } from "solid-js";
import { openContextMenu } from "../core/menu";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Group, OnOff, Row } from "./agentParts";
import type { PageParts } from "./agentTools";

type On = "start" | "before" | "edit" | "end" | "waits";
type Does = "run" | "say" | "refuse" | "ask" | "allow";
/** As `ai.hooks` holds it. */
export interface Hook {
  name?: string;
  on: On;
  match?: string | string[];
  do?: Does;
  run?: string;
  text?: string;
  agents?: string[];
  seconds?: number;
  off?: boolean;
}

const WHEN: { value: On; label: string; about: string }[] = [
  { value: "start", label: "When a session starts", about: "Add the ticket, rules, a note" },
  { value: "before", label: "Before a command or a change", about: "Refuse, ask or allow it" },
  { value: "edit", label: "After files were changed", about: "Format, check, test" },
  { value: "end", label: "When an agent is done", about: "Keep the transcript, tell someone" },
  { value: "waits", label: "When an agent waits for you", about: "Tell your phone" },
];
const DOES: Record<On, { value: Does; label: string }[]> = {
  start: [
    { value: "say", label: "Tell the agent" },
    { value: "run", label: "Run a program and tell what it prints" },
  ],
  before: [
    { value: "refuse", label: "Refuse it" },
    { value: "ask", label: "Always ask me" },
    { value: "allow", label: "Allow it without a question" },
    { value: "run", label: "Let a program decide" },
  ],
  edit: [{ value: "run", label: "Run a program" }],
  end: [{ value: "run", label: "Run a program" }],
  waits: [{ value: "run", label: "Run a program" }],
};
export const doesOf = (h: Hook): Does => h.do ?? "run";
const listed = (m: Hook["match"]) => (typeof m === "string" ? [m] : (m ?? [])).filter(Boolean);
const needsMatch = (h: Hook) => h.on === "before" && doesOf(h) !== "run";

/** What a hook does, in one line. */
export function saysOf(h: Hook): string {
  const when = WHEN.find((w) => w.value === h.on)?.label ?? h.on;
  const does = DOES[h.on]?.find((d) => d.value === doesOf(h))?.label ?? doesOf(h);
  const about = listed(h.match).join(", ") || (doesOf(h) === "run" ? h.run : h.text) || "";
  return `${when}: ${does.charAt(0).toLowerCase()}${does.slice(1)}${about ? ` (${about})` : ""}`;
}

/** Without what says nothing for this moment. */
export function cleaned(h: Hook): Hook {
  const does = DOES[h.on].some((d) => d.value === doesOf(h)) ? doesOf(h) : "run";
  const match = listed(h.match)
    .map((x) => x.trim())
    .filter(Boolean);
  const out: Hook = { name: h.name?.trim() || undefined, on: h.on, do: does };
  if (match.length && (h.on === "before" || h.on === "edit")) out.match = match;
  if (does === "run") out.run = h.run?.trim();
  else if (h.text?.trim()) out.text = h.text.trim();
  if (h.agents?.length) out.agents = h.agents;
  if (h.seconds) out.seconds = h.seconds;
  if (h.off) out.off = true;
  return out;
}

/** Why a hook cannot be kept yet; empty when it can. */
export function lacks(h: Hook): string {
  const c = cleaned(h);
  if (c.do === "run" && !c.run) return "It needs a program to run.";
  if (c.do === "say" && !c.text) return "It needs words for the agent.";
  if (needsMatch(c) && !listed(c.match).length)
    return "Say what it is about: a command, a file or a tool.";
  return "";
}

const START: { label: string; hook: Hook }[] = [
  {
    label: "Tell each session its ticket",
    hook: { name: "Ticket", on: "start", do: "say", text: "This work is for {ticket}." },
  },
  {
    label: "Never delete or force",
    hook: {
      name: "Nothing that cannot be undone",
      on: "before",
      do: "refuse",
      match: ["rm -rf *", "git push --force*", "git reset --hard*"],
      text: "Ask the user to do this by hand.",
    },
  },
  {
    label: "Allow the tests",
    hook: {
      name: "Tests",
      on: "before",
      do: "allow",
      match: ["mvn test *", "./mvnw test *", "./gradlew test *"],
    },
  },
  {
    label: "Check after each change",
    hook: {
      name: "Compiles",
      on: "edit",
      do: "run",
      match: ["*.java", "*.kt"],
      run: "mvn -q compile",
    },
  },
];

export function AgentHooks(props: PageParts) {
  const [draft, setDraft] = createSignal<{ at?: number; hook: Hook } | null>(null);
  const locked = () => props.locked("ai.hooks");
  const hooks = () => {
    const v = props.read("ai.hooks");
    return Array.isArray(v) ? (v as Hook[]) : [];
  };
  const store = (list: Hook[]) => props.save("ai.hooks", list);
  const keep = async () => {
    const d = draft();
    if (!d || lacks(d.hook)) return;
    const h = cleaned(d.hook);
    const list = hooks();
    if (await store(d.at === undefined ? [...list, h] : list.map((x, i) => (i === d.at ? h : x))))
      setDraft(null);
  };
  const change = (p: Partial<Hook>) => {
    const d = draft();
    if (d) setDraft({ ...d, hook: { ...d.hook, ...p } });
  };
  const form = () => (
    <Show when={draft()}>
      {(d) => (
        <form
          class="run-form agents-form"
          aria-label="Hook"
          onSubmit={(e) => {
            e.preventDefault();
            void keep();
          }}
        >
          <Row label="Name">
            <input
              class="input"
              aria-label="Name"
              value={d().hook.name ?? ""}
              onInput={(e) => change({ name: e.currentTarget.value })}
            />
          </Row>
          <Row label="When">
            <Select
              label="When"
              value={d().hook.on}
              options={WHEN}
              onChange={(v) => change({ on: v as On, do: DOES[v as On][0]?.value })}
            />
          </Row>
          <Row label="What">
            <Select
              label="What"
              value={doesOf(d().hook)}
              options={DOES[d().hook.on]}
              onChange={(v) => change({ do: v as Does })}
            />
          </Row>
          <Show when={d().hook.on === "before" || d().hook.on === "edit"}>
            <Row
              label={d().hook.on === "before" ? "About" : "Files"}
              says={
                <>
                  {d().hook.on === "before" ? "Commands, files or tools" : "Files"}, a line each; *
                  is any text.
                  {doesOf(d().hook) === "allow"
                    ? " Several commands in one line are allowed only when each of them is named here."
                    : doesOf(d().hook) === "run"
                      ? " Empty: all."
                      : ""}
                </>
              }
            >
              <textarea
                class="input mono"
                aria-label="About"
                rows={3}
                spellcheck={false}
                value={listed(d().hook.match).join("\n")}
                placeholder={d().hook.on === "before" ? "git push *" : "*.java"}
                onInput={(e) => change({ match: e.currentTarget.value.split("\n") })}
              />
            </Row>
          </Show>
          <Show
            when={doesOf(d().hook) === "run"}
            fallback={
              <Show when={doesOf(d().hook) !== "allow"}>
                <Row
                  label={doesOf(d().hook) === "say" ? "Words" : "Why"}
                  says={
                    doesOf(d().hook) === "say"
                      ? "{ticket}, {branch} and {folder} are filled in. Without a ticket in the name of the branch, words with {ticket} are left out."
                      : "The agent reads it."
                  }
                >
                  <textarea
                    class="input"
                    aria-label="Words"
                    rows={3}
                    value={d().hook.text ?? ""}
                    onInput={(e) => change({ text: e.currentTarget.value })}
                  />
                </Row>
              </Show>
            }
          >
            <Row
              label="Command"
              says={`It runs in the session's folder, as you.${
                d().hook.on === "before"
                  ? " Ending with 0 it has no objection, with 2 it refuses, else you are asked."
                  : d().hook.on === "edit"
                    ? " When it fails, the agent reads what it printed and goes on."
                    : ""
              }`}
            >
              <input
                class="input mono"
                aria-label="Command"
                spellcheck={false}
                value={d().hook.run ?? ""}
                onInput={(e) => change({ run: e.currentTarget.value })}
              />
            </Row>
          </Show>
          <div class="agents-form-end">
            <span class="meta grow">{lacks(d().hook)}</span>
            <button type="button" class="btn ghost sm" onClick={() => setDraft(null)}>
              Cancel
            </button>
            <button type="submit" class="btn primary sm" disabled={!!lacks(d().hook)}>
              Save
            </button>
          </div>
        </form>
      )}
    </Show>
  );
  const add = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        {
          label: "Empty",
          run: () => setDraft({ hook: { on: "before", do: "refuse" } }),
        },
        ...START.map((s) => ({ label: s.label, run: () => setDraft({ hook: { ...s.hook } }) })),
      ],
      { back: el },
    );
  };
  return (
    <Group
      title="Hooks"
      end={
        <Show when={!locked()}>
          <button type="button" class="btn sm" onClick={(e) => add(e.currentTarget)}>
            Add hook
          </button>
        </Show>
      }
    >
      <p class="meta agents-note">
        Set once, for every agent. Rules are looked at before you are asked. For commands that an
        agent runs without asking, a new rule holds from its next session.
      </p>
      <Show when={locked()}>
        <p class="meta agents-note">
          <Icon name="lock" size={12} /> Set by your organisation
        </p>
      </Show>
      <For each={hooks()}>
        {(h, i) => (
          <Show when={draft()?.at !== i()} fallback={form()}>
            <div class="tools-row agents-line">
              <div class="grow">
                <div>{h.name || saysOf(h)}</div>
                <Show when={h.name}>
                  <div class="meta">{saysOf(h)}</div>
                </Show>
              </div>
              <Show when={!locked()}>
                <button
                  type="button"
                  class="btn ghost sm"
                  onClick={() => setDraft({ at: i(), hook: { ...h } })}
                >
                  Edit
                </button>
                <button
                  type="button"
                  class="btn ghost sm"
                  onClick={() => void store(hooks().filter((_, n) => n !== i()))}
                >
                  Remove
                </button>
              </Show>
              <OnOff
                label={h.name || saysOf(h)}
                on={!h.off}
                off={locked()}
                set={(on) =>
                  void store(
                    hooks().map((x, n) =>
                      n === i() ? cleaned({ ...x, off: on ? undefined : true }) : x,
                    ),
                  )
                }
              />
            </div>
          </Show>
        )}
      </For>
      <Show when={draft() && draft()?.at === undefined}>{form()}</Show>
    </Group>
  );
}
