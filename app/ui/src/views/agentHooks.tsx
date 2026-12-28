/** Hooks: one's own, those of the project, what other tools have, and the last runs (ADR-0131). */

import { createEffect, createSignal, For, on, onMount, Show } from "solid-js";
import { accounts, current, folderHere, loadAccounts } from "../core/agents";
import { askConfirm } from "../core/confirm";
import { ago } from "../core/estate";
import {
  again,
  choices,
  cleaned,
  counts,
  type Does,
  doesOf,
  drop,
  type Found,
  type Hook,
  type Kept,
  keep,
  lacks,
  listed,
  look,
  NAMES,
  type OfProject,
  type On,
  ofPlugins,
  own,
  projects,
  projectsCount,
  type Run,
  refresh,
  runs,
  START,
  saysOf,
  type Tried,
  take,
  trouble,
  tryOut,
  WHEN,
  watchHooks,
  whenOf,
  yes,
} from "../core/hooks";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { lastPart, tidy } from "../core/places";
import { setPlugin } from "../core/plugins";
import { locked } from "../core/prefs";
import { call } from "../core/rpc";
import { rootsHere } from "../core/rules";
import { VendorMark } from "../kit/agentMarks";
import { Icon, type IconName } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Rows } from "../kit/Rows";
import { Select } from "../kit/Select";
import { OnOff, Row } from "./agentParts";
import type { Tools } from "./agentTools";
import { ReadyGroup } from "./ready";
import { Thing, ThingGroup, Things } from "./things";
import { inWords, kindName, Whom } from "./whom";
import "./agents.css";
import "./agentsPage.css";
import "./toolsPage.css";
import "./mcp.css";
import "./skills.css";
import "./hooks.css";

const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));
const quietly = (work: Promise<unknown>) =>
  work.catch((e) => notify({ kind: "error", text: saidOf(e) }));
const SIGN: Record<Does, IconName> = {
  run: "terminal",
  say: "send",
  refuse: "shield",
  ask: "shield",
  allow: "check",
  change: "replace",
  tool: "bolt",
  call: "link",
};
const RESULT: Record<string, string> = {
  ok: "Fine",
  found: "Found something",
  refused: "Refused",
  asked: "Asked you",
  allowed: "Allowed",
  changed: "Changed the command",
  told: "Told the agent",
  failed: "Could not run",
};
const toneOf = (result: string) =>
  result === "failed" ? "bad" : ["found", "refused"].includes(result) ? "warn" : "";
const lengthOf = (ms: number) => (ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);
const isLocked = () => locked().includes("ai.hooks");
const order = (h: Hook) => WHEN.findIndex((w) => w.value === h.on);

async function remove(k: Kept) {
  const yes = await askConfirm({
    title: `Delete ${k.hook.name || saysOf(k.hook)}?`,
    body: "Agents work without it from now on.",
    action: "Delete",
  });
  if (yes) await quietly(drop(k.id));
}

/** What stands in the way of one, else what it does. */
function Says(props: { k: Kept }) {
  const k = () => props.k;
  return (
    <Show
      when={k().problem || k().off_since || k().fails}
      fallback={
        <>
          {whenOf(k().hook.on)}. {saysOf(k().hook)}
        </>
      }
    >
      <span class={`mcp-word ${k().problem || k().off_since ? "bad" : "warn"}`}>
        {k().problem
          ? `It cannot be read: ${k().problem}`
          : k().off_since
            ? `Switched off after ${k().fails} failures: ${k().why}`
            : `Failed last time: ${k().why}`}
      </span>
    </Show>
  );
}

