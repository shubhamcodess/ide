/** The form of an MCP server: a line that is pasted fills it, or it is filled by hand. */
import { createSignal, For, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { accounts, folderHere, loadAccounts } from "../core/agents";
import {
  connect,
  type Form,
  formOf,
  given,
  type Kind,
  type Known,
  lacks,
  refresh,
  saidOf,
  WAY,
} from "../core/mcp";
import { call } from "../core/rpc";
import { Check, Row } from "../kit/FormRow";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { AgentMark } from "./agentMark";

const KINDS: [Kind, string][] = [
  ["stdio", "A program"],
  ["http", "HTTP"],
  ["sse", "SSE, the older way"],
];

/** Names with values that are secret: one that is kept is not shown. */
function Pairs(props: {
  what: string;
  name: string;
  list: [string, string | null][];
  set: (list: [string, string | null][]) => void;
}) {
  const put = (i: number, p: [string, string | null]) =>
    props.set(props.list.map((x, n) => (n === i ? p : x)));
  return (
    <div class="mcp-pairs">
      <For each={props.list.map((_, i) => i)}>
        {(i) => (
          <div class="mcp-pair">
            <input
              class="input mono"
              aria-label={`Name of ${props.what} ${i + 1}`}
              placeholder={props.name}
              spellcheck={false}
              value={props.list[i]?.[0] ?? ""}
              onChange={(e) => put(i, [e.currentTarget.value, props.list[i]?.[1] ?? null])}
            />
            <input
              class="input mono grow"
              type="password"
              autocomplete="off"
              aria-label={`Value of ${props.list[i]?.[0] || `${props.what} ${i + 1}`}`}
              placeholder={props.list[i]?.[1] === null ? "Kept in your keychain" : "Value"}
              value={props.list[i]?.[1] ?? ""}
              onChange={(e) => put(i, [props.list[i]?.[0] ?? "", e.currentTarget.value])}
            />
            <button
              type="button"
              class="icon-btn"
              aria-label={`Remove ${props.list[i]?.[0] || props.what}`}
              title="Remove"
              onClick={() => props.set(props.list.filter((_, n) => n !== i))}
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        )}
      </For>
      <button
        type="button"
        class="btn ghost sm"
        onClick={() => props.set([...props.list, ["", ""]])}
      >
        Add {props.what}
      </button>
    </div>
  );
}

export function McpForm(props: { of?: Known; done: (name?: string) => void }) {
  const old = props.of?.server;
  const [f, set] = createStore<Form>(formOf(old));
  const [text, setText] = createSignal("");
  const [said, setSaid] = createSignal("");
  const [failed, setFailed] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  /** More servers of one text; they are gone through one by one. */
  const [rest, setRest] = createSignal<Parameters<typeof formOf>[0][]>([]);
  const [more, setMore] = createSignal(!!(old?.client_id || old?.seconds || old?.scopes));
  void loadAccounts().catch(() => undefined);
  const web = () => f.type !== "stdio";
  const read = async (t: string) => {
    setText(t);
    setSaid("");
    if (!t.trim()) return;
    try {
      const r = await call<{ servers: Parameters<typeof formOf>[0][] }>("mcp.read", { text: t });
      if (t !== text()) return;
      const [first, ...others] = r.servers;
      set({ ...formOf(first), agents: f.agents, projects: f.projects });
      setMore(!!first?.client_id);
      setRest(others);
      setSaid(
        others.length
          ? `${r.servers.length} servers are in it: this is the first, the others come after it.`
          : "Read. Look it over below, then add it.",
      );
    } catch (e) {
      if (t === text()) setSaid(saidOf(e));
    }
  };
  const save = async () => {
    if (lacks(f)) return;
    setBusy(true);
    setFailed("");
    try {
      const r = await call<{ server: { name: string } }>("mcp.save", {
        server: given(f, old),
        was: old?.name,
      });
      await refresh();
      void connect(r.server.name);
      const [next, ...others] = rest();
      if (next) {
        set({ ...formOf(next), agents: f.agents, projects: f.projects });
        setRest(others);
        setSaid(`${r.server.name} is added. The next one is ${next.name}.`);
      } else props.done(r.server.name);
    } catch (e) {
      setFailed(saidOf(e));
    }
    setBusy(false);
  };
  const here = () => folderHere();
  const place = () => (f.projects.length ? "some" : "all");
  return (
    <form
      class="run-form kafka-form mcp-form"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented) return;
        e.stopPropagation();
        props.done();
      }}
    >
      <div class="scroll org-form">
        <h3>{old ? old.name : "New MCP server"}</h3>
        <Show when={!old}>
          <Row label="Paste it" hint={said() || "Nothing you paste is run before you add it."}>
            <textarea
              class="input mono"
              aria-label="Paste a command, JSON or an address"
              rows={2}
              placeholder={
                "claude mcp add --transport http name https://…\nor npx -y a-server, JSON of a settings file, or only an address"
              }
              spellcheck={false}
              value={text()}
              onInput={(e) => void read(e.currentTarget.value)}
              ref={(el) => queueMicrotask(() => el.focus())}
            />
          </Row>
        </Show>
        <Row label="Name" hint="Agents see its tools under this name.">
          <input
            class="input"
            aria-label="Name"
            spellcheck={false}
            value={f.name}
            ref={(el) => old && queueMicrotask(() => el.focus())}
            onInput={(e) => set("name", e.currentTarget.value)}
          />
        </Row>
        <Row label="Reached by">
          <div class="segmented">
            <For each={KINDS}>
              {([id, label]) => (
                <button
                  type="button"
                  class="btn sm"
                  classList={{ on: f.type === id }}
                  aria-pressed={f.type === id}
                  onClick={() => set("type", id)}
                >
                  {label}
                </button>
              )}
            </For>
          </div>
        </Row>
        <Show
          when={web()}
          fallback={
            <>
              <Row
                label="Command"
                hint="It runs on this computer with your rights, so add only what you trust. ${NAME} takes a variable of your system."
              >
                <input
                  class="input mono"
                  aria-label="Command"
                  placeholder="npx -y some-mcp-server"
                  spellcheck={false}
                  value={f.line}
                  onInput={(e) => set("line", e.currentTarget.value)}
                />
              </Row>
              <Row label="Variables">
                <Pairs what="a variable" name="API_KEY" list={f.env} set={(l) => set("env", l)} />
              </Row>
            </>
          }
        >
          <Row
            label="Address"
            hint="If it wants a sign-in, you are asked in your browser afterwards."
          >
            <input
              class="input mono"
              aria-label="Address"
              placeholder="https://mcp.example.com/mcp"
              spellcheck={false}
              value={f.url}
              onInput={(e) => set("url", e.currentTarget.value)}
            />
          </Row>
          <Row label="Headers">
            <Pairs
              what="a header"
              name="Authorization"
              list={f.headers}
              set={(l) => set("headers", l)}
            />
          </Row>
        </Show>
        <Row label="For">
          <div class="mcp-for">
            <Select
              label="In which projects"
              value={place()}
              options={[
                { value: "all", label: "Every project" },
                {
                  value: "some",
                  label: f.projects.length
                    ? f.projects.map((p) => p.split(/[\\/]/).pop()).join(", ")
                    : `Only ${here().split(/[\\/]/).pop() || "this project"}`,
                },
              ]}
              onChange={(v) =>
                set(
                  "projects",
                  v === "all" || !here() ? [] : f.projects.length ? f.projects : [here()],
                )
              }
            />
            <For each={accounts() ?? []}>
              {(a) => (
                <label class="run-check">
                  <input
                    type="checkbox"
                    checked={!f.agents.length || f.agents.includes(a.id)}
                    onChange={(e) => {
                      const all = (accounts() ?? []).map((x) => x.id);
                      const now = (f.agents.length ? f.agents : all).filter((x) => x !== a.id);
                      const next = e.currentTarget.checked ? [...now, a.id] : now;
                      // None would mean all again: the last one stays.
                      if (!next.length) e.currentTarget.checked = true;
                      else set("agents", next.length === all.length ? [] : next);
                    }}
                  />
                  <AgentMark agent={a.id} size={13} />
                  <span>{a.name}</span>
                </label>
              )}
            </For>
          </div>
        </Row>
        <Show when={!web()}>
          <Check
            label="A process of its own for each session"
            hint="For a server that remembers, such as one that drives a browser. Otherwise all sessions share one."
            on={f.each}
            set={(on) => set("each", on)}
          />
        </Show>
        <Show
          when={more()}
          fallback={
            <Row label="">
              <button type="button" class="btn ghost sm" onClick={() => setMore(true)}>
                More settings
              </button>
            </Row>
          }
        >
          <Show
            when={web()}
            fallback={
              <Row label="Folder" hint="Where it is started; your home folder when empty.">
                <input
                  class="input mono"
                  aria-label="Folder"
                  spellcheck={false}
                  value={f.cwd}
                  onInput={(e) => set("cwd", e.currentTarget.value)}
                />
              </Row>
            }
          >
            <Row label="Client id" hint="Only for a server whose owner gave you one.">
              <input
                class="input mono"
                aria-label="Client id"
                spellcheck={false}
                value={f.client_id}
                onInput={(e) => set("client_id", e.currentTarget.value)}
              />
            </Row>
            <Show when={f.client_id.trim()}>
              <Row label="Client secret">
                <input
                  class="input mono"
                  type="password"
                  autocomplete="off"
                  aria-label="Client secret"
                  placeholder={old?.client_id ? "Kept, if there is one" : ""}
                  value={f.client_secret}
                  onInput={(e) => set("client_secret", e.currentTarget.value)}
                />
              </Row>
              <Row label="Port of the answer" hint="When the owner allowed one port only.">
                <input
                  class="input num"
                  aria-label="Port of the answer"
                  inputmode="numeric"
                  value={f.port}
                  onInput={(e) => set("port", e.currentTarget.value)}
                />
              </Row>
            </Show>
            <Row label="Scopes" hint="What it asks for when empty.">
              <input
                class="input mono"
                aria-label="Scopes"
                spellcheck={false}
                value={f.scopes}
                onInput={(e) => set("scopes", e.currentTarget.value)}
              />
            </Row>
          </Show>
          <Row label="Longest call" hint="In seconds; that of the settings when empty.">
            <input
              class="input num"
              aria-label="Longest call"
              inputmode="numeric"
              value={f.seconds}
              onInput={(e) => set("seconds", e.currentTarget.value)}
            />
          </Row>
        </Show>
      </div>
      <Show when={failed()}>
        <p class="s-danger selectable mcp-said" role="alert">
          {failed()}
        </p>
      </Show>
      <footer class="run-form-end">
        <button type="submit" class="btn primary" disabled={busy() || !!lacks(f)} title={lacks(f)}>
          {busy()
            ? "Saving…"
            : old
              ? "Save"
              : `Add${f.type ? ` this ${WAY[f.type] === "Program" ? "program" : "server"}` : ""}`}
        </button>
        <button type="button" class="btn ghost" onClick={() => props.done()}>
          Cancel
        </button>
      </footer>
    </form>
  );
}
