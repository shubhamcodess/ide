/** The connections: what was found where, one's own, and the form of each. */
import { createMemo, createSignal, For, type JSX, onCleanup, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { askConfirm } from "../core/confirm";
import {
  type Conn,
  cannot,
  choose,
  conns,
  current,
  forget,
  keep,
  load,
  message,
  notes,
  openDb,
  plainly,
  refresh,
  roots,
  type Saved,
  sayFrom,
  sayWrites,
  setTab,
  shut,
  type Tab,
  tab,
} from "../core/db";
import {
  fileFor,
  KINDS,
  kindOf,
  made,
  nameFrom,
  type Parts,
  taken,
  turned,
} from "../core/dbAddress";
import { COLOURS } from "../core/kafkaForm";
import { openView } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, pickFile } from "../core/os";
import { lastPart } from "../core/places";
import { call } from "../core/rpc";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Mark } from "./db";
import { Trouble } from "./dbResult";

const [editing, setEditing] = createSignal<{ of?: Conn; from: Tab } | null>(null);
/** A new one is being written: it has nothing to do with the one that was looked at. */
export const writing = () => !!editing() && !editing()?.of;
export function editConn(of?: Conn) {
  setEditing({ of, from: tab() === "connections" ? (editing()?.from ?? "connections") : tab() });
  openDb("connections");
}

