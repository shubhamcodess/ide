/** The form of an MCP server: a line that is pasted fills it, or it is filled by hand. */
import { createSignal, For, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { Portal } from "solid-js/web";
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
  sayTried,
  servers,
  type Tried,
  tryOut,
  WAY,
} from "../core/mcp";
import { call } from "../core/rpc";
import { Check, Row } from "../kit/FormRow";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { AgentMark } from "./agentMark";

type Read = NonNullable<Parameters<typeof formOf>[0]>;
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

type ForWhom = Pick<Form, "agents" | "projects">;
/** In which projects, and for which agents. */
function Whom(props: { at: ForWhom; set: (w: Partial<ForWhom>) => void }) {
  const here = () => folderHere();
  return (
    <div class="mcp-for">
      <Select
        label="In which projects"
        value={props.at.projects.length ? "some" : "all"}
        options={[
          { value: "all", label: "Every project" },
          {
            value: "some",
            label: props.at.projects.length
              ? props.at.projects.map((p) => p.split(/[\\/]/).pop()).join(", ")
              : `Only ${here().split(/[\\/]/).pop() || "this project"}`,
          },
        ]}
        onChange={(v) =>
          props.set({
            projects:
              v === "all" || !here() ? [] : props.at.projects.length ? props.at.projects : [here()],
          })
        }
      />
      <For each={accounts() ?? []}>
        {(a) => (
          <label class="run-check">
            <input
              type="checkbox"
              checked={!props.at.agents.length || props.at.agents.includes(a.id)}
              onChange={(e) => {
                const all = (accounts() ?? []).map((x) => x.id);
                const now = (props.at.agents.length ? props.at.agents : all).filter(
                  (x) => x !== a.id,
                );
                const next = e.currentTarget.checked ? [...now, a.id] : now;
                // None would mean all again: the last one stays.
                if (!next.length) e.currentTarget.checked = true;
                else props.set({ agents: next.length === all.length ? [] : next });
              }}
            />
            <AgentMark agent={a.id} size={13} />
            <span>{a.name}</span>
          </label>
        )}
      </For>
    </div>
  );
}

/** What came of a test, in words. */
function Outcome(props: { of: Tried }) {
  return (
    <div
      class={`mcp-said mcp-tried ${props.of.is}`}
      role={props.of.is === "failed" ? "alert" : "status"}
    >
      <p class="selectable">{sayTried(props.of)}</p>
      <Show when={props.of.names?.length}>
        <p class="meta mono selectable">{props.of.names?.join(", ")}</p>
      </Show>
    </div>
  );
}

interface One {
  f: Form;
  take: boolean;
  busy: boolean;
  added: boolean;
  said?: Tried;
}
/** Several servers of one text: looked over, tried and added together. */
function Several(props: {
  list: Read[];
  at: ForWhom;
  foot: HTMLElement;
  done: (name?: string) => void;
}) {
  const [rows, setRows] = createStore<One[]>(
    props.list.map((r) => ({ f: formOf(r), take: true, busy: false, added: false })),
  );
  const [busy, setBusy] = createSignal(false);
  const wrong = (r: One) => {
    if (r.added) return "";
    const same = (n: string) => n.trim().toLowerCase() === r.f.name.trim().toLowerCase();
    if (servers()?.some((k) => same(k.server.name)))
      return "There is one with this name already. Give it another name to add it.";
    if (rows.some((x) => x !== r && x.take && r.take && same(x.f.name)))
      return "Two of these have this name.";
    return lacks(r.f);
  };
  const ready = () => rows.filter((r) => r.take && !r.added && !wrong(r));
  const stuck = () => rows.some((r) => r.take && !r.added && wrong(r));
  const of = (r: One): Form => ({ ...r.f, agents: props.at.agents, projects: props.at.projects });
  const at = (r: One) => rows.indexOf(r);
  const test = (r: One) => {
    const i = at(r);
    setRows(i, { busy: true, said: undefined });
    return tryOut(of(r)).then((said) => setRows(i, { busy: false, said }));
  };
  const add = async () => {
    setBusy(true);
    let first = "";
    for (const r of [...ready()]) {
      const i = at(r);
      setRows(i, { busy: true, said: undefined });
      try {
        const { server } = await call<{ server: { name: string } }>("mcp.save", {
          server: given(of(r)),
        });
        setRows(i, { busy: false, added: true });
        first ||= server.name;
        void connect(server.name);
      } catch (e) {
        setRows(i, { busy: false, said: { is: "failed", why: saidOf(e) } });
      }
    }
    await refresh();
    setBusy(false);
    // What could not be added stays, with the reason.
    if (!rows.some((r) => r.take && !r.added)) props.done(first);
  };
  return (
    <>
      <ul class="mcp-many" aria-label="Servers of this text">
        <For each={rows}>
          {(r, i) => (
            <li>
              <div class="mcp-one">
                <input
                  type="checkbox"
                  aria-label={`Add ${r.f.name}`}
                  checked={r.take}
                  disabled={r.added || busy()}
                  onChange={(e) => setRows(i(), "take", e.currentTarget.checked)}
                />
                <input
                  class="input"
                  aria-label={`Name of server ${i() + 1}`}
                  spellcheck={false}
                  disabled={r.added || busy()}
                  value={r.f.name}
                  onInput={(e) => setRows(i(), "f", "name", e.currentTarget.value)}
                />
                <span class="meta grow">{WAY[r.f.type]}</span>
                <Show when={!r.added} fallback={<span class="meta">Added</span>}>
                  <button
                    type="button"
                    class="btn sm"
                    disabled={r.busy || busy() || !!wrong(r)}
                    onClick={() => void test(r)}
                  >
                    {r.busy && !busy() ? "Testing…" : "Test"}
                  </button>
                </Show>
              </div>
              {/* All of it is shown: nobody can agree to a command that is cut. */}
              <p class="mcp-log selectable">{r.f.url || r.f.line}</p>
              <Show when={[...r.f.env, ...r.f.headers].length}>
                <p class="meta">
                  Is given {[...r.f.env, ...r.f.headers].map(([k]) => k).join(", ")}. The values go
                  to your keychain.
                </p>
              </Show>
              <Show when={r.take && wrong(r)}>
                <p class="s-warn">{wrong(r)}</p>
              </Show>
              <Show when={r.said} keyed>
                {(t) => <Outcome of={t} />}
              </Show>
            </li>
          )}
        </For>
      </ul>
      <Portal mount={props.foot}>
        <button
          type="button"
          class="btn primary"
          disabled={busy() || !ready().length || stuck()}
          title={stuck() ? "Some of the names have to be changed first" : undefined}
          onClick={() => void add()}
        >
          {busy()
            ? "Adding…"
            : `Add ${ready().length} ${ready().length === 1 ? "server" : "servers"}`}
        </button>
        <button
          type="button"
          class="btn"
          disabled={busy() || !ready().length || rows.some((r) => r.busy)}
          onClick={() => void Promise.all(ready().map(test))}
        >
          Test all
        </button>
      </Portal>
    </>
  );
}

