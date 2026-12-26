/** Settings, Agents: the accounts, what an agent may do by itself, and how its window behaves. */
import { createEffect, createSignal, For, type JSX, onCleanup, onMount, Show } from "solid-js";
import { failed, text } from "../core/access";
import { type AgentPrefs, agentPrefs, saveAgentPref } from "../core/agentPrefs";
import { type Account, accounts, loadAccounts, usual } from "../core/agents";
import { askConfirm } from "../core/confirm";
import { openView, uid } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { tidy } from "../core/places";
import { savePref } from "../core/prefs";
import { call } from "../core/rpc";
import { bytes } from "../core/units";
import { freeTitle } from "../editor/terminal";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import "./toolsPage.css";
import "./agentsPage.css";

const VENDORS = [
  { value: "claude", label: "Claude Code" },
  { value: "codex", label: "Codex" },
  { value: "copilot", label: "GitHub Copilot" },
  { value: "other", label: "Another agent that speaks ACP" },
];
/** Steps that may be allowed without a question. */
const MAY: [string, string, string][] = [
  ["read", "Read and search", "Files of the project"],
  ["edit", "Edit files", "Inside the project only; each change can be undone"],
  ["delete", "Move and delete files", "Inside the project only"],
  ["execute", "Run commands", "Any command, as you"],
  ["fetch", "Read web pages", "Sends what it looks for to the internet"],
];
/** The settings of the daemon that are one number. */
const NUMBERS: [string, string, string, number, number][] = [
  ["ai.sessions.at_once", "Sessions at work at once", "The next ones wait for their turn.", 4, 1],
  ["ai.sessions.days", "Days a session is kept", "0 keeps them for ever.", 90, 0],
  [
    "ai.idle_minutes",
    "Minutes until an idle agent is stopped",
    "It starts again by itself.",
    15,
    1,
  ],
  [
    "ai.memory_mb",
    "Memory of an agent, in MB",
    "It is stopped when it takes more. 0: no limit.",
    1536,
    0,
  ],
];
type Flag = {
  [K in keyof AgentPrefs]: AgentPrefs[K] extends boolean ? K : never;
}[keyof AgentPrefs];
const WINDOW: [Flag, string, string][] = [
  ["marks", "Mark an agent's lines in the editor", "With Keep and Undo over each block."],
  ["talk", "Talk beside the code", "Select lines, ask, and read the answer there."],
  [
    "follow",
    "Follow an agent's work",
    "The file it changes is shown, while its session is looked at.",
  ],
  ["thinking", "Show its thinking", "Among the steps, folded."],
  ["tell_asks", "Say when an agent waits for an answer", ""],
  ["tell_done", "Say when an agent is done", ""],
];
interface Signed {
  signed_in: boolean | null;
  as?: string;
  plan?: string;
  said?: string;
  /** Where a settings file sends it, when that is not its maker's own address. */
  address?: { host: string; from: string } | null;
}
interface Draft {
  /** The account that is changed; none for a new one. */
  id?: string;
  kind: string;
  name: string;
  own: boolean;
  only: string;
  command: string;
}
/** An id out of a name, that no other account has. */
export function idFor(name: string, taken: string[]): string {
  const base =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 28) || "agent";
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}
/** "a, b" or a line each. */
export const listOf = (t: string) => [
  ...new Set(
    t
      .split(/[\n,]/)
      .map((x) => x.trim())
      .filter(Boolean),
  ),
];

function OnOff(props: { label: string; on: boolean; off?: boolean; set: (on: boolean) => void }) {
  return (
    <button
      type="button"
      class="switch"
      role="switch"
      aria-checked={props.on}
      aria-label={props.label}
      disabled={props.off}
      onClick={() => props.set(!props.on)}
    />
  );
}
function Group(props: { title: string; end?: JSX.Element; children: JSX.Element }) {
  return (
    <section class="tools-group" aria-label={props.title}>
      <header>
        <h3 class="grow">{props.title}</h3>
        {props.end}
      </header>
      {props.children}
    </section>
  );
}
function Line(props: { title: string; says: string; locked?: boolean; children: JSX.Element }) {
  return (
    <div class="tools-row agents-line">
      <div class="grow">
        <div>{props.title}</div>
        <Show when={props.says}>
          <div class="meta">{props.says}</div>
        </Show>
      </div>
      <Show when={props.locked}>
        <span class="pref-lock" title="Set by your organisation">
          <Icon name="lock" size={12} /> Set by your organisation
        </span>
      </Show>
      {props.children}
    </div>
  );
}

