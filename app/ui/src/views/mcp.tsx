/** MCP servers of others in one place: which there are, how they do, who uses them and what for. */
import { createEffect, createMemo, createSignal, For, on, onMount, Show } from "solid-js";
import { folderHere, loadAccounts, nameOf, openSession, session, sessions } from "../core/agents";
import { titleOf } from "../core/agentText";
import { askConfirm } from "../core/confirm";
import {
  type Called,
  connect,
  doing,
  enabled,
  type Found,
  type Known,
  lineOf,
  refresh,
  saidOf,
  servers,
  signIn,
  trouble,
  WAY,
  watchServers,
} from "../core/mcp";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { tidy } from "../core/places";
import { call } from "../core/rpc";
import { VendorMark } from "../kit/agentMarks";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { AgentMark } from "./agentMark";
import { OnOff } from "./agentParts";
import { McpForm } from "./mcpForm";
import { Thing, ThingGroup, Things } from "./things";
import "./agents.css";
import "./kafka.css";
import "./toolsPage.css";
import "./mcp.css";

const [width, setWidth] = remembered("mcp.detail", 480);

const WHEN = new Intl.DateTimeFormat(undefined, { dateStyle: "short", timeStyle: "medium" });
const TODAY = new Intl.DateTimeFormat(undefined, { timeStyle: "medium" });
const when = (iso: string) => {
  const t = new Date(iso);
  return (t.toDateString() === new Date().toDateString() ? TODAY : WHEN).format(t);
};
const took = (ms: number) => (ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`);
/** Who uses it now; a session that was deleted uses nothing. */
const here = (k: Known) => k.links.filter((l) => !l.chat || !sessions().length || session(l.chat));
const many = (n: number, one: string, more = `${one}s`) => `${n} ${n === 1 ? one : more}`;
const whereOf = (s: { command?: string; args?: string[]; url?: string }) => s.url || lineOf(s);

async function quietly(cmd: string, params: object) {
  try {
    await call(cmd, params, 30_000);
  } catch (e) {
    notify({ kind: "error", text: saidOf(e) });
  }
  await refresh();
}
async function remove(k: Known) {
  const yes = await askConfirm({
    title: `Remove ${k.server.name}?`,
    body: "Agents get it no more, and its values and sign-in are deleted from your keychain. What it was used for stays in the history.",
    action: "Remove",
  });
  if (yes) await quietly("mcp.remove", { name: k.server.name });
}

const lookOf = (k: Known) =>
  k.refused || k.is === "failed" ? "bad" : k.is === "sign_in" ? "warn" : k.is === "on" ? "on" : "";
/** Nobody has to look at a colour: the line under the name says the same. */
function Sign(props: { k: Known }) {
  return (
    <span class={`mcp-state ${lookOf(props.k)}`}>
      <Show when={props.k.is === "starting" || props.k.signing} fallback={<i aria-hidden="true" />}>
        <span class="busy-ring" aria-hidden="true" />
      </Show>
    </span>
  );
}

const menuOf = (k: Known, change: (k: Known) => void): MenuEntry[] => [
  { label: k.is === "on" ? "Connect again" : "Connect", run: () => void connect(k.server.name) },
  ...(k.is === "on"
    ? [{ label: "Disconnect", run: () => void quietly("mcp.close", { name: k.server.name }) }]
    : []),
  ...(k.server.type === "stdio"
    ? []
    : k.signed_in
      ? [{ label: "Sign out", run: () => void quietly("mcp.sign_out", { name: k.server.name }) }]
      : [{ label: "Sign in…", run: () => void signIn(k.server.name) }]),
  "-",
  {
    label: "Change it…",
    disabled: k.settings,
    reason: "It comes with the settings and is changed there",
    run: () => change(k),
  },
  {
    label: "Remove…",
    danger: true,
    disabled: k.settings,
    reason: "It comes with the settings and is changed there",
    run: () => void remove(k),
  },
];

export function McpServers() {
  const [chosen, setChosen] = createSignal("");
  const [form, setForm] = createSignal<{ of?: Known } | null>(null);
  const change = (of: Known) => setForm({ of });
  onMount(() => {
    watchServers();
    void loadAccounts().catch(() => undefined);
  });
  const [found, setFound] = createSignal<Found[]>([]);
  // What others have changes only with what one has oneself: not each time a
  // server says how it does.
  const names = createMemo(() =>
    servers()
      ?.map((k) => k.server.name)
      .join("\n"),
  );
  createEffect(
    on([names, folderHere], ([list, root]) => {
      if (list === undefined) return;
      call<{ found: Found[] }>("mcp.found", { roots: root ? [root] : [] }).then(
        (r) => setFound(r.found.filter((f) => !f.known)),
        () => setFound([]),
      );
    }),
  );
  const one = createMemo(() => servers()?.find((k) => k.server.name === chosen()));
  const own = () => (servers() ?? []).filter((k) => !k.settings && !k.server.plugin);
  const plugins = () => [
    ...new Set((servers() ?? []).map((k) => k.server.plugin ?? "").filter(Boolean)),
  ];
  const given = () => (servers() ?? []).filter((k) => k.settings);
  const tools = () => [...new Set(found().map((f) => f.of))];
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
                <Show when={!enabled()}>
                  <p class="view-empty">MCP servers are switched off in Settings, MCP servers.</p>
                </Show>
                <Things label="MCP servers">
                  <ThingGroup
                    title="Added by you"
                    says="Every agent gets these, unless you say otherwise at a server."
                    count={own().length}
                    add={{ label: "Add a server", run: () => setForm({}) }}
                  >
                    <Rows
                      each={own()}
                      by={(k) => k.server.name}
                      fallback={
                        <Show when={servers()}>
                          <p class="thing-none">
                            None yet. A server gives agents more tools: tickets, documents, a
                            browser.
                          </p>
                        </Show>
                      }
                    >
                      {(k) => (
                        <Mine
                          k={k()}
                          chosen={chosen() === k().server.name}
                          choose={() =>
                            setChosen(chosen() === k().server.name ? "" : k().server.name)
                          }
                          change={change}
                        />
                      )}
                    </Rows>
                  </ThingGroup>
                  <For each={plugins()}>
                    {(of) => {
                      const its = () => (servers() ?? []).filter((k) => k.server.plugin === of);
                      return (
                        <ThingGroup
                          title={`From the plugin ${of}`}
                          says="They count while it is on, and go when it is removed."
                          sign={<Icon name="plugin" size={14} />}
                          count={its().length}
                        >
                          <Rows each={its()} by={(k) => k.server.name}>
                            {(k) => (
                              <Mine
                                k={k()}
                                chosen={chosen() === k().server.name}
                                choose={() =>
                                  setChosen(chosen() === k().server.name ? "" : k().server.name)
                                }
                                change={change}
                              />
                            )}
                          </Rows>
                        </ThingGroup>
                      );
                    }}
                  </For>
                  <Show when={given().length}>
                    <ThingGroup
                      title="From the settings"
                      says="They come with the settings of this project or your organisation, and are changed there."
                      count={given().length}
                    >
                      <Rows each={given()} by={(k) => k.server.name}>
                        {(k) => (
                          <Mine
                            k={k()}
                            chosen={chosen() === k().server.name}
                            choose={() =>
                              setChosen(chosen() === k().server.name ? "" : k().server.name)
                            }
                            change={change}
                          />
                        )}
                      </Rows>
                    </ThingGroup>
                  </Show>
                  <For each={tools()}>
                    {(of) => {
                      const its = () => found().filter((f) => f.of === of);
                      return (
                        <ThingGroup
                          title={`In ${of}`}
                          says={`Only ${of} has these. Add one to give it to every agent.`}
                          sign={<VendorMark vendor={vendorNamed(of)} size={14} />}
                          count={its().length}
                        >
                          <Rows each={its()} by={(f) => `${f.file}\n${f.project}\n${f.name}`}>
                            {(f) => <Theirs f={f()} done={setChosen} />}
                          </Rows>
                        </ThingGroup>
                      );
                    }}
                  </For>
                </Things>
              </div>
            </div>
            <Show when={one()?.server.name} keyed>
              <Grip
                label="Width of the details"
                size={width()}
                min={300}
                max={900}
                grows="left"
                set={setWidth}
              />
              <Detail k={one() as Known} width={width()} change={change} />
            </Show>
          </div>
        </div>
      }
    >
      {(f) => (
        <McpForm
          of={f.of}
          done={(name) => {
            if (name) setChosen(name);
            setForm(null);
          }}
        />
      )}
    </Show>
  );
}

/** The mark of a tool that has servers of its own. */
const vendorNamed = (of: string) => (/claude/i.test(of) ? "claude" : of.toLowerCase());

function Mine(props: {
  k: Known;
  chosen: boolean;
  choose: () => void;
  change: (k: Known) => void;
}) {
  const k = () => props.k;
  const s = () => k().server;
  const users = () => [...new Set(here(k()).map((l) => l.agent))].filter(Boolean);
  const facts = () =>
    [k().told && many(k().told?.tools ?? 0, "tool"), k().calls.n && many(k().calls.n, "call")]
      .filter(Boolean)
      .join(", ");
  return (
    <Thing
      name={s().name}
      kind={WAY[s().type]}
      sign={<Sign k={k()} />}
      says={
        <>
          <span class={`mcp-word ${lookOf(k())}`}>{doing(k())}</span>
          <Show when={facts()}>, {facts()}</Show>
          <span class="mono mcp-where">{whereOf(s())}</span>
        </>
      }
      hint={whereOf(s())}
      dim={!!s().off}
      chosen={props.chosen}
      open={props.choose}
      remove={k().settings ? undefined : () => void remove(k())}
      menu={(x, y, by) =>
        openContextMenu(x, y, menuOf(k(), props.change), by ? { back: by } : undefined)
      }
    >
      <span class="mcp-users">
        <For each={users()}>{(a) => <AgentMark agent={a} size={13} />}</For>
      </span>
      <Show when={k().is === "sign_in" && !k().signing}>
        <button type="button" class="btn sm" onClick={() => void signIn(s().name)}>
          Sign in
        </button>
      </Show>
      <Show when={k().settings}>
        <span title="It comes with the settings">
          <Icon name="lock" size={12} />
        </span>
      </Show>
      <OnOff
        label={`${s().name} for agents`}
        on={!s().off && !k().refused}
        off={k().settings || !!k().refused}
        set={(on) => void quietly("mcp.set", { name: s().name, off: !on })}
      />
    </Thing>
  );
}

/** One that an agent has in its own settings; it can be taken for all. */
function Theirs(props: { f: Found; done: (name: string) => void }) {
  const f = () => props.f;
  const no = () => f().why ?? f().refused ?? "";
  const [asked, setAsked] = createSignal(false);
  const take = async () => {
    setAsked(false);
    const root = folderHere();
    try {
      const r = await call<{ server: { name: string } }>("mcp.take", {
        file: f().file,
        name: f().name,
        project: f().project,
        roots: root ? [root] : [],
      });
      await refresh();
      props.done(r.server.name);
      void connect(r.server.name);
    } catch (e) {
      notify({ kind: "error", text: saidOf(e) });
    }
  };
  const kept = () => [...(f().server?.env ?? []), ...(f().server?.headers ?? [])];
  return (
    <>
      <Thing
        name={f().name}
        kind={f().server?.type ? WAY[f().server?.type as Known["server"]["type"]] : undefined}
        sign={<Icon name="plug" size={13} />}
        says={no() || <span class="mono">{whereOf(f().server ?? {})}</span>}
        hint={[whereOf(f().server ?? {}), no()].filter(Boolean).join("\n")}
        dim={!!no()}
      >
        <span class="meta truncate mcp-of" title={f().file}>
          {tidy(f().project ?? f().file)}
        </span>
        <button
          type="button"
          class="btn sm"
          disabled={!!no()}
          title={no() || "Use it for all agents"}
          aria-label={`Add ${f().name}`}
          aria-expanded={asked()}
          onClick={() => setAsked(!asked())}
        >
          Add…
        </button>
      </Thing>
      <Show when={asked()}>
        {/* All of it is shown: nobody can agree to a command that is cut. */}
        <fieldset class="mcp-ask" aria-label={`Use ${f().name} for all agents?`}>
          <p>
            {f().server?.url ? "It is reached at" : "It runs on this computer, with your rights"}
          </p>
          <pre class="mcp-log selectable">{whereOf(f().server ?? {})}</pre>
          <Show when={kept().length}>
            <p>It is given {kept().join(", ")}. The values go to your keychain.</p>
          </Show>
          <p class="meta">The file it is written in stays as it is.</p>
          <div class="mcp-links">
            <button type="button" class="btn primary sm" onClick={() => void take()}>
              Use it
            </button>
            <button type="button" class="btn ghost sm" onClick={() => setAsked(false)}>
              Cancel
            </button>
          </div>
        </fieldset>
      </Show>
    </>
  );
}

interface Tool {
  name: string;
  title: string | null;
  about: string | null;
  off: boolean;
  reads: boolean;
  destroys: boolean;
}
type Tab = "tools" | "calls" | "log";

function Detail(props: { k: Known; width: number; change: (k: Known) => void }) {
  // The latest of it: the list may have lost it a moment ago.
  const k = createMemo<Known>(
    (was) => servers()?.find((x) => x.server.name === was.server.name) ?? was,
    props.k,
  );
  const name = () => k().server.name;
  const [tab, setTab] = createSignal<Tab>("tools");
  const [tools, setTools] = createSignal<{ tools: Tool[]; prompts: Tool[]; resources: Tool[] }>();
  const [calls, setCalls] = createSignal<Called[]>([]);
  const [log, setLog] = createSignal<string[]>([]);
  // Asked again when something was told, called or printed.
  createEffect(
    on([tab, () => k().told, () => k().calls.last, () => k().is], ([t]) => {
      const quiet = () => undefined;
      if (t === "tools" && k().told)
        call<ReturnType<typeof tools>>("mcp.tools", { name: name() }).then(setTools, quiet);
      if (t === "calls")
        call<{ calls: Called[] }>("mcp.history", { server: name(), limit: 200 }).then(
          (r) => setCalls(r.calls),
          quiet,
        );
      if (t === "log")
        call<{ lines: string[] }>("mcp.log", { name: name() }).then((r) => setLog(r.lines), quiet);
    }),
  );
  const TABS = (): [Tab, string][] => [
    ["tools", "Tools"],
    ["calls", "History"],
    ...(k().server.type === "stdio" ? [["log", "Output"] as [Tab, string]] : []),
  ];
  const without = (tool: string, on: boolean) => {
    const now = (k().server.without ?? []).filter((x) => x !== tool);
    return quietly("mcp.set", { name: name(), without: on ? now : [...now, tool] }).then(() =>
      call<ReturnType<typeof tools>>("mcp.tools", { name: name() }).then(setTools),
    );
  };
  return (
    <aside
      class="activity-detail mcp-detail"
      style={{ "--wide": `${props.width}px` }}
      aria-label={name()}
    >
      <div class="activity-detail-head">
        <span class="strong truncate grow">
          {name()}
          <Show when={k().told?.title && k().told?.title !== name()}>
            <span class="meta"> {k().told?.title}</span>
          </Show>
        </span>
        <Show when={k().signing}>
          <button
            type="button"
            class="btn sm"
            onClick={() => void quietly("mcp.sign_in.stop", { name: name() })}
          >
            Give up signing in
          </button>
        </Show>
        <Show when={k().is === "sign_in" && !k().signing}>
          <button type="button" class="btn primary sm" onClick={() => void signIn(name())}>
            Sign in
          </button>
        </Show>
        <Show when={k().is !== "on" && k().is !== "sign_in" && !k().refused}>
          <button
            type="button"
            class="btn sm"
            disabled={k().is === "starting"}
            onClick={() => void connect(name())}
          >
            {k().is === "failed" ? "Try again" : "Connect"}
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          aria-label="More"
          title="More"
          aria-haspopup="menu"
          onClick={(e) => {
            const b = e.currentTarget.getBoundingClientRect();
            openContextMenu(b.right, b.bottom, menuOf(k(), props.change));
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </div>
      <p class="meta">
        {[
          k().refused ? `Not used: ${k().refused}` : doing(k()),
          k().runs[0]?.pid
            ? `process ${k()
                .runs.map((r) => r.pid)
                .join(", ")}`
            : "",
          k().told?.version ? `MCP ${k().told?.version}` : "",
          k().signed_in ? "signed in" : "",
        ]
          .filter(Boolean)
          .join(", ")}
      </p>
      <Show when={k().why}>
        <pre class="mcp-why s-danger selectable">{k().why}</pre>
      </Show>
      <Show when={here(k()).length}>
        <div class="mcp-links">
          <For each={here(k())}>
            {(l) => (
              <button
                type="button"
                class="btn ghost sm"
                disabled={!l.chat || !session(l.chat)}
                title="Show the session"
                onClick={() => l.chat && openSession(l.chat)}
              >
                <AgentMark agent={l.agent} size={13} />
                <span class="truncate">
                  {(() => {
                    const s = l.chat ? session(l.chat) : undefined;
                    return s ? titleOf(s) : nameOf(l.agent);
                  })()}
                </span>
              </button>
            )}
          </For>
        </div>
      </Show>
      <div class="segmented mcp-tabs">
        <For each={TABS()}>
          {([id, label]) => (
            <button
              type="button"
              class="btn sm"
              classList={{ on: tab() === id }}
              aria-pressed={tab() === id}
              onClick={() => setTab(id)}
            >
              {label}
            </button>
          )}
        </For>
      </div>
      <Show when={tab() === "tools"}>
        <Show
          when={k().told && tools()}
          fallback={<p class="meta">What it offers is known once it was connected.</p>}
        >
          {(t) => (
            <>
              <For each={t().tools}>
                {(x) => (
                  <div class="mcp-tool" classList={{ dim: x.off }}>
                    <div class="grow">
                      <div>
                        <span class="mono">{x.name}</span>
                        <Show when={x.reads || x.destroys}>
                          <span class="meta" title="It says so itself; nobody checks it.">
                            {" "}
                            {x.reads ? "only reads" : "can delete"}
                          </span>
                        </Show>
                      </div>
                      <p class="meta mcp-about" title={x.about ?? ""}>
                        {x.about ?? x.title}
                      </p>
                    </div>
                    <OnOff
                      label={`${x.name} for agents`}
                      on={!x.off}
                      off={k().settings}
                      set={(on) => void without(x.name, on).catch(() => undefined)}
                    />
                  </div>
                )}
              </For>
              <For each={[...t().prompts, ...t().resources]}>
                {(x) => (
                  <div class="mcp-tool">
                    <div class="grow">
                      <span class="mono">{x.name}</span>
                      <p class="meta mcp-about">{x.about ?? x.title}</p>
                    </div>
                  </div>
                )}
              </For>
            </>
          )}
        </Show>
      </Show>
      <Show when={tab() === "calls"}>
        <Show when={calls().length} fallback={<p class="meta">No agent has used it yet.</p>}>
          <ul class="mcp-calls" aria-label="What it was used for">
            <For each={calls()}>
              {(c) => (
                <li>
                  <span class="meta num">{when(c.at)}</span>
                  <AgentMark agent={c.agent} size={13} />
                  <span class="mono truncate grow">{c.what}</span>
                  <span class="meta num">{took(c.ms)}</span>
                  <button
                    type="button"
                    class="icon-btn"
                    aria-label="Show the session"
                    title={c.chat && session(c.chat) ? "Show the session" : "The session is gone"}
                    disabled={!c.chat || !session(c.chat)}
                    onClick={() => c.chat && openSession(c.chat)}
                  >
                    <Icon name="link" size={12} />
                  </button>
                  <Show when={c.failed}>
                    <p class="s-danger selectable">{c.why || "It failed"}</p>
                  </Show>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </Show>
      <Show when={tab() === "log"}>
        <pre class="mcp-log selectable">{log().join("\n") || "It has printed nothing."}</pre>
      </Show>
    </aside>
  );
}
