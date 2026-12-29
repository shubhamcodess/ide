/** Connections to clusters: a kubeconfig kept under a name, got from a file, a command or a text. */

import { createEffect, createMemo, createSignal, For, Match, on, Show, Switch } from "solid-js";
import { createStore } from "solid-js/store";
import { askConfirm } from "../core/confirm";
import { COLOURS } from "../core/kafkaForm";
import {
  type Connection,
  choose,
  connections,
  current,
  namespaceOf,
  openKube,
  openShell,
  refreshConnections,
  said,
  setTab,
} from "../core/kube";
import { nameFor, plainly, soundsLive } from "../core/kubeText";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, pickFile } from "../core/os";
import { call } from "../core/rpc";
import { has } from "../core/wild";
import { copyText } from "../editor/fileActions";
import { Check, Row } from "../kit/FormRow";
import { Icon } from "../kit/icons";
import { Combo, Select } from "../kit/Select";

const LIVE_COLOUR = "#d93025";
/** A sign-in in the browser takes its time. */
const FETCH_MS = 310_000;

/** The colour somebody gave a connection; it is never the only sign. */
export const Mark = (p: { c: { color?: string } }) => (
  <span class="kafka-mark" style={p.c.color ? { background: p.c.color } : {}} />
);

const [editing, setEditing] = createSignal<{ of?: Connection } | null>(null);
export function addConnection() {
  setEditing({});
  openKube("connections");
}
export function editConnection(of: Connection) {
  setEditing({ of });
  openKube("connections");
}

interface Tested {
  version: string | null;
  sees_pods: boolean;
  elapsed_ms: number;
}
const sayTested = (t: Tested) =>
  `It answers: ${t.version ?? "an unknown version"}, ${t.elapsed_ms} ms.${
    t.sees_pods ? "" : " But you may not see pods in this namespace."
  }`;
async function test(c: Connection) {
  try {
    const t = await call<Tested>("kube.test", { connection: c.name }, 90_000);
    notify({ kind: t.sees_pods ? "success" : "info", text: `${c.name}: ${sayTested(t)}` });
  } catch (e) {
    notify({ kind: "error", text: `${c.name}: ${said(e)}` });
  }
}
async function again(c: Connection) {
  notify({ kind: "info", text: `Fetching the kubeconfig of ${c.name}…` });
  try {
    await call("kube.again", { connection: c.name }, FETCH_MS);
    await refreshConnections();
    notify({ kind: "success", text: `${c.name} has a new kubeconfig.` });
  } catch (e) {
    notify({ kind: "error", text: said(e) });
  }
}
async function remove(c: Connection) {
  const yes = await askConfirm({
    title: `Remove ${c.name} from the list?`,
    body: c.kept
      ? "The kubeconfig kept for it is deleted. Nothing changes on the cluster itself."
      : "Your own kubeconfig stays as it is. Nothing changes on the cluster itself.",
    action: "Remove",
  });
  if (!yes) return;
  try {
    await call("kube.remove", { connection: c.name });
    await refreshConnections();
  } catch (e) {
    notify({ kind: "error", text: said(e) });
  }
}
export const connectionMenu = (c: Connection): MenuEntry[] => [
  { label: "Test the connection", run: () => void test(c) },
  ...(c.command && c.kept
    ? [{ label: "Fetch its kubeconfig again", meta: c.command, run: () => void again(c) }]
    : []),
  { label: "Terminal with kubectl", run: () => void openShell(c) },
  { label: "Copy the address", run: () => void copyText(c.server ?? "", "Address copied") },
  "-",
  { label: "Settings of the connection…", run: () => editConnection(c) },
  { label: "Add a connection…", run: () => addConnection() },
  "-",
  { label: "Remove from the list…", danger: true, run: () => void remove(c) },
];