export function AgentsPage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  const [who, setWho] = createSignal<Record<string, Signed | "asked">>({});
  const [getting, setGetting] = createSignal("");
  const [draft, setDraft] = createSignal<Draft | null>(null);
  const [wrong, setWrong] = createSignal("");
  const load = async () => {
    try {
      setWrong("");
      return await loadAccounts();
    } catch (e) {
      setWrong(text(e));
      return [];
    }
  };
  onMount(() => void load());

  const save = async (key: string, value: unknown) => {
    const ok = await savePref(key, value);
    if (ok) props.again();
    return ok;
  };
  const ready = (a: Account) => a.allowed && !!a.program && (!a.needs_tool || !!a.tool);
  const known = (a: Account): Signed | undefined => {
    const w = who()[a.id];
    return w === "asked" ? undefined : w;
  };
  /** Asks the program who is signed in; `quiet` leaves what is shown until it knows better. */
  const check = async (a: Account, quiet = false): Promise<Signed> => {
    if (!quiet || !who()[a.id]) setWho({ ...who(), [a.id]: "asked" });
    let r: Signed = { signed_in: null };
    try {
      r = await call<Signed>("ai.account.check", { agent: a.id }, 30_000);
    } catch (e) {
      if (!quiet) failed(e);
    }
    setWho({ ...who(), [a.id]: r });
    return r;
  };
  let gone = false;
  onCleanup(() => {
    gone = true;
  });
  const asked = new Set<string>();
  createEffect(() => {
    // Seen by itself: nobody should have to ask whether the sign-in worked.
    for (const a of accounts() ?? [])
      if (a.sign_in && ready(a) && !asked.has(a.id)) {
        asked.add(a.id);
        void check(a, true);
      }
  });
  const [signing, setSigning] = createSignal<string[]>([]);
  /** Looks until the sign-in in the terminal is done, for some minutes. */
  const until = async (a: Account) => {
    if (signing().includes(a.id)) return;
    setSigning([...signing(), a.id]);
    for (let i = 0; i < 100 && !gone; i++) {
      await new Promise((r) => setTimeout(r, 3000));
      if (gone) return;
      if (document.visibilityState !== "visible") continue;
      const r = await check(a, true);
      if (r.signed_in || r.signed_in === null) break;
    }
    setSigning(signing().filter((x) => x !== a.id));
  };
  const signIn = (a: Account) => {
    if (!a.sign_in) return;
    openView("terminal", {
      where: "bottom",
      props: {
        title: freeTitle(`Sign in: ${a.name}`),
        key: uid(),
        env: JSON.stringify(a.sign_in.env),
        run: a.sign_in.run,
      },
    });
    notify({
      kind: "info",
      text: `${a.vendor_title} asks you to sign in, in the terminal below. This app does not see your password.`,
    });
    void until(a);
  };
  const get = async (a: Account) => {
    const o = a.offer;
    if (!o) return;
    const size = o.size ? `, ${bytes(o.size)}` : "";
    const ok = await askConfirm({
      title: `Get the program for ${a.vendor_title}?`,
      body: `${o.file}${size}, from ${o.url}. Licence: ${o.licence}. It goes into this app's own folder.`,
      action: "Download",
    });
    if (!ok) return;
    setGetting(a.id);
    try {
      await call("ai.account.get", { agent: a.id, confirm: true }, 15 * 60_000);
      notify({ kind: "success", text: `${a.name} is ready. Sign in next.` });
    } catch (e) {
      failed(e);
    }
    setGetting("");
    void load();
  };
  const remove = async (a: Account) => {
    const known = a.id === a.vendor;
    const ok = await askConfirm({
      title: known ? `Switch ${a.name} off?` : `Remove ${a.name}?`,
      body: a.own_sign_in
        ? "Its own sign-in is deleted from this computer. Its sessions stay."
        : "The sign-in on this computer and its sessions stay.",
      action: known ? "Switch off" : "Remove",
    });
    if (!ok) return;
    try {
      if (a.own_sign_in) await call("ai.account.forget", { agent: a.id });
      if (known) await save(`ai.agents.${a.id}`, { off: true });
      else await call("settings.reset", { key: `ai.agents.${a.id}` });
    } catch (e) {
      failed(e);
    }
    props.again();
    void load();
  };
  const back = async (id: string) => {
    if (await save(`ai.agents.${id}`, {})) void load();
  };
  const forget = async (a: Account) => {
    const ok = await askConfirm({
      title: `Sign out of ${a.name}?`,
      body: "Its own sign-in is deleted from this computer. Others are not touched.",
      action: "Sign out",
    });
    if (!ok) return;
    try {
      await call("ai.account.forget", { agent: a.id });
      setWho({ ...who(), [a.id]: { signed_in: false } });
    } catch (e) {
      failed(e);
    }
  };
  const edit = (a: Account) => {
    const c = props.read(`ai.agents.${a.id}.command`) as string | string[] | undefined;
    const words = typeof c === "string" ? [c] : (c ?? []);
    setDraft({
      id: a.id,
      kind: a.vendor,
      name: a.name,
      own: a.own_sign_in,
      only: a.only_in.join("\n"),
      command: words.join("\n"),
    });
  };
  const keepDraft = async () => {
    const d = draft();
    if (!d) return;
    const command = d.command
      .split("\n")
      .map((x) => x.trim())
      .filter(Boolean);
    const id =
      d.id ??
      idFor(
        d.name,
        (accounts() ?? []).map((a) => a.id),
      );
    // What this form does not show stays as it was.
    const {
      command: _c,
      off: _o,
      ...was
    } = (props.read(`ai.agents.${id}`) ?? {}) as Record<string, unknown>;
    const spec = {
      ...was,
      kind: d.kind,
      name: d.name.trim(),
      own_sign_in: d.own,
      only_in: listOf(d.only),
      ...(command.length ? { command } : {}),
    };
    if (await save(`ai.agents.${id}`, spec)) {
      setDraft(null);
      void load();
    }
  };
  const draftOk = () => {
    const d = draft();
    return !!d?.name.trim() && (d.kind !== "other" || !!d.command.trim());
  };

  /** What one has to know of an account, in a few words. */
  const says = (a: Account): { text: string; bad?: boolean } => {
    if (!a.allowed) return { text: "Not allowed by your organisation" };
    if (getting() === a.id) return { text: "Downloading" };
    if (!a.program) return { text: a.needs ? `Needs ${a.needs}` : "Its program was not found" };
    if (a.needs_tool && !a.tool) return { text: `Needs ${a.needs_tool} on this computer` };
    const w = who()[a.id];
    if (w === "asked") return { text: "Looking who is signed in" };
    if (w?.signed_in)
      return { text: `Signed in${w.as ? ` as ${w.as}` : ""}${w.plan ? `, ${w.plan}` : ""}` };
    if (signing().includes(a.id)) return { text: "Waits for your sign-in in the terminal" };
    if (w?.signed_in === false) return { text: w.said || "Not signed in", bad: true };
    if (w) return { text: "It does not say who is signed in; it asks when it is used" };
    return { text: a.running ? "Runs" : "Ready" };
  };
  const off = () => {
    const all = (props.read("ai.agents") ?? {}) as Record<string, { off?: boolean } | null>;
    return VENDORS.filter((v) => all[v.value]?.off === true);
  };
  const may = () => {
    const v = props.read("ai.allow");
    return Array.isArray(v) ? (v as string[]) : [];
  };

  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          Agents are the makers' own programs, run by this app with your own sign-in. The app never
          sees or keeps a password or a token of them.
        </p>
      </div>
      <Show when={wrong()}>
        <p class="s-warn">{wrong()}</p>
      </Show>
      <Group
        title="Accounts"
        end={
          <button
            type="button"
            class="btn sm"
            disabled={props.locked("ai.agents") || !!draft()}
            onClick={() => setDraft({ kind: "claude", name: "", own: true, only: "", command: "" })}
          >
            <Icon name="plus" size={12} /> Add an account
          </button>
        }
      >
        <For each={accounts() ?? []}>
          {(a) => (
            <div class="tools-row agents-line" classList={{ off: !a.allowed }}>
              <div class="grow">
                <div class="agents-name">
                  <span>{a.name}</span>
                  <Show when={a.id === usual()}>
                    <span class="meta">usual</span>
                  </Show>
                </div>
                <div class="meta">
                  <Show when={known(a)?.signed_in}>
                    <Icon name="check" size={12} class="agents-in" />{" "}
                  </Show>
                  <span classList={{ "s-warn": !!says(a).bad }}>{says(a).text}</span>
                  <Show when={a.own_sign_in}>. A sign-in of its own</Show>
                  <Show when={a.only_in.length}>. Only in {a.only_in.join(", ")}</Show>
                </div>
                <Show when={known(a)?.address}>
                  {(x) => (
                    <div class="meta">
                      Uses the server <span class="mono">{x().host}</span>, set in {tidy(x().from)}
                    </div>
                  )}
                </Show>
              </div>
              <Show when={a.allowed && !a.program && a.offer}>
                <button
                  type="button"
                  class="btn sm"
                  disabled={!!getting()}
                  onClick={() => void get(a)}
                >
                  Get it…
                </button>
              </Show>
              <Show when={ready(a) && a.sign_in && known(a) && !known(a)?.signed_in}>
                <button
                  type="button"
                  class="btn sm"
                  classList={{ primary: known(a)?.signed_in === false }}
                  onClick={() => signIn(a)}
                >
                  Sign in…
                </button>
              </Show>
              <button
                type="button"
                class="icon-btn"
                title="More"
                aria-label={`More for ${a.name}`}
                aria-haspopup="menu"
                onClick={(e) => {
                  const b = e.currentTarget.getBoundingClientRect();
                  const locked = props.locked("ai.agents");
                  openContextMenu(
                    b.left,
                    b.bottom + 3,
                    [
                      {
                        label: "Use it for new sessions",
                        checked: a.id === usual(),
                        disabled: props.locked("ai.agent") || !a.allowed,
                        run: () => void save("ai.agent", a.id).then(load),
                      },
                      { label: "Change…", disabled: locked, run: () => edit(a) },
                      ...(ready(a) && a.sign_in
                        ? [
                            { label: "Look who is signed in", run: () => void check(a) },
                            { label: "Sign in as somebody else…", run: () => signIn(a) },
                          ]
                        : []),
                      ...(a.running
                        ? [
                            {
                              label: "Stop its program",
                              run: () =>
                                void call("ai.agent.stop", { agent: a.id }).then(load, failed),
                            },
                          ]
                        : []),
                      "-",
                      ...(a.own_sign_in ? [{ label: "Sign out…", run: () => void forget(a) }] : []),
                      {
                        label: a.id === a.vendor ? "Switch off…" : "Remove…",
                        disabled: locked,
                        run: () => void remove(a),
                      },
                    ],
                    { back: e.currentTarget },
                  );
                }}
              >
                <Icon name="more" size={14} />
              </button>
            </div>
          )}
        </For>
        <For each={off()}>
          {(v) => (
            <div class="tools-row off">
              <span class="tools-name">{v.label}</span>
              <span class="meta grow">Switched off</span>
              <button type="button" class="btn ghost sm" onClick={() => void back(v.value)}>
                Switch on
              </button>
            </div>
          )}
        </For>
        <Show when={draft()}>
          {(d) => (
            <form
              class="run-form agents-form"
              onSubmit={(e) => {
                e.preventDefault();
                if (draftOk()) void keepDraft();
              }}
            >
              <div class="signin-row">
                <span class="fg2 signin-label">Agent</span>
                <div class="grow">
                  <Select
                    label="Agent"
                    value={d().kind}
                    options={d().id ? VENDORS.filter((v) => v.value === d().kind) : VENDORS}
                    onChange={(kind) => setDraft({ ...d(), kind })}
                  />
                </div>
              </div>
              <div class="signin-row">
                <span class="fg2 signin-label">Name</span>
                <div class="grow">
                  <input
                    class="input"
                    aria-label="Name"
                    placeholder="Claude, company"
                    value={d().name}
                    onInput={(e) => setDraft({ ...d(), name: e.currentTarget.value })}
                  />
                </div>
              </div>
              <div class="signin-row">
                <span class="fg2 signin-label" />
                <div class="grow">
                  <label class="run-check">
                    <input
                      type="checkbox"
                      checked={d().own}
                      onChange={(e) => setDraft({ ...d(), own: e.currentTarget.checked })}
                    />
                    <span>A sign-in of its own</span>
                  </label>
                  <p class="meta">
                    Apart from the one your terminal uses, so a company and a private account can be
                    used side by side.
                  </p>
                </div>
              </div>
              <div class="signin-row">
                <span class="fg2 signin-label">Only in</span>
                <div class="grow">
                  <textarea
                    class="input mono"
                    rows={2}
                    aria-label="Only in"
                    spellcheck={false}
                    placeholder="everywhere"
                    value={d().only}
                    onInput={(e) => setDraft({ ...d(), only: e.currentTarget.value })}
                  />
                  <p class="meta">
                    Folders, or names of organisations on the Git server; a line each. It is not
                    offered for other projects.
                  </p>
                </div>
              </div>
              <div class="signin-row">
                <span class="fg2 signin-label">Program</span>
                <div class="grow">
                  <textarea
                    class="input mono"
                    rows={2}
                    aria-label="Program and its words"
                    spellcheck={false}
                    placeholder={d().kind === "other" ? "/path/to/agent" : "found by itself"}
                    value={d().command}
                    onInput={(e) => setDraft({ ...d(), command: e.currentTarget.value })}
                  />
                  <p class="meta">The program first, then what it is started with, a line each.</p>
                </div>
              </div>
              <div class="agents-form-end">
                <button type="button" class="btn ghost sm" onClick={() => setDraft(null)}>
                  Cancel
                </button>
                <button type="submit" class="btn primary sm" disabled={!draftOk()}>
                  {d().id ? "Save" : "Add"}
                </button>
              </div>
            </form>
          )}
        </Show>
      </Group>

      <Group title="Allowed without a question">
        <For each={MAY}>
          {([id, title, about]) => (
            <Line title={title} says={about} locked={props.locked("ai.allow")}>
              <OnOff
                label={title}
                on={may().includes(id)}
                off={props.locked("ai.allow")}
                set={(on) =>
                  void save("ai.allow", on ? [...may(), id] : may().filter((x) => x !== id))
                }
              />
            </Line>
          )}
        </For>
      </Group>

      <Group title="Window and editor">
        <For each={WINDOW}>
          {([key, title, about]) => (
            <Line title={title} says={about} locked={props.locked(`ui.agents.${key}`)}>
              <OnOff
                label={title}
                on={agentPrefs()[key]}
                off={props.locked(`ui.agents.${key}`)}
                set={(on) => void saveAgentPref(key, on)}
              />
            </Line>
          )}
        </For>
        <Line title="What sends" says="" locked={props.locked("ui.agents.send")}>
          <Select
            label="What sends"
            value={agentPrefs().send}
            options={[
              { value: "enter", label: "Enter" },
              { value: "mod", label: "Command or Ctrl with Enter" },
            ]}
            onChange={(v) => void saveAgentPref("send", v as AgentPrefs["send"])}
          />
        </Line>
      </Group>

      <Group title="Sessions">
        <Line
          title="Keep sessions"
          says="On this computer only. Off, they are gone when the app is closed."
          locked={props.locked("ai.sessions.keep")}
        >
          <OnOff
            label="Keep sessions"
            on={props.read("ai.sessions.keep") !== false}
            off={props.locked("ai.sessions.keep")}
            set={(on) => void save("ai.sessions.keep", on)}
          />
        </Line>
        <For each={NUMBERS}>
          {([key, title, about, usually, least]) => (
            <Line title={title} says={about} locked={props.locked(key)}>
              <input
                class="input num agents-number"
                inputmode="numeric"
                aria-label={title}
                disabled={props.locked(key)}
                value={String(props.read(key) ?? usually)}
                onChange={(e) => {
                  const n = Number(e.currentTarget.value.trim());
                  if (Number.isInteger(n) && n >= least && e.currentTarget.value.trim())
                    void save(key, n);
                  else e.currentTarget.value = String(props.read(key) ?? usually);
                }}
              />
            </Line>
          )}
        </For>
      </Group>
    </div>
  );
}
