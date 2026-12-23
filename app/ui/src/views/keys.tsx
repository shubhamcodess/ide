/** Settings, Keys: organisations with their keys, and which key is used where. */
import { createMemo, createSignal, For, Show } from "solid-js";
import {
  type Binding,
  endText,
  failed,
  isRefusal,
  type Key,
  type KeyBrief,
  type Keys as KeyList,
  KINDS,
  keysAsk,
  keysChanged,
  keysTick,
  type Refusal,
  refused,
  rightsText,
  setKeysAsk,
  type Use,
  useText,
} from "../core/access";
import { cleanMenu, type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { Icon } from "../kit/icons";
import { SignIn } from "./signin";

const say = (t: string) => notify({ kind: "success", text: t });
/** One line of text, asked for. */
function askText(title: string, initial: string, verb: string, run: (v: string) => void) {
  openPicker({
    title,
    placeholder: "Name",
    initial,
    asTyped: true,
    items: (q) => {
      const v = q.trim();
      return [
        { id: "go", label: v ? `${verb} “${v}”` : "Type a name", disabled: !v, run: () => run(v) },
      ];
    },
  });
}

export function KeysPage() {
  const [list, { refetch }] = createRead(keysTick, () => call<KeyList>("access.list", {}));
  const [adding, setAdding] = createSignal<{ org?: string; renew?: Key } | null>(null);
  const asked = createMemo(() => {
    const a = keysAsk();
    if (!a) return adding();
    const renew = list.latest?.keys.find((k) => k.id === a.renew);
    return a.renew && !renew && !list.latest ? null : { renew, server: a.server };
  });
  const close = () => {
    setAdding(null);
    setKeysAsk(null);
  };

  const run = async (job: () => Promise<unknown>) => {
    try {
      await job();
      keysChanged();
    } catch (e) {
      failed(e);
    }
  };
  const added = async (k: Key) => {
    const after = keysAsk()?.after;
    // The catalog reads with the new key at once; a failure there is no failure here.
    if (k.kind !== "ssh")
      await call("catalog.sync", { source: k.id }, 180_000).catch((e) =>
        failed(e, "The key works, but its repositories could not be read: "),
      );
    close();
    say(`${k.name} is ready.`);
    after?.();
  };

  const bind = (k: Key, scope: "owner" | "server", value: string) =>
    run(async () => {
      await call("access.bind", { scope, server: k.server, value, key: k.id });
      say(`${k.name} is used for ${useText({ scope, value, way: "https" })}.`);
    });
  const check = (k: Key) =>
    run(async () => {
      const r = await call<Refusal | { key: Key }>("access.key.check", { id: k.id }, 40_000);
      if (isRefusal(r)) refused({ ...r, key: k.id });
      else say(`${k.name} works${r.key.login ? `: signed in as ${r.key.login}` : ""}.`);
    });
  const remove = async (k: Key) => {
    const go = (more: Record<string, unknown>) =>
      run(async () => {
        await call("access.key.remove", { id: k.id, sure: true, ...more });
        say(`${k.name} is removed.`);
      });
    const r = await call<{ confirm_required?: boolean; used_by?: Use[]; others?: KeyBrief[] }>(
      "access.key.remove",
      { id: k.id },
    ).catch((e) => failed(e));
    if (!r) return;
    if (!r.confirm_required) {
      keysChanged();
      say(`${k.name} is removed.`);
      return;
    }
    const used = r.used_by ?? [];
    openPicker({
      title: `${k.name} is used by ${used.map(useText).slice(0, 4).join(", ")}${used.length > 4 ? ` and ${used.length - 4} more` : ""}`,
      placeholder: "What they use from now on",
      items: () => [
        ...(r.others ?? []).map((o) => ({
          id: o.id,
          label: `Use ${o.name} in its place`,
          icon: "lock" as const,
          run: () => void go({ other: o.id }),
        })),
        {
          id: "none",
          label: "Remove it, and find a key when one is needed",
          icon: "trash" as const,
          run: () => void go({}),
        },
      ],
    });
  };
  const menu = (k: Key): MenuEntry[] =>
    cleanMenu([
      { label: "Check it now", run: () => void check(k) },
      ...(k.kind === "ssh"
        ? [
            {
              label: "Add it to my GitHub account",
              run: () =>
                void run(async () => {
                  const r = await call<Refusal | { account: string }>(
                    "access.ssh.upload",
                    { ssh: k.id },
                    30_000,
                  );
                  if (isRefusal(r)) refused(r);
                  else say(`${k.name} is in ${r.account}'s account now.`);
                }),
            },
          ]
        : [{ label: "Renew…", run: () => setAdding({ renew: k }) }]),
      "-",
      {
        label: "Use for all repositories of…",
        run: () =>
          askText(
            `Whose repositories use ${k.name}?`,
            k.login ?? "",
            "Use for all of",
            (v) => void bind(k, "owner", v),
          ),
      },
      {
        label: `Use for everything else on ${k.server}`,
        run: () => void bind(k, "server", ""),
      },
      "-",
      {
        label: "Rename…",
        run: () =>
          askText(
            "Rename the key",
            k.name,
            "Rename to",
            (name) => void run(() => call("access.key.edit", { id: k.id, name })),
          ),
      },
      {
        label: "Move to…",
        run: () =>
          openPicker({
            title: `Move ${k.name} to`,
            placeholder: "Organisation, or a name for a new one",
            items: (q) => {
              const name = q.trim();
              const all = list.latest?.orgs ?? [];
              const to = (org: string) => run(() => call("access.key.edit", { id: k.id, org }));
              return [
                ...all
                  .filter(
                    (o) => o.id !== k.org && o.name.toLowerCase().includes(name.toLowerCase()),
                  )
                  .map((o) => ({ id: o.id, label: o.name, run: () => void to(o.id) })),
                ...(name && !all.some((o) => o.name.toLowerCase() === name.toLowerCase())
                  ? [
                      {
                        id: "new",
                        label: `New organisation “${name}”`,
                        icon: "plus" as const,
                        run: () =>
                          void run(async () => {
                            const o = await call<{ id: string }>("access.org.save", { name });
                            await call("access.key.edit", { id: k.id, org: o.id });
                          }),
                      },
                    ]
                  : []),
              ];
            },
          }),
      },
      "-",
      { label: "Remove…", danger: true, run: () => void remove(k) },
    ]);
  const keyName = (id: string) => list.latest?.keys.find((k) => k.id === id)?.name ?? id;

  return (
    <div class="keylist">
      <Show when={list.error}>
        <div class="prefs-empty">
          The keys could not be read: {String(list.error?.message)}.{" "}
          <button type="button" class="log-ref" onClick={() => void refetch()}>
            Try again
          </button>
        </div>
      </Show>
      <Show
        when={asked()}
        keyed
        fallback={
          <div class="keys-bar">
            <p class="fg2 grow">
              A repository finds its key by itself, the first time it needs one. Keys stay in the
              system keychain and only ever go to their own server.
            </p>
            <button type="button" class="btn primary" onClick={() => setAdding({})}>
              Add a key
            </button>
          </div>
        }
      >
        {(a) => (
          <section class="keys-add" aria-label={a.renew ? "Renew a key" : "Add a key"}>
            <h3>{a.renew ? `Renew ${a.renew.name}` : "Add a key"}</h3>
            <SignIn
              server={"server" in a ? (a.server as string | undefined) : undefined}
              org={"org" in a ? (a.org as string | undefined) : undefined}
              renew={a.renew}
              onDone={added}
              onCancel={close}
            />
          </section>
        )}
      </Show>

      <For each={list.latest?.orgs ?? []}>
        {(o) => {
          const mine = () => (list.latest?.keys ?? []).filter((k) => k.org === o.id);
          return (
            <section>
              <div class="keys-org">
                <h3 class="grow">{o.name}</h3>
                <button
                  type="button"
                  class="btn ghost sm"
                  onClick={() =>
                    askText(
                      "Rename the organisation",
                      o.name,
                      "Rename to",
                      (name) => void run(() => call("access.org.save", { id: o.id, name })),
                    )
                  }
                >
                  Rename
                </button>
                <Show when={!mine().length}>
                  <button
                    type="button"
                    class="btn ghost sm"
                    onClick={() => void run(() => call("access.org.remove", { id: o.id }))}
                  >
                    Remove
                  </button>
                </Show>
              </div>
              <For each={mine()} fallback={<div class="prefs-empty">No keys here.</div>}>
                {(k) => {
                  const end = endText(k.expires);
                  return (
                    <div class="key-row">
                      <Icon name={k.kind === "ssh" ? "terminal" : "lock"} size={14} />
                      <div class="key-main">
                        <div class="key-line">
                          <span class="strong truncate">{k.name}</span>
                          <span class="meta">
                            {KINDS[k.kind]}
                            {k.name.includes(k.server) ? "" : ` · ${k.server}`}
                          </span>
                          <Show when={!k.there}>
                            <span class="key-warn">missing: add it again</span>
                          </Show>
                          <Show when={end}>
                            {(e) => <span class={e().soon ? "key-warn" : "meta"}>{e().text}</span>}
                          </Show>
                        </div>
                        <div class="fg2 truncate" title={rightsText(k)}>
                          {rightsText(k)}
                        </div>
                        <div class="fg2 truncate" title={k.used_by.map(useText).join("\n")}>
                          {k.used_by.length
                            ? `Used by ${k.used_by.map(useText).join(", ")}`
                            : "Not used yet"}
                        </div>
                      </div>
                      <Show when={k.limit}>
                        {(l) => (
                          <span
                            class="meta num"
                            title={`Requests to GitHub left this hour. Work nobody waits for stops at a fifth.\nFull again at ${new Date(l().reset * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`}
                          >
                            {l().remaining} of {l().limit} left
                          </span>
                        )}
                      </Show>
                      <button
                        type="button"
                        class="fbox-btn"
                        aria-label={`Actions for ${k.name}`}
                        title="Actions"
                        onClick={(e) => {
                          const box = e.currentTarget.getBoundingClientRect();
                          openContextMenu(box.left, box.bottom + 2, menu(k));
                        }}
                      >
                        <Icon name="more" size={14} />
                      </button>
                    </div>
                  );
                }}
              </For>
            </section>
          );
        }}
      </For>

      <Show when={list.latest?.bindings.length}>
        <section>
          <div class="keys-org">
            <h3>Which key is used where</h3>
          </div>
          <For each={list.latest?.bindings}>
            {(b: Binding) => (
              <div class="key-row slim">
                <span class="grow truncate">
                  {useText(b)} <span class="meta">{b.server}</span>
                </span>
                <span class="truncate">{keyName(b.key)}</span>
                <span class="meta">{b.by === "you" ? "set by you" : "found by itself"}</span>
                <button
                  type="button"
                  class="fbox-btn"
                  aria-label={`Forget this for ${useText(b)}`}
                  title="Forget it: the key is looked for again"
                  onClick={() => void run(() => call("access.unbind", { ...b }))}
                >
                  <Icon name="close" size={12} />
                </button>
              </div>
            )}
          </For>
        </section>
      </Show>
      <Show when={!list.latest && !list.error}>
        <div class="prefs-empty">Reading the keys…</div>
      </Show>
      <Show when={list.latest && !list.latest.keys.length && !asked()}>
        <div class="prefs-empty">
          No keys yet.{" "}
          <button type="button" class="log-ref" onClick={() => void refetch()}>
            Look again
          </button>
        </div>
      </Show>
    </div>
  );
}