const SIGN_IN: Record<string, string> = {
  certificate: "certificate",
  token: "token",
  password: "password",
  command: "signs in with",
};
/** How one signs in; a program that is run on this computer is named. */
const saySignIn = (x: { sign_in?: string; runs?: string; command?: string }) =>
  x.sign_in === "command"
    ? `signs in with ${(x.runs ?? x.command ?? "").split(" ")[0]?.split(/[\\/]/).pop() ?? "a program"}`
    : (SIGN_IN[x.sign_in ?? ""] ?? "");

export function Connections() {
  const open = (c: Connection) => {
    choose(c.name);
    setTab("work");
  };
  const List = () => (
    <div class="scroll kafka-list">
      <div role="listbox" aria-label="Connections">
        <For each={connections()}>
          {(c) => (
            <div
              role="option"
              tabIndex={0}
              aria-selected={c.name === current()?.name}
              class="row box-row"
              classList={{ on: c.name === current()?.name }}
              onClick={() => open(c)}
              onKeyDown={(e) => {
                if (e.target !== e.currentTarget) return;
                if (e.key === "Enter") open(c);
                else if (e.key === "Delete" || e.key === "Backspace") void remove(c);
                else if (e.key === "ArrowDown" || e.key === "ArrowUp")
                  (
                    (e.key === "ArrowDown"
                      ? e.currentTarget.nextElementSibling
                      : e.currentTarget.previousElementSibling) as HTMLElement | null
                  )?.focus();
                else return;
                e.preventDefault();
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                openContextMenu(e.clientX, e.clientY, connectionMenu(c));
              }}
            >
              <Mark c={c} />
              <span class="truncate kafka-name">{c.name}</span>
              <span class="kafka-word" classList={{ strong: c.production }}>
                {c.production ? "Production" : ""}
              </span>
              <span class="meta truncate kafka-wide">
                {namespaceOf(c) === "*" ? "all namespaces" : namespaceOf(c)}
              </span>
              <span class="meta mono truncate grow" title={`${c.server}\n${c.context}`}>
                {c.missing ? "Its kubeconfig is gone" : c.server}
              </span>
              <span class="meta truncate kafka-wide" title={c.runs}>
                {saySignIn(c)}
              </span>
              <span class="meta truncate kafka-wide" title={c.command || c.files}>
                {c.kept ? (c.command ? "from a command" : "kept here") : "your own file"}
              </span>
              <button
                type="button"
                class="icon-btn"
                title="Settings of the connection"
                aria-label={`Settings of ${c.name}`}
                onClick={(e) => {
                  e.stopPropagation();
                  editConnection(c);
                }}
              >
                <Icon name="settings" size={13} />
              </button>
            </div>
          )}
        </For>
      </div>
      <button type="button" class="row kafka-more" onClick={() => addConnection()}>
        <Icon name="plus" size={13} />
        Add a connection
      </button>
    </div>
  );
  return (
    <Show when={editing() ?? (connections()?.length === 0 ? {} : null)} keyed fallback={<List />}>
      {(e) => (
        <Show when={e.of} fallback={<Add done={() => setEditing(null)} />}>
          {(c) => <Edit of={c()} done={() => setEditing(null)} />}
        </Show>
      )}
    </Show>
  );
}

// --- a new one, or several at once -------------------------------------------------

interface Context {
  name: string;
  cluster: string;
  server: string;
  namespace?: string;
  sign_in: string;
  command?: string;
  insecure: boolean;
  current: boolean;
}
interface Looked {
  contexts: Context[];
  files?: string[];
  path?: string;
  pending?: string;
  secret?: boolean;
}
type Way = "usual" | "command" | "path" | "text";
const WAYS: [Way, string][] = [
  ["usual", "On this computer"],
  ["command", "With a command"],
  ["path", "From a file"],
  ["text", "Paste it"],
];
/** What the clouds document as the way to a kubeconfig; capitals are to be filled in. */
const COMMANDS = [
  ["aws eks update-kubeconfig --region REGION --name CLUSTER", "Amazon EKS"],
  [
    "gcloud container clusters get-credentials CLUSTER --region REGION --project PROJECT",
    "Google GKE",
  ],
  ["az aks get-credentials --resource-group GROUP --name CLUSTER --file -", "Azure AKS"],
  ["oc login --web --server=https://api.example.com:6443", "OpenShift"],
  ["tsh kube login CLUSTER", "Teleport"],
  ["rancher clusters kf CLUSTER", "Rancher"],
  ["doctl kubernetes cluster kubeconfig show CLUSTER", "DigitalOcean"],
  ["kind get kubeconfig --name CLUSTER", "kind, on this computer"],
  ["k3d kubeconfig get CLUSTER", "k3d, on this computer"],
].map(([value, label]) => ({ value: value as string, label: label as string }));