export function AgentHooks() {
  const [form, setForm] = createSignal<{ of?: string; hook: Hook } | null>(null);
  const [found, setFound] = createSignal<Found[] | null>(null);
  onMount(() => {
    watchHooks();
    if (!accounts()) void loadAccounts().catch(() => undefined);
  });
  createEffect(
    on([() => rootsHere().join("\n"), folderHere], () => void refresh(), { defer: true }),
  );
  const menu = (k: Kept): MenuEntry[] => [
    ...(k.off_since
      ? [
          {
            label: "Switch it on again",
            icon: "reload" as const,
            run: () => void quietly(again(k.id)),
          },
          "-" as const,
        ]
      : []),
    ...(isLocked()
      ? []
      : [
          {
            label: "Change it…",
            icon: "edit" as const,
            run: () => setForm({ of: k.id, hook: k.hook }),
          },
        ]),
    {
      label: "Copy it",
      icon: "plus",
      disabled: isLocked(),
      reason: "Set by your organisation",
      run: () => setForm({ hook: { ...k.hook, name: `${k.hook.name ?? "Hook"} (copy)` } }),
    },
    "-",
    {
      label: "Delete…",
      danger: true,
      disabled: isLocked(),
      reason: "Set by your organisation",
      run: () => void remove(k),
    },
  ];
  const row = (k: () => Kept) => (
    <Thing
      name={k().hook.name || saysOf(k().hook)}
      sign={<Icon name={SIGN[doesOf(k().hook)] ?? "bolt"} size={14} />}
      says={<Says k={k()} />}
      hint={[whenOf(k().hook.on), saysOf(k().hook), k().why].filter(Boolean).join("\n")}
      dim={k().hook.off || !!k().off_since || !counts()}
      open={isLocked() || k().problem ? undefined : () => setForm({ of: k().id, hook: k().hook })}
      remove={isLocked() ? undefined : () => void remove(k())}
      menu={(x, y, by) => openContextMenu(x, y, menu(k()), by ? { back: by } : undefined)}
    >
      <Show when={inWords(whomOf(k().hook))}>
        {(w) => (
          <span class="meta truncate skills-for" title={w()}>
            {w()}
          </span>
        )}
      </Show>
      <OnOff
        label={`${k().hook.name || saysOf(k().hook)} counts`}
        on={!k().hook.off && !k().off_since}
        off={isLocked() || !!k().problem || !counts()}
        set={(is) =>
          void quietly(
            k().off_since
              ? again(k().id)
              : keep({ ...k().hook, off: is ? undefined : true }, k().id),
          )
        }
      />
    </Thing>
  );
  const add = (by: HTMLElement) => {
    const r = by.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        {
          label: "Write one",
          icon: "edit",
          run: () => setForm({ hook: { on: "before", do: "refuse" } }),
        },
        {
          label: "Bring in from other tools",
          icon: "down",
          about: "What Claude Code, Copilot, Codex and Bob have here",
          run: () => void quietly(look().then(setFound)),
        },
        "-",
        ...START.map((s) => ({ label: s.label, run: () => setForm({ hook: { ...s.hook } }) })),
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
            <Things label="Hooks">
              <ThingGroup
                title={isLocked() ? "Your organisation" : "Yours"}
                says={
                  counts()
                    ? "For every agent and project, unless you choose for whom. The strictest rule counts."
                    : "They do not count: hooks are switched off in Settings, Hooks."
                }
                count={own()?.length}
                add={isLocked() ? undefined : { label: "New hook", run: add, menu: true }}
              >
                <Rows
                  each={[...(own() ?? [])].sort((a, b) => order(a.hook) - order(b.hook))}
                  by={(k) => k.id}
                  fallback={
                    <Show when={own()}>
                      <p class="thing-none">
                        None yet. A hook does something by itself: refuse a forced push, compile
                        after each change, tell the agent the ticket.
                      </p>
                    </Show>
                  }
                >
                  {(k) => row(k)}
                </Rows>
              </ThingGroup>
              <ReadyGroup
                of="hooks"
                counts={counts()}
                again={refresh}
                anew={(id) => again(`ide:${id}`)}
              />
              <For each={ofPlugins()}>
                {(p) => (
                  <ThingGroup
                    title={`From the plugin ${p.title}`}
                    says="You saw them when you added it. They count while it is on."
                    sign={<Icon name="plugin" size={14} />}
                    count={p.hooks.length}
                  >
                    <For each={p.hooks}>
                      {(k) => (
                        <Thing
                          name={k.hook.name || saysOf(k.hook)}
                          sign={<Icon name={SIGN[doesOf(k.hook)] ?? "bolt"} size={14} />}
                          says={<Says k={k} />}
                          hint={[k.hook.run, k.why].filter(Boolean).join("\n")}
                          dim={!k.on || !!k.off_since || !counts()}
                        >
                          <OnOff
                            label={`${k.hook.name || saysOf(k.hook)} counts`}
                            on={k.on && !k.off_since}
                            off={!counts()}
                            set={(on) =>
                              void quietly(
                                k.off_since
                                  ? again(k.id)
                                  : setPlugin(p.name, { part: k.id, on }).then(refresh),
                              )
                            }
                          />
                        </Thing>
                      )}
                    </For>
                  </ThingGroup>
                )}
              </For>
              <Show when={found()}>
                {(f) => <Elsewhere files={f()} close={() => setFound(null)} />}
              </Show>
              <Show when={projectsCount()}>
                <For each={projects()}>{(p) => <Project p={p} />}</For>
              </Show>
              <Last />
            </Things>
          </div>
        </div>
      }
    >
      {(f) => <Edit of={f.of} first={f.hook} done={() => setForm(null)} />}
    </Show>
  );
}
const whomOf = (h: Hook) => ({ agents: h.agents ?? [], projects: h.projects ?? [] });

