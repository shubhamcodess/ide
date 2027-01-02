/** Settings, Agents: the accounts, what an agent may do by itself, and how its window behaves. */
import { createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { failed, text } from "../core/access";
import {
  chooseAccount,
  getProgram,
  getting,
  hearAccounts,
  isReady,
  looking,
  lookWho,
  refresh,
  signIn,
  signing,
  signOut,
  who,
} from "../core/accounts";
import { type Signed, signedAs } from "../core/accountText";
import { type AgentPrefs, agentPrefs, awake, saveAgentPref, saveAwake } from "../core/agentPrefs";
import { type Account, accounts, loadAccounts, sessions, usual, watching } from "../core/agents";
import { askConfirm } from "../core/confirm";
import { ago } from "../core/estate";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { asked, connectionOf, dropOwn, hearOwn, loadOwn, own, setAsked } from "../core/own";
import { type Connection, markOf, sayNumber, spentSays } from "../core/ownText";
import { tidy } from "../core/places";
import { savePref } from "../core/prefs";
import { call } from "../core/rpc";
import { choosePanelParts, PARTS, partsOff } from "../core/sessionPanel";
import { VendorMark } from "../kit/agentMarks";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { AgentCommit, AgentGit, AgentSuggest, AgentTerminal } from "./agentCommit";
import { Group, idFor, Line, listOf, OnOff, Row } from "./agentParts";
import { AgentSwarm } from "./agentSwarm";
import { AgentTools } from "./agentTools";
import { OwnForm } from "./ownForm";
import { OwnRules } from "./ownRules";
import "./toolsPage.css";
import "./agentsPage.css";

const VENDORS = [
  { value: "claude", label: "Claude Code" },
  { value: "codex", label: "Codex" },
  { value: "copilot", label: "GitHub Copilot" },
  { value: "bob", label: "IBM Bob" },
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
    "ai.sessions.steer_after",
    "Seconds a message waits before a working agent hears it",
    "Until then it can be cancelled, or sent at once.",
    6,
    0,
  ],
  [
    "ai.sessions.compact_at",
    "Compact a session when it is this full, in %",
    "After a turn, with agents that know /compact. 0 leaves it to the agent.",
    0,
    0,
  ],
  [
    "ai.idle_minutes",
    "Minutes until a session nobody uses is put to rest",
    "Its program ends and gives back its memory. Your next message goes on where it was.",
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
  [
    "cursor",
    "Show where an agent is",
    "Its cursor and name at the line it reads or changes, in files that are open.",
  ],
  ["thinking", "Show its thinking", "Among the steps, folded."],
  [
    "steer",
    "Messages reach a working agent at once",
    "Claude and Codex take them into what they do and go on. Off, or with other agents, they wait for the end of the turn.",
  ],
  [
    "paste",
    "Long pasted text goes along as a piece",
    "More than 15 lines or 1,500 letters. A click shows it, and puts it into the box if you like. Off: it always goes into the box.",
  ],
  [
    "passes",
    "Marks for your messages",
    "At the left of a wide conversation; a click goes to the message.",
  ],
  [
    "usage",
    "Show what is used of a plan",
    "In the status line, as the account's own program tells it.",
  ],
  [
    "run",
    "Run commands of an answer",
    "A click runs them in a terminal of this app. That session can read this terminal then.",
  ],
  [
    "output",
    "Give the output back by itself",
    "When a command you ran from an answer ends, the agent gets its output and goes on.",
  ],
  ["tell_asks", "Say when an agent waits for an answer", ""],
  ["tell_done", "Say when an agent is done", ""],
];
interface Draft {
  /** The account that is changed; none for a new one. */
  id?: string;
  kind: string;
  /** Copilot with a key or a model of one's own: another form (ownForm.tsx). */
  mine?: boolean;
  /** A connection of the organisation that it is for. */
  given?: Connection;
  name: string;
  own: boolean;
  only: string;
  /** Its model runs on this computer. */
  local?: boolean;
  command: string;
}
export function AgentsPage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  const [draft, setDraft] = createSignal<Draft | null>(null);
  const [saving, setSaving] = createSignal(false);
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
  const fresh = (): Draft => ({ kind: "claude", name: "", own: true, only: "", command: "" });
  onMount(() => {
    hearAccounts();
    hearOwn();
    void loadOwn().catch(() => undefined);
    onCleanup(watching());
    void refresh().catch((e) => setWrong(text(e)));
  });

  // "Add Copilot with my own key" of a menu leads here.
  createEffect(() => {
    if (!asked()) return;
    setAsked("");
    if (!props.locked("ai.agents")) setDraft({ ...fresh(), kind: "copilot", mine: true });
  });

  const save = async (key: string, value: unknown) => {
    const ok = await savePref(key, value);
    if (ok) props.again();
    return ok;
  };
  const known = (a: Account): Signed | undefined => who()[a.id];
  /** A company's settings file decides for the Claude of the terminal: one's own goes beside it. */
  const alone = (a: Account) =>
    !!known(a)?.address &&
    !a.own_sign_in &&
    !(accounts() ?? []).some((b) => b.vendor === a.vendor && b.own_sign_in);
  const remove = async (a: Account) => {
    const known = a.id === a.vendor;
    const ok = await askConfirm({
      title: known ? `Switch ${a.name} off?` : `Remove ${a.name}?`,
      body: a.own_sign_in
        ? "Its own sign-in is deleted from this computer. Its sessions stay."
        : a.connection
          ? "Its key is deleted from your keychain. Its sessions stay."
          : "The sign-in on this computer and its sessions stay.",
      action: known ? "Switch off" : "Remove",
    });
    if (!ok) return;
    try {
      if (a.own_sign_in) await call("ai.account.forget", { agent: a.id });
      if (a.connection) await dropOwn(a);
      else if (known) await savePref(`ai.agents.${a.id}`, { off: true });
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
      await signOut(a.id);
    } catch (e) {
      failed(e);
    }
  };
  const edit = (a: Account) => {
    if (a.connection) return setDraft({ ...fresh(), id: a.id, kind: a.vendor, mine: true });
    const c = props.read(`ai.agents.${a.id}.command`) as string | string[] | undefined;
    const words = typeof c === "string" ? [c] : (c ?? []);
    setDraft({
      id: a.id,
      kind: a.vendor,
      name: a.name,
      own: a.own_sign_in,
      only: a.only_in.join("\n"),
      local: props.read(`ai.agents.${a.id}.local`) === true,
      command: words.join("\n"),
    });
  };
  const keepDraft = async () => {
    const d = draft();
    if (!d || saving()) return;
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
      local: _l,
      ...was
    } = (props.read(`ai.agents.${id}`) ?? {}) as Record<string, unknown>;
    const spec = {
      ...was,
      kind: d.kind,
      name: d.name.trim(),
      own_sign_in: d.own,
      only_in: listOf(d.only),
      ...(d.local ? { local: true } : {}),
      ...(command.length ? { command } : {}),
    };
    setSaving(true);
    const ok = await savePref(`ai.agents.${id}`, spec);
    if (ok) {
      setDraft(null);
      await refresh().catch(failed);
      props.again();
      const w = who()[id];
      const a = accounts()?.find((x) => x.id === id);
      notify({
        kind: "success",
        text: `${spec.name} is saved.`,
        actions:
          a?.sign_in && isReady(a) && w?.signed_in === false
            ? [{ label: "Sign in…", run: () => void signIn(id) }]
            : undefined,
      });
    }
    setSaving(false);
  };
  /** The account of a maker that is there from the start. */
  const builtIn = (d: Draft) => !!d.id && d.id === d.kind;
  const draftOk = () => {
    const d = draft();
    return !!d?.name.trim() && (d.kind !== "other" || !!d.command.trim());
  };

  /** When it last did what it was asked: then it is signed in, whatever it says. */
  const usedAt = (a: Account) =>
    Math.max(0, ...sessions().map((s) => (s.agent === a.id && s.state === "done" ? s.used : 0)));

  /** What one has to know of an account, in a few words. */
  const says = (a: Account): { text: string; bad?: boolean } => {
    if (!a.allowed) return { text: "Not allowed by your organisation" };
    if (getting() === a.id) return { text: "Downloading" };
    if (!a.program) return { text: a.needs ? `Needs ${a.needs}` : "Its program was not found" };
    if (a.needs_tool && !a.tool) return { text: `Needs ${a.needs_tool} on this computer` };
    if (a.connection) return ownSays(a);
    const w = known(a);
    if (looking().includes(a.id)) return { text: "Looking who is signed in" };
    if (w?.signed_in) return { text: signedAs(w) };
    if (signing().includes(a.id)) return { text: "Waits for your sign-in in the browser" };
    if (w?.signed_in === false) return { text: w.said || "Not signed in", bad: true };
    const used = usedAt(a);
    if (w && used) return { text: `Ready, last used ${ago(used / 1000)}` };
    if (w) return { text: "Ready. It does not say who is signed in" };
    return { text: a.running ? "Runs" : "Ready" };
  };
  /** Of one with a key or a model of one's own: which model, where it is, and what it used. */
  const ownSays = (a: Account): { text: string; bad?: boolean } => {
    const c = connectionOf(a) ?? a.connection;
    if (!c) return { text: "Ready" };
    const bad = c.why || c.over;
    if (bad) return { text: bad, bad: true };
    const more = (c.models?.length ?? 1) - 1;
    const used = spentSays(c.today, c.price);
    const most = c.tokens_a_day ? ` of ${sayNumber(c.tokens_a_day)}` : "";
    return {
      text: [
        `${c.usual ?? "A model"}${more > 0 ? ` and ${more} more` : ""}, ${c.stays ? "on this computer" : `at ${c.host}`}`,
        used ? `Today ${used}${most}` : "",
      ]
        .filter(Boolean)
        .join(". "),
    };
  };
  /** Those of the organisation that no account uses yet. */
  const givenOnes = () =>
    (own()?.connections ?? []).filter(
      (c) => c.locked && !c.why && !(accounts() ?? []).some((a) => a.connection?.id === c.id),
    );
  const noOwn = () => {
    const r = own()?.rules;
    return !!r && (r.closed || r.refused);
  };
  /** One that is there can still be changed or looked at, whatever is allowed now. */
  const mine = () => !!draft()?.mine && (!noOwn() || !!draft()?.id);
  const off = () => {
    const all = (props.read("ai.agents") ?? {}) as Record<string, { off?: boolean } | null>;
    return VENDORS.filter((v) => all[v.value]?.off === true);
  };
  const may = () => {
    const v = props.read("ai.allow");
    return Array.isArray(v) ? (v as string[]) : [];
  };

  const put = (p: Partial<Draft>) => {
    const d = draft();
    if (d) setDraft({ ...d, ...p });
  };
  /** Which agent it is, and for Copilot, who answers. */
  const which = () => (
    <>
      <Row label="Agent">
        <Select
          label="Agent"
          value={draft()?.kind ?? ""}
          options={draft()?.id ? VENDORS.filter((v) => v.value === draft()?.kind) : VENDORS}
          onChange={(kind) => put({ kind, mine: false })}
        />
      </Row>
      <Show when={draft()?.kind === "copilot" && !draft()?.id}>
        <Row
          label="With"
          says={
            noOwn()
              ? "Your organisation does not allow keys and models of your own."
              : "Each is an account of its own. They can be used side by side."
          }
        >
          <fieldset class="segmented" aria-label="With">
            <button
              type="button"
              class="btn sm"
              classList={{ on: !mine() }}
              aria-pressed={!mine()}
              onClick={() => put({ mine: false })}
            >
              A subscription
            </button>
            <button
              type="button"
              class="btn sm"
              classList={{ on: mine() }}
              aria-pressed={mine()}
              disabled={noOwn()}
              onClick={() => put({ mine: true })}
            >
              My own key or model
            </button>
          </fieldset>
        </Row>
      </Show>
    </>
  );

  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          Agents are the makers' own programs, run by this app with your own sign-in. The app never
          sees or keeps a password or a token of them. Keys of your own go to your keychain.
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
            onClick={() => setDraft(fresh())}
          >
            <Icon name="plus" size={12} /> Add an account
          </button>
        }
      >
        <For each={accounts() ?? []}>
          {(a) => (
            <div class="tools-row agents-line" classList={{ off: !a.allowed }}>
              <VendorMark vendor={a.vendor} size={18} />
              <div class="grow">
                <div class="agents-name">
                  <span>{a.name}</span>
                  <Show when={a.connection}>
                    {(c) => <span class="chip">{markOf(connectionOf(a) ?? c())}</span>}
                  </Show>
                  <Show when={a.id === usual()}>
                    <span class="meta">usual</span>
                  </Show>
                </div>
                <div class="meta">
                  <Show when={known(a)?.signed_in}>
                    <Icon name="check" size={12} class="agents-in" />{" "}
                  </Show>
                  <span classList={{ "s-warn": !!says(a).bad }}>{says(a).text}</span>
                  <Show when={a.sign_in}>
                    {a.own_sign_in ? ". A sign-in of its own" : ". The one your terminal uses"}
                  </Show>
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
                  onClick={() => void getProgram(a)}
                >
                  Get it…
                </button>
              </Show>
              <Show when={isReady(a) && alone(a) && a.several !== false}>
                <button
                  type="button"
                  class="btn sm"
                  title="Beside this one, with a sign-in of its own"
                  onClick={() => void chooseAccount(a.vendor, a.vendor_title)}
                >
                  Use my own…
                </button>
              </Show>
              <Show
                when={isReady(a) && a.sign_in && known(a) && !known(a)?.signed_in && !usedAt(a)}
              >
                <button
                  type="button"
                  class="btn sm"
                  classList={{ primary: known(a)?.signed_in === false }}
                  onClick={() => void signIn(a.id)}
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
                      ...(isReady(a) && a.sign_in
                        ? [
                            { label: "Look who is signed in", run: () => void lookWho(a.id) },
                            { label: "Sign in as somebody else…", run: () => void signIn(a.id) },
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
        <For each={givenOnes()}>
          {(c) => (
            <div class="tools-row agents-line">
              <VendorMark vendor="copilot" size={18} />
              <div class="grow">
                <div>{c.name}</div>
                <div class="meta">
                  For GitHub Copilot, {c.stays ? "on this computer" : `at ${c.host}`}. Given by your
                  organisation
                </div>
              </div>
              <button
                type="button"
                class="btn sm"
                disabled={props.locked("ai.agents") || !!draft()}
                onClick={() => setDraft({ ...fresh(), kind: "copilot", mine: true, given: c })}
              >
                Use it…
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
        <Show when={mine() && own()}>
          <OwnForm
            account={draft()?.id}
            given={draft()?.given}
            read={props.read}
            done={(id) => {
              setDraft(null);
              if (!id) return;
              props.again();
              const name = accounts()?.find((a) => a.id === id)?.name;
              notify({ kind: "success", text: `${name ?? "It"} is saved.` });
            }}
          >
            <Show when={!draft()?.id && !draft()?.given}>{which()}</Show>
          </OwnForm>
        </Show>
        <Show when={!mine() && draft()}>
          {(d) => (
            <form
              class="run-form agents-form"
              onSubmit={(e) => {
                e.preventDefault();
                if (draftOk()) void keepDraft();
              }}
            >
              {which()}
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
              <Show
                when={(!builtIn(d()) && d().kind !== "bob") || d().own}
                fallback={
                  <div class="signin-row">
                    <span class="fg2 signin-label">Sign-in</span>
                    <p class="meta grow">
                      {d().kind === "bob"
                        ? "The one your terminal uses. Bob keeps one sign-in on a computer."
                        : "The one your terminal uses. For another one, add an account: both stay side by side."}
                    </p>
                  </div>
                }
              >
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
                      Apart from the one your terminal uses, so a company and a private account can
                      be used side by side.
                    </p>
                  </div>
                </div>
              </Show>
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
                <span class="fg2 signin-label" />
                <div class="grow">
                  <label class="run-check">
                    <input
                      type="checkbox"
                      checked={!!d().local}
                      onChange={(e) => setDraft({ ...d(), local: e.currentTarget.checked })}
                    />
                    <span>Its model runs on this computer</span>
                  </label>
                  <p class="meta">
                    Then it also gets notes that are only for models on this computer.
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
                <button type="submit" class="btn primary sm" disabled={!draftOk() || saving()}>
                  {saving() ? "Saving…" : d().id ? "Save" : "Add"}
                </button>
              </div>
            </form>
          )}
        </Show>
      </Group>

      <OwnRules read={props.read} locked={props.locked} save={save} again={props.again} />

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

      <AgentTools read={props.read} locked={props.locked} save={save} />

      <AgentCommit read={props.read} locked={props.locked} save={save} />
      <AgentGit read={props.read} locked={props.locked} save={save} />
      <AgentSuggest read={props.read} locked={props.locked} save={save} />
      <AgentTerminal read={props.read} locked={props.locked} save={save} />
      <AgentSwarm read={props.read} locked={props.locked} save={save} />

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
        <Line
          title="Parts of the session panel"
          says="Each shows only while there is something in it."
          locked={props.locked("ui.agents.panel_off")}
        >
          <button
            type="button"
            class="btn sm"
            disabled={props.locked("ui.agents.panel_off")}
            aria-haspopup="menu"
            onClick={(e) => choosePanelParts(e.currentTarget)}
          >
            {PARTS.length - partsOff().length} of {PARTS.length}
            <Icon name="chevron" size={12} />
          </button>
        </Line>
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

      <Group title="Logs of running applications">
        <Line
          title="An agent attaches them by itself"
          says="So that it can read the output of what runs here, by name or port. It only reads. You can always attach and take off yourself."
          locked={props.locked("ai.logs.attach")}
        >
          <Select
            label="An agent attaches them by itself"
            off={props.locked("ai.logs.attach")}
            value={String(props.read("ai.logs.attach") ?? "apps")}
            options={[
              {
                value: "apps",
                label: "Applications of its projects",
                about: "It asks first for any other terminal",
              },
              { value: "ask", label: "Only after asking" },
              { value: "never", label: "Never, only I attach them" },
            ]}
            onChange={(v) => void save("ai.logs.attach", v)}
          />
        </Line>
        <Line
          title="Tell the agent about new errors"
          says="Of the logs attached to its session. By itself, it looks for the cause and changes nothing; then it waits until you say something."
          locked={props.locked("ai.logs.tell")}
        >
          <Select
            label="Tell the agent about new errors"
            off={props.locked("ai.logs.tell")}
            value={String(props.read("ai.logs.tell") ?? "no")}
            options={[
              { value: "no", label: "No, only show me" },
              { value: "next", label: "With my next message" },
              { value: "itself", label: "By itself, once" },
            ]}
            onChange={(v) => void save("ai.logs.tell", v)}
          />
        </Line>
        <Line
          title="Hide secrets in logs"
          says="Passwords, tokens, keys and the like are blanked out before an agent reads a log or a terminal. It goes by their looks and can miss some."
          locked={props.locked("ai.logs.hide")}
        >
          <OnOff
            label="Hide secrets in logs"
            on={props.read("ai.logs.hide") !== false}
            off={props.locked("ai.logs.hide")}
            set={(on) => void save("ai.logs.hide", on)}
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
        <Line
          title="Commands in terminals of the app"
          says="What agents run shows its output as it comes. You can open it as a terminal, and stop it, where the agent leaves running it to the app. Counts for agents that start after this."
          locked={props.locked("ai.sessions.terminals")}
        >
          <OnOff
            label="Commands in terminals of the app"
            on={props.read("ai.sessions.terminals") !== false}
            off={props.locked("ai.sessions.terminals")}
            set={(on) => void save("ai.sessions.terminals", on)}
          />
        </Line>
        <Line
          title="Agents name their sessions"
          says="With the first message, the agent of the session is asked for a short name, with its quickest model. Otherwise the first words are the name."
          locked={props.locked("ai.sessions.names")}
        >
          <OnOff
            label="Agents name their sessions"
            on={props.read("ai.sessions.names") !== false}
            off={props.locked("ai.sessions.names")}
            set={(on) => void save("ai.sessions.names", on)}
          />
        </Line>
        <Line
          title="Keep the computer awake"
          says="While an agent works. Not while it waits for you, and the screen may go dark."
          locked={props.locked("ai.sessions.awake")}
        >
          <OnOff
            label="Keep the computer awake"
            on={awake()}
            off={props.locked("ai.sessions.awake")}
            set={(on) => void saveAwake(on)}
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