interface Pick {
  on: boolean;
  name: string;
  namespace: string;
  production: boolean;
  tested?: string;
  bad?: boolean;
}

function Add(props: { done: () => void }) {
  const [way, setWay] = createSignal<Way>("usual");
  const [input, setInput] = createStore({ command: "", path: "", text: "" });
  const [found, setFound] = createSignal<Looked | null>(null);
  const [picks, setPicks] = createStore<Record<string, Pick>>({});
  const [busy, setBusy] = createSignal<"" | "look" | "save" | string>("");
  const [failed, setFailed] = createSignal<unknown>(null);
  const [words, setWords] = createSignal("");
  const taken = () => new Set(connections()?.map((c) => c.name));
  const forget = (id = found()?.pending) => {
    if (id) void call("kube.look", { forget: id }).catch(() => undefined);
  };
  const freeName = (want: string) => {
    const used = new Set([...taken(), ...Object.values(picks).map((p) => p.name)]);
    let name = want;
    for (let n = 2; used.has(name); n++) name = `${want} ${n}`;
    return name;
  };
  let turn = 0;
  const look = async () => {
    const mine = ++turn;
    const w = way();
    if (w !== "usual" && !input[w].trim()) return;
    setBusy("look");
    setFailed(null);
    try {
      const r = await call<Looked>(
        "kube.look",
        w === "usual" ? {} : { [w]: w === "text" ? input.text : input[w].trim() },
        FETCH_MS,
      );
      if (mine !== turn) return forget(r.pending);
      forget();
      const only = r.contexts.length === 1;
      setPicks((was) => Object.fromEntries(Object.keys(was).map((k) => [k, undefined])) as never);
      for (const c of r.contexts) {
        const name = freeName(nameFor(c.name));
        setPicks(c.name, {
          // The person's own file is in the list already when it was added before.
          on: only || (w !== "usual" && c.current),
          name,
          namespace: c.namespace ?? "",
          production: soundsLive(c.name, c.cluster, c.server),
        });
      }
      setFound(r);
    } catch (e) {
      if (mine !== turn) return;
      setFound(null);
      setFailed(e);
    } finally {
      if (mine === turn) setBusy("");
    }
  };
  createEffect(
    on(way, (w) => {
      forget();
      turn++;
      setBusy("");
      setFound(null);
      setFailed(null);
      setWords("");
      if (w === "usual") void look();
    }),
  );
  const from = () => {
    const f = found();
    return f?.pending ? { pending: f.pending } : f?.path ? { path: f.path } : { usual: true };
  };
  const listed = createMemo(() => {
    const w = words().trim().toLowerCase();
    return (found()?.contexts ?? []).filter(
      (c) => !w || has(c.name.toLowerCase(), w) || has(c.server.toLowerCase(), w),
    );
  });
  const chosen = () => (found()?.contexts ?? []).filter((c) => picks[c.name]?.on);
  const tryIt = async (c: Context) => {
    const p = picks[c.name];
    if (!p) return;
    setBusy(`test ${c.name}`);
    setPicks(c.name, { tested: "Asking…", bad: false });
    try {
      const t = await call<Tested>(
        "kube.test",
        { context: c.name, namespace: p.namespace.trim(), from: from() },
        90_000,
      );
      setPicks(c.name, { tested: sayTested(t), bad: false });
    } catch (e) {
      const s = plainly(e);
      setPicks(c.name, { tested: [s.text, s.detail].filter(Boolean).join("\n"), bad: true });
    }
    setBusy("");
  };
  const save = async () => {
    setFailed(null);
    setBusy("save");
    let first = "";
    try {
      for (const c of chosen()) {
        const p = picks[c.name] as Pick;
        const name = p.name.trim();
        await call("kube.save", {
          connection: {
            name,
            context: c.name,
            namespace: p.namespace.trim(),
            production: p.production,
            ...(p.production ? { color: LIVE_COLOUR } : {}),
            command: way() === "command" ? input.command.trim() : "",
          },
          from: from(),
        });
        // Saved ones are out of the way if a later one fails.
        setPicks(c.name, "on", false);
        first ||= name;
      }
      forget();
      await refreshConnections();
      choose(first);
      props.done();
      setTab("work");
    } catch (e) {
      setFailed(e);
      await refreshConnections().catch(() => undefined);
    }
    setBusy("");
  };
  const cancel = () => {
    turn++;
    forget();
    props.done();
  };
  return (
    <form
      class="run-form kafka-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (chosen().length) void save();
        else void look();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented) return;
        e.stopPropagation();
        cancel();
      }}
    >
      <div class="scroll org-form kube-add">
        <h3>New connection</h3>
        <Row label="Kubeconfig">
          <div class="segmented">
            <For each={WAYS}>
              {([id, label]) => (
                <button
                  type="button"
                  class="btn sm"
                  classList={{ on: way() === id }}
                  aria-pressed={way() === id}
                  onClick={() => setWay(id)}
                >
                  {label}
                </button>
              )}
            </For>
          </div>
        </Row>
        <Switch>
          <Match when={way() === "command"}>
            <Row
              label="Command"
              hint="It runs in your own shell, with your own sign-in. What it writes stays in a file of its own, so your other kubeconfigs are not changed. It is kept with the connection to fetch the file again."
            >
              <div class="kafka-file">
                <Combo
                  label="Command"
                  value={input.command}
                  place="aws eks update-kubeconfig --region REGION --name CLUSTER"
                  options={() => COMMANDS.map((c) => ({ ...c, meta: c.value.split(" ")[0] }))}
                  onInput={(v) => setInput("command", v)}
                />
                <button
                  type="button"
                  class="btn"
                  disabled={!input.command.trim() || !!busy()}
                  onClick={() => void look()}
                >
                  {busy() === "look" ? "Running…" : "Run"}
                </button>
              </div>
              <Show when={busy() === "look"}>
                <p class="meta">If it opens the browser to sign in, it goes on after that.</p>
              </Show>
            </Row>
          </Match>
          <Match when={way() === "path"}>
            <Row label="File" hint="A copy is kept; the file itself can go afterwards.">
              <div class="kafka-file">
                <input
                  class="input mono grow"
                  aria-label="File"
                  placeholder="/path/to/kubeconfig.yaml"
                  spellcheck={false}
                  value={input.path}
                  onInput={(e) => setInput("path", e.currentTarget.value)}
                />
                <Show when={inShell()}>
                  <button
                    type="button"
                    class="btn"
                    onClick={() =>
                      void pickFile().then((f) => {
                        if (!f) return;
                        setInput("path", f);
                        void look();
                      })
                    }
                  >
                    Choose…
                  </button>
                </Show>
                <button
                  type="button"
                  class="btn"
                  disabled={!input.path.trim() || !!busy()}
                  onClick={() => void look()}
                >
                  Read
                </button>
              </div>
            </Row>
          </Match>
          <Match when={way() === "text"}>
            <Row label="Text" hint="It is kept in a file that only you can read.">
              <textarea
                class="input mono"
                aria-label="Text of the kubeconfig"
                rows={found() ? 2 : 6}
                placeholder="apiVersion: v1&#10;kind: Config&#10;…"
                spellcheck={false}
                value={input.text}
                onInput={(e) => {
                  setInput("text", e.currentTarget.value);
                  void look();
                }}
              />
            </Row>
          </Match>
        </Switch>
        <Show when={found()}>
          {(f) => (
            <>
              <Show when={way() === "usual"}>
                <Row label="">
                  <p class="meta">
                    {f().files?.length
                      ? `Read from ${f().files?.join(", ")}. These files stay yours: they are only read, and what other tools change in them counts here too.`
                      : "There is no kubeconfig in the usual place. Get one with a command, or from a file."}
                  </p>
                </Row>
              </Show>
              <Show when={f().secret}>
                <Row label="">
                  <p class="meta">
                    The command names a password or a token, so it is not kept with the connection.
                  </p>
                </Row>
              </Show>
              <Show when={f().contexts.length}>
                <h3>Clusters in it</h3>
              </Show>
              <Show when={f().contexts.length > 8}>
                <input
                  class="input kube-find"
                  aria-label="Filter the clusters"
                  placeholder="Filter"
                  value={words()}
                  onInput={(e) => setWords(e.currentTarget.value)}
                />
              </Show>
              <For each={listed()}>
                {(c) => (
                  <section class="kube-context" classList={{ on: picks[c.name]?.on }}>
                    <label class="run-check">
                      <input
                        type="checkbox"
                        checked={!!picks[c.name]?.on}
                        onChange={(e) => setPicks(c.name, "on", e.currentTarget.checked)}
                      />
                      <span class="truncate" title={c.name}>
                        {c.name}
                      </span>
                      <span class="meta mono truncate grow">{c.server}</span>
                      <span class="meta kube-how">{saySignIn(c)}</span>
                    </label>
                    <Show when={picks[c.name]?.on && picks[c.name]}>
                      {(p) => (
                        <div class="kube-pick">
                          <input
                            class="input"
                            aria-label={`Name for ${c.name}`}
                            placeholder="Name"
                            value={p().name}
                            onInput={(e) => setPicks(c.name, "name", e.currentTarget.value)}
                          />
                          <input
                            class="input mono"
                            aria-label={`Namespace for ${c.name}`}
                            placeholder="Namespace: default"
                            title="Looked at first; you can go to others at any time. A star means all."
                            spellcheck={false}
                            value={p().namespace}
                            onInput={(e) => setPicks(c.name, "namespace", e.currentTarget.value)}
                          />
                          <label class="run-check">
                            <input
                              type="checkbox"
                              checked={p().production}
                              onChange={(e) =>
                                setPicks(c.name, "production", e.currentTarget.checked)
                              }
                            />
                            <span>Production</span>
                          </label>
                          <button
                            type="button"
                            class="btn sm"
                            disabled={!!busy()}
                            onClick={() => void tryIt(c)}
                          >
                            Test
                          </button>
                          <Show when={c.command}>
                            <p class="meta kube-full">
                              To sign in, this program is run on your computer:{" "}
                              <span class="mono selectable">{c.command}</span>
                            </p>
                          </Show>
                          <Show when={c.insecure}>
                            <p class="meta kube-full">
                              The certificate of this cluster is not checked, so nothing proves that
                              it is the right one.
                            </p>
                          </Show>
                          <Show when={p().tested}>
                            <p
                              class="kube-full selectable kube-own"
                              classList={{ bad: p().bad }}
                              role="status"
                            >
                              {p().tested}
                            </p>
                          </Show>
                        </div>
                      )}
                    </Show>
                  </section>
                )}
              </For>
            </>
          )}
        </Show>
        <Show when={busy() === "look" && way() !== "command"}>
          <p class="meta">Looking…</p>
        </Show>
      </div>
      <Show when={failed()}>
        {(e) => (
          <div class="kafka-said" role="alert">
            <p class="bad selectable">{plainly(e()).text}</p>
            <p class="meta selectable kube-own">{plainly(e()).detail}</p>
          </div>
        )}
      </Show>
      <footer class="run-form-end">
        <button type="submit" class="btn primary" disabled={!!busy() || !chosen().length}>
          {chosen().length > 1 ? `Save ${chosen().length} connections` : "Save"}
        </button>
        <button type="button" class="btn ghost" onClick={cancel}>
          Cancel
        </button>
      </footer>
    </form>
  );
}