/** Hooks in the project: they count only as the person saw them. */
function Project(props: { p: OfProject }) {
  const [text, setText] = createSignal(false);
  const p = () => props.p;
  const says = () =>
    ({
      on: "From .ide/hooks.json. You said yes to them as they are.",
      waits: "From .ide/hooks.json. They do nothing before you looked and said yes.",
      changed: "The file changed. Those you said yes to still count, until you look again.",
      gone: "The file is gone. Those you said yes to still count, until you take that back.",
      bad: `Their file cannot be read: ${p().problem}`,
    })[p().stands];
  const list = () => (p().stands === "on" ? p().counts : (p().hooks ?? p().counts)) ?? [];
  return (
    <ThingGroup title={`In ${lastPart(p().root)}`} says={says()} count={list().length}>
      <For each={list()}>
        {(k) => (
          <Thing
            name={k.hook.name || saysOf(k.hook)}
            sign={<Icon name={SIGN[doesOf(k.hook)] ?? "bolt"} size={14} />}
            says={<Says k={k} />}
            hint={[k.hook.run, k.hook.url, k.why].filter(Boolean).join("\n")}
            dim={!!p().hooks}
          />
        )}
      </For>
      <Show when={text() && p().text}>
        <pre class="mcp-log selectable hook-text">{p().text}</pre>
      </Show>
      <div class="hook-end">
        <Show when={p().text}>
          <button type="button" class="btn ghost sm" onClick={() => setText(!text())}>
            {text() ? "Hide the file" : "Show the whole file"}
          </button>
        </Show>
        <span class="grow" />
        <Show when={p().counts}>
          <button type="button" class="btn sm" onClick={() => void quietly(yes(p(), false))}>
            Stop using them
          </button>
        </Show>
        <Show when={p().sum && p().stands !== "on"}>
          <button type="button" class="btn primary sm" onClick={() => void quietly(yes(p(), true))}>
            {p().stands === "changed" ? "Use them as they are now" : "Use them"}
          </button>
        </Show>
      </div>
    </ThingGroup>
  );
}

/** Hooks that other tools on this computer have. */
function Elsewhere(props: { files: Found[]; close: () => void }) {
  const has = (h: Hook) => {
    const is = JSON.stringify(cleaned(h));
    return (own() ?? []).some((k) => JSON.stringify(cleaned({ ...k.hook, off: undefined })) === is);
  };
  return (
    <For
      each={props.files}
      fallback={
        <ThingGroup
          title="Other tools"
          says="No other tool here has hooks."
          add={undefined}
          count={0}
        >
          <div class="hook-end">
            <span class="grow" />
            <button type="button" class="btn sm" onClick={props.close}>
              Close
            </button>
          </div>
        </ThingGroup>
      }
    >
      {(f) => (
        <ThingGroup
          title={`From ${kindName(f.kind)}`}
          says={`${tidy(f.path)}. ${kindName(f.kind)} runs them itself, so here they are for the other agents.`}
          sign={<VendorMark vendor={f.kind} size={14} />}
          count={f.hooks?.length}
        >
          <Show when={f.problem}>
            <p class="thing-none s-danger">It cannot be read: {f.problem}</p>
          </Show>
          <For each={f.hooks}>
            {(h) => (
              <Thing
                name={h.name || saysOf(h)}
                sign={<Icon name={SIGN[doesOf(h)]} size={14} />}
                says={`${whenOf(h.on)}. ${saysOf(h)}`}
                hint={[listed(h.match).join(", "), h.run ?? h.url].filter(Boolean).join("\n")}
              >
                <button
                  type="button"
                  class="btn sm"
                  aria-label={`Take ${h.name}`}
                  disabled={has(h) || isLocked()}
                  onClick={() => void quietly(take([h]))}
                >
                  {has(h) ? "Taken" : "Take it"}
                </button>
              </Thing>
            )}
          </For>
          <For each={f.left}>
            {(l) => (
              <Thing
                name={l.what || l.event}
                kind={l.event}
                sign={<Icon name="info" size={14} />}
                says={`Cannot be brought: ${l.why}`}
                dim
              />
            )}
          </For>
          <div class="hook-end">
            <span class="meta grow">
              Their files stay as they are. What is taken here runs as you: look at each first.
            </span>
            <button type="button" class="btn sm" onClick={props.close}>
              Close
            </button>
          </div>
        </ThingGroup>
      )}
    </For>
  );
}