export function McpForm(props: { of?: Known; done: (name?: string) => void }) {
  const old = props.of?.server;
  const [f, set] = createStore<Form>(formOf(old));
  const [text, setText] = createSignal("");
  const [said, setSaid] = createSignal("");
  const [failed, setFailed] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  /** The servers of a text that has more than one. */
  const [many, setMany] = createSignal<Read[]>();
  const [foot, setFoot] = createSignal<HTMLElement>();
  const [testing, setTesting] = createSignal(false);
  /** What came of the last test, and of which form: another one says nothing about this. */
  const [tried, setTried] = createSignal<{ of: string; said: Tried }>();
  const mark = () => JSON.stringify(given(f, old));
  const test = async () => {
    const of = mark();
    setTesting(true);
    setFailed("");
    setTried(undefined);
    const said = await tryOut(f, old);
    setTried({ of, said });
    setTesting(false);
  };
  const [more, setMore] = createSignal(!!(old?.client_id || old?.seconds || old?.scopes));
  void loadAccounts().catch(() => undefined);
  const web = () => f.type !== "stdio";
  const read = async (t: string) => {
    setText(t);
    setSaid("");
    if (!t.trim()) return void setMany(undefined);
    try {
      const r = await call<{ servers: Read[] }>("mcp.read", { text: t });
      if (t !== text()) return;
      const [first] = r.servers;
      if (r.servers.length > 1) {
        setMany(r.servers);
        setSaid(`${r.servers.length} servers are in it. Take out what you do not want.`);
        return;
      }
      setMany(undefined);
      set({ ...formOf(first), agents: f.agents, projects: f.projects });
      setMore(!!first?.client_id);
      setSaid("Read. Look it over below, then test or add it.");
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
      props.done(r.server.name);
    } catch (e) {
      setFailed(saidOf(e));
    }
    setBusy(false);
  };
  return (
    <form
      class="run-form kafka-form mcp-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (!many()) void save();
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
          <Row
            label="Paste it"
            hint={said() || "Nothing you paste is run before you test or add it."}
          >
            <textarea
              class="input mono"
              aria-label="Paste a command, JSON or an address"
              rows={2}
              placeholder={
                "claude mcp add --transport http name https://…\nor npx -y a-server, JSON with one or more servers, or only an address"
              }
              spellcheck={false}
              value={text()}
              onInput={(e) => void read(e.currentTarget.value)}
              ref={(el) => queueMicrotask(() => el.focus())}
            />
          </Row>
        </Show>
        <Show
          when={!many()}
          fallback={
            <>
              <Row label="For">
                <Whom at={f} set={(w) => set(w)} />
              </Row>
              <Show when={foot()} keyed>
                {(el) => (
                  <Show when={many()} keyed>
                    {(list) => <Several list={list} at={f} foot={el} done={props.done} />}
                  </Show>
                )}
              </Show>
            </>
          }
        >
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
            <Whom at={f} set={(w) => set(w)} />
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
        </Show>
      </div>
      <Show when={failed()}>
        <p class="s-danger selectable mcp-said" role="alert">
          {failed()}
        </p>
      </Show>
      <Show when={!many() && tried()?.of === mark() && tried()?.said} keyed>
        {(t) => <Outcome of={t} />}
      </Show>
      <footer class="run-form-end">
        <span class="mcp-foot" ref={setFoot} />
        <Show when={!many()}>
          <button
            type="submit"
            class="btn primary"
            disabled={busy() || !!lacks(f)}
            title={lacks(f)}
          >
            {busy()
              ? "Saving…"
              : old
                ? "Save"
                : `Add${f.type ? ` this ${WAY[f.type] === "Program" ? "program" : "server"}` : ""}`}
          </button>
          <button
            type="button"
            class="btn"
            disabled={busy() || testing() || !!lacks(f)}
            title={lacks(f) || "Connects once, without adding it"}
            onClick={() => void test()}
          >
            {testing() ? "Testing…" : "Test"}
          </button>
        </Show>
        <button type="button" class="btn ghost" onClick={() => props.done()}>
          Cancel
        </button>
      </footer>
    </form>
  );
}
