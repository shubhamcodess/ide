/** The clusters, the form of one, and the broker on this computer. */
import { createSignal, For, type JSX, Match, Show, Switch } from "solid-js";
import { createStore } from "solid-js/store";
import { askConfirm } from "../core/confirm";
import {
  type Cluster,
  choose,
  clusters,
  current,
  many,
  message,
  openKafka,
  place,
  plainly,
  refreshClusters,
  SECURITY,
  type Security,
  sayAccess,
  sayWrites,
  setTab,
} from "../core/kafka";
import {
  COLOURS,
  type Form,
  formOf,
  isLocal,
  profileOf,
  secretsOf,
  usesSasl,
  usesTls,
} from "../core/kafkaForm";
import type { MenuEntry } from "../core/menu";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, pickFile } from "../core/os";
import { lastPart } from "../core/places";
import { call } from "../core/rpc";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Mark } from "./kafka";
import { LocalBroker } from "./kafkaBroker";

/** The form that is open: for a cluster, or for a new one. */
const [editing, setEditing] = createSignal<{ of?: Cluster } | null>(null);
export function editCluster(of?: Cluster) {
  setEditing({ of });
  openKafka("clusters");
}

async function remove(c: Cluster) {
  const yes = await askConfirm({
    title: `Remove ${c.name} from the list?`,
    body: "Its passwords leave the keychain. Nothing changes on the cluster itself.",
    action: "Remove",
  });
  if (!yes) return;
  try {
    await call("kafka.cluster.remove", { cluster: c.name, ws: c.ws });
    await refreshClusters();
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}
interface Tested {
  brokers: { id: number; host: string; port: number }[];
  topics: number;
  elapsed_ms: number;
  registry: { ok: boolean; subjects?: number; error?: string } | null;
}
/** How a try went, in a sentence or two. */
const sayTested = (t: Tested) =>
  `It answers: ${many(t.brokers.length, "broker")}, ${many(t.topics, "topic")}, ${t.elapsed_ms} ms.${
    t.registry
      ? t.registry.ok
        ? ` The schema registry knows ${many(t.registry.subjects ?? 0, "subject")}.`
        : ` The schema registry does not: ${plainly(t.registry.error).text}`
      : ""
  }`;
async function test(c: Cluster) {
  try {
    const t = await call<Tested>("kafka.cluster.test", { cluster: c.name, ws: place() }, 90_000);
    notify({
      kind: t.registry && !t.registry.ok ? "error" : "success",
      text: `${c.name}: ${sayTested(t)}`,
    });
  } catch (e) {
    notify({ kind: "error", text: `${c.name}: ${plainly(e).text}` });
  }
}
export const clusterMenu = (c: Cluster): MenuEntry[] => [
  { label: "Test the connection", run: () => void test(c) },
  { label: "Settings of the cluster…", run: () => editCluster(c) },
  {
    label: "Copy the address",
    run: () => void copyText(c.bootstrap.join(","), "Address copied"),
  },
  "-",
  { label: "Add a cluster…", run: () => editCluster() },
  "-",
  { label: "Remove from the list…", danger: true, run: () => void remove(c) },
];

export function Clusters() {
  const open = (c: Cluster) => {
    choose(c.name);
    setTab("topics");
  };
  return (
    <Show
      when={editing()}
      keyed
      fallback={
        <div class="scroll kafka-list">
          <Show
            when={clusters()?.length}
            fallback={
              <div class="view-empty kafka-none">
                <p>No cluster yet.</p>
                <button type="button" class="btn primary" onClick={() => editCluster()}>
                  Add a cluster
                </button>
              </div>
            }
          >
            <div role="listbox" aria-label="Clusters">
              <For each={clusters()}>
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
                      openContextMenu(e.clientX, e.clientY, clusterMenu(c));
                    }}
                  >
                    <Mark c={c} />
                    <span class="truncate kafka-name">{c.name}</span>
                    <span class="kafka-word" classList={{ strong: c.production }}>
                      {c.production ? "Production" : ""}
                    </span>
                    <span class="meta kafka-word">{sayWrites(c)}</span>
                    <span class="meta mono truncate grow" title={c.bootstrap.join("\n")}>
                      {c.bootstrap.join(", ")}
                    </span>
                    <span class="meta truncate kafka-wide">{sayAccess(c)}</span>
                    <span class="meta truncate kafka-wide">
                      {c.ws ? lastPart(c.ws) : "everywhere"}
                    </span>
                    <button
                      type="button"
                      class="icon-btn"
                      title="Settings of the cluster"
                      aria-label={`Settings of ${c.name}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        editCluster(c);
                      }}
                    >
                      <Icon name="settings" size={13} />
                    </button>
                  </div>
                )}
              </For>
            </div>
            <button type="button" class="row kafka-more" onClick={() => editCluster()}>
              <Icon name="plus" size={13} />
              Add a cluster
            </button>
          </Show>
          <LocalBroker />
        </div>
      }
    >
      {(e) => <ClusterForm of={e.of} done={() => setEditing(null)} />}
    </Show>
  );
}

const Row = (p: { label: string; hint?: string; children: JSX.Element }) => (
  <div class="signin-row">
    <span class="fg2 signin-label">{p.label}</span>
    <div class="grow">
      {p.children}
      <Show when={p.hint}>
        <p class="meta">{p.hint}</p>
      </Show>
    </div>
  </div>
);
const Check = (p: { label: string; hint?: string; on: boolean; set: (on: boolean) => void }) => (
  <Row label="" hint={p.hint}>
    <label class="run-check">
      <input type="checkbox" checked={p.on} onChange={(e) => p.set(e.currentTarget.checked)} />
      <span>{p.label}</span>
    </label>
  </Row>
);
type TextKey = {
  [K in keyof Form]: Form[K] extends string ? K : never;
}[keyof Form];

function ClusterForm(props: { of?: Cluster; done: () => void }) {
  const [form, setForm] = createStore<Form>(formOf(props.of));
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal<"" | "save" | "test">("");
  const [tested, setTested] = createSignal<Tested | null>(null);
  const [failed, setFailed] = createSignal<unknown>(null);
  const change = <K extends keyof Form>(key: K, value: Form[K]) => {
    setForm(key as "name", value as string);
    setError("");
    setTested(null);
    setFailed(null);
  };
  const made = () => {
    const p = profileOf(form);
    if (typeof p === "string") {
      setError(p);
      return null;
    }
    const other = clusters()?.find((c) => c.name === p.name && c.name !== form.was?.name);
    if (other) {
      setError(`There is a cluster named ${p.name} already.`);
      return null;
    }
    return p;
  };
  const secrets = () => secretsOf(form).filter((k) => form.secrets[k]);
  const tryIt = async () => {
    const profile = made();
    if (!profile) return;
    setBusy("test");
    setTested(null);
    setFailed(null);
    try {
      setTested(
        await call<Tested>(
          "kafka.cluster.test",
          {
            profile,
            was: form.was,
            secrets: Object.fromEntries(secrets().map((k) => [k, form.secrets[k]])),
          },
          90_000,
        ),
      );
    } catch (e) {
      setFailed(e);
    } finally {
      setBusy("");
    }
  };
  const save = async () => {
    const cluster = made();
    if (!cluster) return;
    setBusy("save");
    try {
      const at = form.here ? place() : "";
      await call("kafka.cluster.save", { cluster, ws: at, was: form.was });
      for (const kind of secrets())
        await call("kafka.secret.set", {
          cluster: cluster.name,
          ws: at,
          kind,
          value: form.secrets[kind],
        });
      choose(cluster.name);
      await refreshClusters();
      props.done();
    } catch (e) {
      setError(message(e));
      setBusy("");
    }
  };
  const Text = (p: { label: string; key: TextKey; hint?: string; place?: string }) => (
    <Row label={p.label} hint={p.hint}>
      <input
        class="input mono"
        value={form[p.key]}
        aria-label={p.label}
        placeholder={p.place}
        spellcheck={false}
        onInput={(e) => change(p.key, e.currentTarget.value)}
      />
    </Row>
  );
  const File = (p: {
    label: string;
    key: "ca" | "cert" | "key" | "registry_ca";
    hint?: string;
  }) => (
    <Row label={p.label} hint={p.hint}>
      <div class="kafka-file">
        <input
          class="input mono grow"
          value={form[p.key]}
          aria-label={p.label}
          placeholder="A PEM file"
          spellcheck={false}
          onInput={(e) => change(p.key, e.currentTarget.value)}
        />
        <Show when={inShell()}>
          <button
            type="button"
            class="btn"
            onClick={() => void pickFile().then((f) => f && change(p.key, f))}
          >
            Choose…
          </button>
        </Show>
      </div>
    </Row>
  );
  const Secret = (p: { label: string; kind: "sasl" | "key" | "registry" }) => (
    <Row label={p.label}>
      <input
        class="input mono"
        type="password"
        autocomplete="off"
        value={form.secrets[p.kind]}
        aria-label={p.label}
        placeholder={form.kept[p.kind] ? "In the keychain" : ""}
        onInput={(e) => {
          setForm("secrets", p.kind, e.currentTarget.value);
          setTested(null);
          setFailed(null);
        }}
      />
    </Row>
  );
  const local = () => isLocal(form.bootstrap) && !form.production;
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
        <h3>{form.was ? form.was.name : "New cluster"}</h3>
        <Text label="Name" key="name" place="orders-test" />
        <Text
          label="Brokers"
          key="bootstrap"
          place="kafka.example.com:9093"
          hint="One is enough to find the others; several with commas."
        />
        <Show when={place()}>
          <Row label="Shown in">
            <Select
              label="Shown in"
              value={form.here ? "here" : ""}
              options={[
                { value: "", label: "Everywhere" },
                { value: "here", label: `Only ${lastPart(place())}` },
              ]}
              onChange={(v) => change("here", v === "here")}
            />
          </Row>
        </Show>
        <h3>What it is for</h3>
        <Row label="Colour">
          <div class="kafka-file">
            <Mark c={form} />
            <Select
              label="Colour"
              value={form.color}
              options={[
                ...COLOURS,
                ...(COLOURS.some((c) => c.value === form.color)
                  ? []
                  : [{ value: form.color, label: form.color }]),
              ]}
              onChange={(v) => change("color", v)}
            />
          </div>
        </Row>
        <Check
          label="This is production"
          hint="Its name and colour stand over everything, and each write asks for the name to be typed. Topics cannot be deleted from here."
          on={form.production}
          set={(on) => {
            change("production", on);
            if (on && !form.color) change("color", "#d93025");
          }}
        />
        <Show
          when={!local()}
          fallback={
            <Row label="">
              <p class="meta">It is on this computer: writing asks nothing.</p>
            </Row>
          }
        >
          <Check
            label="Allow writing"
            hint="Sending messages, making topics and moving offsets. Off, it can only be read. On, each write still asks."
            on={form.writes}
            set={(on) => change("writes", on)}
          />
        </Show>
        <h3>Signing in</h3>
        <Row label="Security">
          <Select
            label="Security"
            value={form.security}
            options={Object.entries(SECURITY).map(([value, label]) => ({ value, label }))}
            onChange={(v) => change("security", v as Security)}
          />
        </Row>
        <Show when={usesSasl(form)}>
          <Row label="Way">
            <Select
              label="Way to sign in"
              value={form.mechanism}
              options={[
                { value: "PLAIN", label: "PLAIN", meta: "user and password" },
                { value: "SCRAM-SHA-256", label: "SCRAM-SHA-256", meta: "user and password" },
                { value: "SCRAM-SHA-512", label: "SCRAM-SHA-512", meta: "user and password" },
                { value: "OAUTHBEARER", label: "OAUTHBEARER", meta: "a token" },
              ]}
              onChange={(v) => change("mechanism", v as Form["mechanism"])}
            />
          </Row>
          <Show
            when={form.mechanism === "OAUTHBEARER"}
            fallback={
              <>
                <Text label="User" key="username" />
                <Secret label="Password" kind="sasl" />
              </>
            }
          >
            <Text label="Token address" key="token_url" place="https://login.example.com/token" />
            <Text label="Client id" key="client_id" />
            <Secret label="Client secret" kind="sasl" />
            <Text label="Scope" key="scope" />
          </Show>
          <Show when={!usesTls(form)}>
            <Row label="">
              <p class="meta">Without TLS the password can be read on its way.</p>
            </Row>
          </Show>
        </Show>
        <Show when={usesTls(form)}>
          <File
            label="Company CA"
            key="ca"
            hint="Who signed the broker's certificate. Empty: the authorities this computer knows."
          />
          <File
            label="Your certificate"
            key="cert"
            hint="Only when the broker wants one from you (mutual TLS)."
          />
          <File label="Its key" key="key" />
          <Show when={form.key.trim()}>
            <Secret label="Key password" kind="key" />
          </Show>
          <Check
            label="The certificate has to name the broker"
            on={form.verify}
            set={(on) => change("verify", on)}
          />
        </Show>
        <h3>Schema registry</h3>
        <Text
          label="Address"
          key="registry"
          place="https://registry.example.com"
          hint="Needed to read and write Avro and JSON Schema. Empty: there is none."
        />
        <Show when={form.registry.trim()}>
          <Row label="Sign-in">
            <Select
              label="Sign-in of the registry"
              value={form.registry_auth}
              options={[
                { value: "none", label: "None" },
                { value: "basic", label: "User and password" },
                { value: "bearer", label: "Token" },
              ]}
              onChange={(v) => change("registry_auth", v as Form["registry_auth"])}
            />
          </Row>
          <Show when={form.registry_auth === "basic"}>
            <Text label="User" key="registry_user" />
          </Show>
          <Show when={form.registry_auth !== "none"}>
            <Secret label={form.registry_auth === "basic" ? "Password" : "Token"} kind="registry" />
          </Show>
          <File label="CA" key="registry_ca" hint="Empty: the same as for the brokers." />
        </Show>
        <h3>More settings of the client</h3>
        <Row label="" hint="One in a line. Only those that open no file and start no program.">
          <textarea
            class="input mono"
            aria-label="More settings of the client"
            rows={2}
            placeholder="isolation.level=read_committed"
            spellcheck={false}
            value={form.props}
            onInput={(e) => change("props", e.currentTarget.value)}
          />
        </Row>
        <p class="meta">Passwords go to the keychain and are not shown again.</p>
      </div>
      <Switch>
        <Match when={error()}>
          <p class="kafka-said bad" role="alert">
            {error()}
          </p>
        </Match>
        <Match when={failed()}>
          {(e) => (
            <div class="kafka-said" role="alert">
              <p class="bad selectable">{plainly(e()).text}</p>
              <p class="meta selectable">{plainly(e()).detail}</p>
            </div>
          )}
        </Match>
        <Match when={tested()}>
          {(t) => (
            <p class="kafka-said" role="status">
              {sayTested(t())}
            </p>
          )}
        </Match>
      </Switch>
      <footer class="run-form-end">
        <button type="submit" class="btn primary" disabled={!!busy()}>
          Save
        </button>
        <button type="button" class="btn" disabled={!!busy()} onClick={() => void tryIt()}>
          {busy() === "test" ? "Asking the brokers…" : "Test the connection"}
        </button>
        <button type="button" class="btn ghost" onClick={() => props.done()}>
          Cancel
        </button>
      </footer>
    </form>
  );
}