const FEW = 8;
/** What ran last, each with what came out of it. */
function Last() {
  const [open, setOpen] = createSignal("");
  const [all, setAll] = createSignal(false);
  const keyOf = (r: Run) => `${r.at} ${r.id} ${r.about}`;
  return (
    <ThingGroup title="Last runs" says="What hooks did, the latest first.">
      <Rows
        each={all() ? runs() : runs().slice(0, FEW)}
        by={keyOf}
        fallback={<p class="thing-none">Nothing ran yet.</p>}
      >
        {(r) => (
          <>
            <Thing
              name={r().name}
              kind={RESULT[r().result] ?? r().result}
              sign={
                <span
                  class={`mcp-state ${toneOf(r().result)}`}
                  classList={{ on: r().result === "ok" }}
                >
                  <i />
                </span>
              }
              says={r().about || whenOf(r().on)}
              hint={`${whenOf(r().on)}\n${r().about}`}
              chosen={open() === keyOf(r())}
              open={() => setOpen(open() === keyOf(r()) ? "" : keyOf(r()))}
            >
              <span class="meta num hook-when">
                {r().ms ? `${lengthOf(r().ms)}, ` : ""}
                {ago(r().at / 1000)}
              </span>
            </Thing>
            <Show when={open() === keyOf(r())}>
              <pre class="mcp-log selectable hook-text">
                {r().output || "It printed nothing."}
                {r().code ? `\n(ended with ${r().code})` : ""}
              </pre>
            </Show>
          </>
        )}
      </Rows>
      <Show when={runs().length > FEW}>
        <div class="hook-end">
          <button type="button" class="btn ghost sm" onClick={() => setAll(!all())}>
            {all() ? "Show fewer" : `Show all ${runs().length}`}
          </button>
        </div>
      </Show>
    </ThingGroup>
  );
}