async function remove(c: Conn) {
  const yes = await askConfirm({
    title: `Remove ${c.name} from the list?`,
    body: "Its password leaves the keychain. Nothing changes in the database itself.",
    action: "Remove",
  });
  if (!yes) return;
  try {
    await call("db.remove", { id: c.id });
    forget(c.id);
    await refresh();
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}
const said = (e: unknown) => notify({ kind: "error", text: plainly(e).text });
export const connMenu = (c: Conn): MenuEntry[] => [
  {
    label: c.own ? "Change the connection…" : "Colour, production, writing…",
    run: () => editConn(c),
  },
  {
    label: c.writes ? "Only read from now on" : "Allow changes",
    disabled: c.writes_locked,
    reason: "Turned off in the settings",
    run: () => void keep(c, { writes: !c.writes }).catch(said),
  },
  "-",
  { label: "Copy the address", run: () => void copyText(c.url, "Address copied") },
  ...(c.file
    ? [
        {
          label: "Open the file it stands in",
          run: () => {
            const root = roots().find((r) => c.file?.startsWith(`${r}/`));
            if (root && c.file)
              openView("editor", { props: { root, path: c.file.slice(root.length + 1) } });
          },
        },
      ]
    : []),
  {
    label: "Read its tables again",
    disabled: !c.open,
    run: () => {
      forget(c.id);
      void load(c.id).catch(said);
    },
  },
  { label: "Close", disabled: !c.open, run: () => void shut(c.id).catch(said) },
  "-",
  { label: "Write a connection by hand…", run: () => editConn() },
  ...(c.own
    ? ["-" as const, { label: "Remove from the list…", danger: true, run: () => void remove(c) }]
    : []),
];

export function Connections() {
  const open = (c: Conn) => {
    choose(c.id);
    setTab("tables");
  };
  return (
    <Show
      when={editing()}
      keyed
      fallback={
        <div class="scroll db-list">
          <Show when={!conns()?.length}>
            <div class="view-empty db-none">
              <p>No database was found.</p>
              <p class="meta">
                Looked into the run settings, the application files of the projects and the running
                containers.
              </p>
            </div>
          </Show>
          <div role="listbox" aria-label="Connections">
            <For each={conns()}>
              {(c) => (
                <div
                  role="option"
                  tabIndex={0}
                  aria-selected={c.id === current()?.id}
                  class="row box-row"
                  classList={{ on: c.id === current()?.id }}
                  onClick={() => open(c)}
                  onKeyDown={(e) => {
                    if (e.target !== e.currentTarget) return;
                    if (e.key === "Enter") open(c);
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
                    openContextMenu(e.clientX, e.clientY, connMenu(c));
                  }}
                >
                  <Mark c={c} />
                  <span class="truncate db-name">{c.name}</span>
                  <span class="db-word" classList={{ strong: c.production }}>
                    {c.production ? "Production" : c.open ? "open" : ""}
                  </span>
                  <span class="meta truncate db-from">{sayFrom(c)}</span>
                  <span class="meta truncate db-engine">{c.engine_name ?? ""}</span>
                  <Show
                    when={cannot(c)}
                    fallback={
                      <span class="meta mono truncate grow" title={c.url}>
                        {c.url}
                      </span>
                    }
                  >
                    {(why) => <span class="db-cannot truncate grow">{why()}</span>}
                  </Show>
                  <span class="meta db-wide">{sayWrites(c)}</span>
                  <button
                    type="button"
                    class="icon-btn"
                    title="Settings of the connection"
                    aria-label={`Settings of ${c.name}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      editConn(c);
                    }}
                  >
                    <Icon name="settings" size={13} />
                  </button>
                </div>
              )}
            </For>
          </div>
          <div class="db-buttons db-more">
            <button type="button" class="btn sm" onClick={() => editConn()}>
              Write one by hand
            </button>
            <button type="button" class="btn ghost sm" onClick={() => void refresh().catch(said)}>
              Look again
            </button>
          </div>
          <For each={notes()}>{(n) => <p class="meta db-note selectable">{n}</p>}</For>
        </div>
      }
    >
      {(e) => (
        <ConnForm
          of={e.of}
          done={(kept) => {
            setEditing(null);
            // Back to where one was, unless the new one is open now.
            if (!kept) setTab(e.from);
          }}
        />
      )}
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
const Check = (p: {
  label: string;
  hint?: string;
  on: boolean;
  off?: boolean;
  set: (on: boolean) => void;
}) => (
  <Row label="" hint={p.hint}>
    <label class="run-check">
      <input
        type="checkbox"
        checked={p.on}
        disabled={p.off}
        onChange={(e) => p.set(e.currentTarget.checked)}
      />
      <span>{p.label}</span>
    </label>
  </Row>
);

/** An id of small letters and digits, as the keychain wants it. */
export function idFor(name: string, taken: string[]): string {
  const short =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 40) || "database";
  for (let n = 1; ; n++) {
    const id = `own|${short}${n > 1 ? `-${n}` : ""}`;
    if (!taken.includes(id)) return id;
  }
}
/** A password in an address would be shown and kept in the open. */
export const hasPassword = (url: string) =>
  /[?&;](password|pwd)=[^&;]/i.test(url) || /\/\/[^/@]*:[^/@]+@/.test(url);

const FIRST: Parts = { kind: "postgresql", host: "localhost", port: "5432", base: "", rest: "" };
interface Tried {
  product: string | null;
  version: string | null;
  ms: number;
}
function ConnForm(props: { of?: Conn; done: (kept: boolean) => void }) {
  const c = props.of;
  const own = !c || !!c.own;
  const [form, setForm] = createStore({
    name: c?.name ?? "",
    url: c ? (c.own?.url ?? "") : made(FIRST),
    user: c?.own?.user ?? "",
    password: "",
    driver: c?.own?.driver ?? "",
    jar: c?.own?.jar ?? "",
    root: c?.own?.root ?? roots()[0] ?? "",
    writes: c?.writes ?? false,
    production: c?.production ?? false,
    color: c?.color ?? "",
  });
  const [error, setError] = createSignal<unknown>(null);
  const [busy, setBusy] = createSignal(false);
  // The address is what counts. The fields are another way to write it, and go
  // away when it says more than they can.
  const [other, setOther] = createSignal(!!c?.own && !taken(c.own.url));
  // While the address is being typed they stay, so that nothing jumps.
  const [typing, setTyping] = createSignal(false);
  const parts = createMemo<Parts | null>(
    (was) => (other() ? null : (taken(form.url) ?? (typing() ? was : null))),
    null,
  );
  const kind = () => kindOf(parts()?.kind ?? "");
  const called = () => form.name.trim() || nameFrom(parts() ?? { ...FIRST, kind: "" });
  const [tried, setTried] = createSignal<Tried | null>(null);
  const [trying, setTrying] = createSignal(false);
  /** Goes up with every change: an answer to what stood there before is none. */
  let round = 0;
  onCleanup(() => round++);
  const change = <K extends keyof typeof form>(key: K, value: (typeof form)[K]) => {
    setForm(key as "name", value as string);
    if (["name", "color", "production", "writes"].includes(key)) return;
    round++;
    setTrying(false);
    setTried(null);
    setError(null);
  };
  const part = (what: Partial<Parts>) => {
    const p = parts();
    if (p) change("url", made({ ...p, ...what }));
  };
  const setKind = (id: string) => {
    if (!id) return setOther(true);
    const p = taken(form.url) ?? { ...FIRST, port: "" };
    setOther(false);
    if (id !== taken(form.url)?.kind) change("url", made(turned(p, id)));
  };
  const wrong = (): string => {
    if (!own) return "";
    if (!form.url.trim().startsWith("jdbc:"))
      return "The address begins with jdbc:, as in the settings of a service.";
    if (hasPassword(form.url))
      return "Take the password out of the address; it has its own field and goes to the keychain.";
    const p = parts();
    if (p && kind()?.port && !p.host.trim()) return "It needs a host.";
    if (p && !kind()?.port && !p.base.trim()) return "It needs a file.";
    return "";
  };
  const asSaved = (id: string): Saved => ({
    id,
    name: called(),
    url: own ? form.url.trim() : "",
    ...(own && form.user.trim() ? { user: form.user.trim() } : {}),
    ...(own && form.driver.trim() ? { driver: form.driver.trim() } : {}),
    ...(own && form.jar.trim() ? { jar: form.jar.trim() } : {}),
    ...(own && form.root ? { root: form.root } : {}),
    writes: form.writes,
    production: form.production,
    ...(form.color ? { color: form.color } : {}),
  });
  const test = async () => {
    if (trying()) return;
    const bad = wrong();
    setTried(null);
    setError(bad ? new Error(bad) : null);
    if (bad) return;
    const mine = ++round;
    setTrying(true);
    try {
      const r = await call<Tried>("db.test", {
        connection: asSaved(id),
        ...(own && form.password ? { password: form.password } : {}),
      });
      if (mine === round) setTried(r);
    } catch (e) {
      if (mine === round) setError(e);
    } finally {
      if (mine === round) setTrying(false);
    }
  };
  /** The id it was saved under, so that a second try changes that one. */
  let id = c?.id ?? "";
  const save = async (open: boolean) => {
    if (busy()) return;
    const bad = wrong() || (own && !called() ? "It needs a name." : "");
    if (bad) return setError(new Error(bad));
    round++;
    setTrying(false);
    setTried(null);
    setError(null);
    setBusy(true);
    try {
      if (!id)
        id = idFor(
          called(),
          (conns() ?? []).map((x) => x.id),
        );
      const connection = asSaved(id);
      await call("db.save", { connection });
      if (own && form.password) await call("db.secret.set", { id, value: form.password });
      forget(id);
      await refresh();
      if (open) {
        await load(id);
        choose(id);
        setTab("tables");
      }
      props.done(true);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };
  const Text = (p: {
    label: string;
    key: "name" | "url" | "user" | "driver" | "jar";
    hint?: string;
    place?: string;
    typing?: (on: boolean) => void;
  }) => (
    <Row label={p.label} hint={p.hint}>
      <input
        onFocus={() => p.typing?.(true)}
        onBlur={() => p.typing?.(false)}
        class="input mono"
        value={form[p.key]}
        aria-label={p.label}
        placeholder={p.place}
        spellcheck={false}
        autocomplete="off"
        onInput={(e) => change(p.key, e.currentTarget.value)}
      />
    </Row>
  );
  const colours = () => [
    ...COLOURS,
    ...(COLOURS.some((x) => x.value === form.color)
      ? []
      : [{ value: form.color, label: form.color }]),
  ];
  return (
    <form
      class="run-form"
      onSubmit={(e) => {
        e.preventDefault();
        void save(own);
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented) return;
        e.stopPropagation();
        props.done(false);
      }}
    >
      <div class="scroll org-form">
        <h3>{c ? c.name : "Where it is"}</h3>
        <Show when={c && !c.own}>
          <Row label="Found in">
            <p class="meta">{`${c ? sayFrom(c) : ""}: ${c?.url}`}</p>
          </Row>
        </Show>
        <Show when={own}>
          <Row label="Type" hint={kind() ? undefined : "Any database with a JDBC driver."}>
            <Select
              label="Type"
              value={kind()?.id ?? ""}
              options={[
                ...KINDS.map((k) => ({ value: k.id, label: k.name })),
                { value: "", label: "Another, by its address" },
              ]}
              onChange={setKind}
            />
          </Row>
          <Show when={kind()?.port}>
            <Row label="Host">
              <div class="db-file-row">
                <input
                  class="input mono grow"
                  value={parts()?.host ?? ""}
                  aria-label="Host"
                  spellcheck={false}
                  autocomplete="off"
                  onInput={(e) => part({ host: e.currentTarget.value.replace(/[\s/?;,@]/g, "") })}
                />
                <span class="fg2">Port</span>
                <input
                  class="input mono db-port"
                  value={parts()?.port ?? ""}
                  aria-label="Port"
                  inputmode="numeric"
                  autocomplete="off"
                  placeholder={String(kind()?.port ?? "")}
                  onInput={(e) => part({ port: e.currentTarget.value.replace(/\D/g, "") })}
                />
              </div>
            </Row>
          </Show>
          <Show when={kind()}>
            {(k) => (
              <Row label={k().port ? (k().base ?? "Database") : "File"}>
                <div class="db-file-row">
                  <input
                    class="input mono grow"
                    value={parts()?.base ?? ""}
                    aria-label={k().port ? (k().base ?? "Database") : "Database file"}
                    spellcheck={false}
                    autocomplete="off"
                    onInput={(e) => part({ base: e.currentTarget.value.replace(/[?;]/g, "") })}
                  />
                  <Show when={!k().port && inShell()}>
                    <button
                      type="button"
                      class="btn"
                      onClick={() =>
                        void pickFile().then((f) => f && part({ base: fileFor(k().id, f) }))
                      }
                    >
                      Choose…
                    </button>
                  </Show>
                </div>
              </Row>
            )}
          </Show>
          <Text
            label="Address"
            key="url"
            place="jdbc:…"
            hint="The same as in the settings of a service, without the password. One can be pasted here."
            typing={setTyping}
          />
          <Text label="User" key="user" />
          <Row label="Password" hint="Goes to the keychain and is not shown again.">
            <input
              class="input mono"
              type="password"
              autocomplete="off"
              value={form.password}
              aria-label="Password"
              placeholder={c?.password ? "In the keychain" : ""}
              onInput={(e) => change("password", e.currentTarget.value)}
            />
          </Row>
        </Show>
        <h3>What it is for</h3>
        <Text label="Name" key="name" place={called()} />
        <Row label="Colour">
          <div class="db-file-row">
            <Mark c={form} />
            <Select
              label="Colour"
              value={form.color}
              options={colours()}
              onChange={(v) => change("color", v)}
            />
          </div>
        </Row>
        <Check
          label="This is production"
          hint="Its name and colour stand over everything, and each change asks for the name to be typed."
          on={form.production}
          set={(on) => {
            change("production", on);
            if (on && !form.color) change("color", "#d93025");
          }}
        />
        <Check
          label="Allow changes"
          hint={
            c?.writes_locked
              ? "Changing databases on other computers is turned off in the settings."
              : "Off, it can only be read. On, each statement that changes something is shown before it runs."
          }
          on={form.writes}
          off={c?.writes_locked}
          set={(on) => change("writes", on)}
        />
        <Show when={own}>
          <h3>Driver</h3>
          <Show when={roots().length}>
            <Row
              label="Project"
              hint="Its libraries have the driver. Without one there, a driver that Maven or Gradle downloaded before is used."
            >
              <Select
                label="Project with the driver"
                value={form.root}
                options={[
                  { value: "", label: "None" },
                  ...[...new Set([...roots(), ...(form.root ? [form.root] : [])])].map((r) => ({
                    value: r,
                    label: lastPart(r),
                  })),
                ]}
                onChange={(v) => change("root", v)}
              />
            </Row>
          </Show>
          <Row label="Own file" hint="Only for a driver that no project has.">
            <div class="db-file-row">
              <input
                class="input mono grow"
                value={form.jar}
                aria-label="Driver file"
                placeholder="A .jar file"
                spellcheck={false}
                onInput={(e) => change("jar", e.currentTarget.value)}
              />
              <Show when={inShell()}>
                <button
                  type="button"
                  class="btn"
                  onClick={() => void pickFile().then((f) => f && change("jar", f))}
                >
                  Choose…
                </button>
              </Show>
            </div>
          </Row>
          <Show when={form.jar.trim() || form.driver}>
            <Text
              label="Class"
              key="driver"
              place="org.example.Driver"
              hint="Only when the file does not say it."
            />
          </Show>
        </Show>
      </div>
      <Show when={error()}>
        <Trouble of={error()} />
      </Show>
      <footer class="run-form-end">
        <button type="submit" class="btn primary" disabled={busy()}>
          {own ? (busy() ? "Opening…" : "Save and open") : "Save"}
        </button>
        <Show when={own}>
          <button type="button" class="btn" disabled={busy()} onClick={() => void save(false)}>
            Only save
          </button>
        </Show>
        <button type="button" class="btn ghost" onClick={() => props.done(false)}>
          Cancel
        </button>
        <span class="grow" />
        <span class="meta truncate db-tried" role="status">
          <Show when={tried()} fallback={trying() ? "Connecting…" : ""}>
            {(t) => (
              <>
                <Icon name="check" size={13} />
                {`Connected: ${[t().product, t().version].filter(Boolean).join(" ") || "the database answers"}, ${t().ms} ms`}
              </>
            )}
          </Show>
        </span>
        <button type="button" class="btn" disabled={trying() || busy()} onClick={() => void test()}>
          Test connection
        </button>
      </footer>
    </form>
  );
}