function Edit(props: { of: Connection; done: () => void }) {
  const c = props.of;
  const [form, setForm] = createStore({
    name: c.name,
    namespace: c.namespace ?? "",
    production: c.production,
    color: c.color ?? "",
    command: c.command ?? "",
  });
  const [failed, setFailed] = createSignal<unknown>(null);
  const [busy, setBusy] = createSignal(false);
  const save = async () => {
    setBusy(true);
    setFailed(null);
    try {
      await call("kube.save", {
        connection: {
          name: form.name,
          context: c.context,
          namespace: form.namespace,
          production: form.production,
          command: form.command.trim(),
          ...(form.color ? { color: form.color } : {}),
        },
        was: c.name,
      });
      if (current()?.name === c.name) choose(form.name.trim());
      await refreshConnections();
      props.done();
    } catch (e) {
      setFailed(e);
    }
    setBusy(false);
  };
  return (
    <form
      class="run-form kafka-form"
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
        <h3>{c.name}</h3>
        <Row label="Name">
          <input
            class="input"
            aria-label="Name"
            value={form.name}
            onInput={(e) => setForm("name", e.currentTarget.value)}
          />
        </Row>
        <Row
          label="Namespace"
          hint="Looked at first. Empty: the one of the kubeconfig. A star: all."
        >
          <input
            class="input mono"
            aria-label="Namespace"
            placeholder={c.usual_namespace || "default"}
            spellcheck={false}
            value={form.namespace}
            onInput={(e) => setForm("namespace", e.currentTarget.value)}
          />
        </Row>
        <Row label="Colour">
          <div class="kafka-file">
            <Mark c={form} />
            <Select
              label="Colour"
              value={form.color}
              options={COLOURS}
              onChange={(v) => setForm("color", v)}
            />
          </div>
        </Row>
        <Check
          label="This is production"
          hint="The line on top is tinted, and the debugger asks before it attaches."
          on={form.production}
          set={(on) => {
            setForm("production", on);
            if (on && !form.color) setForm("color", LIVE_COLOUR);
          }}
        />
        <Show when={c.kept}>
          <Row label="Command" hint="Fetches the kubeconfig again when it has run out.">
            <input
              class="input mono"
              aria-label="Command"
              spellcheck={false}
              value={form.command}
              onInput={(e) => setForm("command", e.currentTarget.value)}
            />
          </Row>
        </Show>
        <Row label="Context">
          <p class="meta mono selectable">{c.context}</p>
        </Row>
        <Row label="Address">
          <p class="meta mono selectable">{c.server}</p>
        </Row>
        <Show when={c.runs}>
          <Row label="Signs in with">
            <p class="meta mono selectable">{c.runs}</p>
          </Row>
        </Show>
      </div>
      <Show when={failed()}>
        {(e) => (
          <div class="kafka-said" role="alert">
            <p class="bad selectable">{plainly(e()).text}</p>
            <p class="meta selectable">{plainly(e()).detail}</p>
          </div>
        )}
      </Show>
      <footer class="run-form-end">
        <button type="submit" class="btn primary" disabled={busy()}>
          Save
        </button>
        <button type="button" class="btn" disabled={busy()} onClick={() => void test(c)}>
          Test the connection
        </button>
        <button type="button" class="btn ghost" onClick={() => props.done()}>
          Cancel
        </button>
      </footer>
    </form>
  );
}