function Edit(props: { of?: string; first: Hook; done: () => void }) {
  const first = props.first;
  const [h, setH] = createSignal<Hook>({ ...first });
  const [args, setArgs] = createSignal(first.args ? JSON.stringify(first.args, null, 2) : "");
  const [why, setWhy] = createSignal("");
  const put = (more: Partial<Hook>) => setH({ ...h(), ...more });
  const does = () => doesOf(h());
  const acts = () => ["run", "tool", "call"].includes(does());
  const argsOf = (): Record<string, unknown> | null => {
    if (!args().trim()) return {};
    try {
      const v = JSON.parse(args());
      return v && typeof v === "object" && !Array.isArray(v) ? v : null;
    } catch {
      return null;
    }
  };
  const now = (): Hook => ({ ...h(), args: does() === "tool" ? (argsOf() ?? {}) : undefined });
  const missing = () =>
    lacks(now()) || (does() === "tool" && !argsOf() ? "What the tool gets has to be JSON." : "");
  const save = async () => {
    if (missing()) return;
    try {
      if (await keep(now(), props.of)) props.done();
    } catch (e) {
      setWhy(saidOf(e));
    }
  };
  const leave = async () => {
    if (JSON.stringify(cleaned(now())) !== JSON.stringify(cleaned(first))) {
      const yes = await askConfirm({
        title: "Leave without keeping it?",
        body: "What you wrote is lost.",
        action: "Leave",
      });
      if (!yes) return;
    }
    props.done();
  };
  const tools = loaded(
    () => (does() === "tool" ? {} : null),
    () => call<{ groups: Tools[] }>("ai.tools", {}),
  );
  const about = () => {
    if (h().on === "edit") return "Files, a line each. Empty: all.";
    if (h().on === "helper" || h().on === "helped")
      return "Kinds of helpers, a line each. Empty: all.";
    return `Commands, files or tools, a line each; * is any text.${
      does() === "allow"
        ? " Several commands in one line are allowed only when each of them is named here."
        : acts()
          ? " Empty: all."
          : ""
    }`;
  };
  const answers = () =>
    h().on === "before"
      ? does() === "call"
        ? " An answer of 403 refuses, any other failure asks you."
        : " Ending with 0 it has no objection, with 2 it refuses, else you are asked."
      : h().on === "sent"
        ? " What it prints goes with the message; ending with 2 it holds the message back."
        : h().on === "start"
          ? " What it prints is told to the agent."
          : h().on === "edit"
            ? " When it fails, the agent reads what it printed and goes on."
            : "";
  return (
    <form
      class="scroll rules run-form"
      aria-label={props.of ? `Change ${first.name || "hook"}` : "New hook"}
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
      <div class="things-page hook-form">
        <Row label="Name">
          <input
            class="input"
            aria-label="Name"
            maxlength={100}
            ref={(el) => requestAnimationFrame(() => !first.name && el.focus())}
            value={h().name ?? ""}
            onInput={(e) => put({ name: e.currentTarget.value })}
          />
        </Row>
        <Row label="When">
          <Select
            label="When"
            value={h().on}
            options={WHEN}
            onChange={(v) => {
              const on = v as On;
              const same = choices(on).some((c) => c.value === does());
              put({ on, do: same ? does() : choices(on)[0]?.value });
            }}
          />
        </Row>
        <Show when={NAMES.includes(h().on)}>
          <Row label="About" says={about()}>
            <textarea
              class="input mono"
              aria-label="About"
              rows={3}
              spellcheck={false}
              value={[h().match ?? []].flat().join("\n")}
              placeholder={h().on === "edit" ? "*.java" : h().on === "before" ? "git push *" : ""}
              onInput={(e) => put({ match: e.currentTarget.value.split("\n") })}
            />
          </Row>
        </Show>
        <Row
          label="What"
          says={
            does() === "change"
              ? "Claude Code and Copilot run the other command. With all other agents you are asked."
              : undefined
          }
        >
          <Select
            label="What"
            value={does()}
            options={choices(h().on)}
            onChange={(v) => put({ do: v as Does })}
          />
        </Row>
        <Show when={does() === "run"}>
          <Row label="Command" says={`It runs in the session's folder, as you.${answers()}`}>
            <textarea
              class="input mono"
              aria-label="Command"
              rows={2}
              spellcheck={false}
              value={h().run ?? ""}
              onInput={(e) => put({ run: e.currentTarget.value })}
            />
          </Row>
        </Show>
        <Show when={does() === "tool"}>
          <Row label="Tool" says="It is used as if the agent did: what asks you first, asks you.">
            <Select
              label="Tool"
              value={h().tool ?? ""}
              empty="Choose a tool"
              options={(tools()?.groups ?? []).flatMap((g) =>
                g.tools.map((t) => ({ value: t.name, label: t.title, about: g.title })),
              )}
              onChange={(v) => put({ tool: v })}
            />
          </Row>
          <Row
            label="It gets"
            says="As JSON. {files}, {file}, {command} and {folder} are filled in."
          >
            <textarea
              class="input mono"
              aria-label="What the tool gets"
              rows={3}
              spellcheck={false}
              placeholder={'{ "file": "{file}" }'}
              value={args()}
              onInput={(e) => setArgs(e.currentTarget.value)}
            />
          </Row>
        </Show>
        <Show when={does() === "call"}>
          <Row
            label="Address"
            says={`It is sent what happened, as JSON. Only addresses on this computer.${answers()}`}
          >
            <input
              class="input mono"
              aria-label="Address"
              spellcheck={false}
              placeholder="http://localhost:8080/hook"
              value={h().url ?? ""}
              onInput={(e) => put({ url: e.currentTarget.value })}
            />
          </Row>
        </Show>
        <Show when={!acts() && does() !== "allow"}>
          <Row
            label={does() === "say" ? "Words" : does() === "change" ? "Instead" : "Why"}
            says={
              does() === "change"
                ? "{command} is the command as the agent wrote it."
                : does() !== "say"
                  ? "The agent reads it."
                  : h().on === "start"
                    ? "{ticket}, {branch} and {folder} are filled in. Without a ticket in the name of the branch, words with {ticket} are left out."
                    : "It goes with every message, so keep it short."
            }
          >
            <textarea
              class="input"
              classList={{ mono: does() === "change" }}
              aria-label="Words"
              rows={2}
              placeholder={does() === "change" ? "{command} -q" : ""}
              value={h().text ?? ""}
              onInput={(e) => put({ text: e.currentTarget.value })}
            />
          </Row>
        </Show>
        <Show when={acts()}>
          <Row label="At most" says="Seconds. Empty: as set in Settings, Hooks.">
            <input
              class="input num hook-seconds"
              type="number"
              min={1}
              max={3600}
              aria-label="Seconds it may take"
              value={h().seconds ?? ""}
              onInput={(e) => put({ seconds: Number(e.currentTarget.value) || undefined })}
            />
          </Row>
        </Show>
        <Row label="For">
          <Whom at={whomOf(h())} set={put} />
        </Row>
        <TryIt hook={now()} missing={missing()} />
        <Show when={why()}>
          <p class="s-danger" role="alert">
            {why()}
          </p>
        </Show>
        <div class="hook-end">
          <span class="meta grow">{missing()}</span>
          <button type="button" class="btn" onClick={() => void leave()}>
            Cancel
          </button>
          <button type="submit" class="btn primary" disabled={!!missing()}>
            Keep it
          </button>
        </div>
      </div>
    </form>
  );
}

/** A made-up step, to see what the hook gets and what it says. */
function TryIt(props: { hook: Hook; missing: string }) {
  const [step, setStep] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [got, setGot] = createSignal<Tried | null>(null);
  const [why, setWhy] = createSignal("");
  const on = () => props.hook.on;
  const asks = () =>
    ({
      before: "A command, such as git push origin main",
      after: "A command, such as mvn test",
      edit: "A file, such as src/main/kotlin/App.kt",
      sent: "A message, such as fix the login",
      helper: "The kind of a helper",
      helped: "The kind of a helper",
    })[on() as "before"] as string | undefined;
  const run = async () => {
    setBusy(true);
    setWhy("");
    setGot(null);
    const s = step().trim();
    // A path with an ending and no blank is a file.
    const file = on() === "edit" || (/^\S+\.\w+$/.test(s) && !listed(props.hook.match).includes(s));
    const about = !s
      ? {}
      : on() === "sent"
        ? { text: s }
        : on() === "helper" || on() === "helped"
          ? { tool: s }
          : file
            ? { files: [s] }
            : { command: s };
    try {
      setGot(await tryOut(props.hook, about));
    } catch (e) {
      setWhy(saidOf(e));
    }
    setBusy(false);
  };
  const stop = () => {
    if (!rootsHere().length) return "Open a project first.";
    if (props.missing) return "";
    if (doesOf(props.hook) === "tool" && !current())
      return "Open a session first: a tool needs one.";
    return "";
  };
  return (
    <Row
      label="Try it"
      says={
        ["run", "tool", "call"].includes(doesOf(props.hook))
          ? "With a made-up step. What it runs, it really runs."
          : "With a made-up step. Nothing is done."
      }
    >
      <div class="skills-line">
        <Show when={asks()} fallback={<span class="grow" />}>
          {(words) => (
            <input
              class="input mono grow"
              aria-label="A made-up step"
              spellcheck={false}
              placeholder={words()}
              value={step()}
              onInput={(e) => setStep(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key !== "Enter") return;
                e.preventDefault();
                if (!props.missing && !stop() && !busy()) void run();
              }}
            />
          )}
        </Show>
        <button
          type="button"
          class="btn"
          disabled={!!props.missing || !!stop() || busy()}
          onClick={() => void run()}
        >
          <Icon name="play" size={12} />
          {busy() ? "Running…" : "Try it"}
        </button>
      </div>
      <Show when={stop() || why()}>
        <p class="s-warn hook-says">{stop() || why()}</p>
      </Show>
      <Show when={got()}>
        {(g) => (
          <div class="hook-got" role="status">
            <Show when={g().fits} fallback={<p>It is not about this step: nothing happens.</p>}>
              <p>
                <span class={`mcp-word ${toneOf(g().result ?? "")}`}>
                  {RESULT[g().result ?? ""] ?? g().result}
                </span>
                <Show when={g().ms !== undefined}>
                  <span class="meta num">
                    {" "}
                    {lengthOf(g().ms ?? 0)}
                    {g().code == null ? "" : `, ended with ${g().code}`}
                  </span>
                </Show>
              </p>
              <Show when={g().output}>
                <pre class="mcp-log selectable">{g().output}</pre>
              </Show>
              <Show when={g().gets}>
                <details>
                  <summary>What it was told</summary>
                  <pre class="mcp-log selectable">{JSON.stringify(g().gets, null, 2)}</pre>
                </details>
              </Show>
            </Show>
          </div>
        )}
      </Show>
    </Row>
  );
}
