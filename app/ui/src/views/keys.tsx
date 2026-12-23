/** Settings, Accounts: which account opens the repositories here, and the keys there are. */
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
  nameOf,
  type Owner,
  openFix,
  pickOwnerKey,
  type Refusal,
  refused,
  rightsText,
  setKeysAsk,
  type Use,
  useText,
  whyText,
} from "../core/access";
import { ws } from "../core/layout";
import { cleanMenu, type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { repoRoots } from "../core/pulls";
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
  const [looks, setLooks] = createSignal(0);
  let again = false;
  const [here] = createRead(
    () => {
      const w = ws();
      return w?.root ? { root: w.root, space: w.space, keys: keysTick(), looks: looks() } : null;
    },
    async (w) => {
      const anew = again;
      again = false;
      const roots = await repoRoots(w);
      return {
        of: w.root,
        ...(await call<{ owners: Owner[] }>("access.here", { roots, again: anew }, 120_000)),
      };
    },
  );
  /** What needs something done comes first. */
  const owners = createMemo(() => {
    const all = here.latest?.of === ws()?.root ? (here.latest?.owners ?? []) : [];
    const shut = (o: Owner) => !o.key || o.tried.length > 0;
    return [...all.filter(shut), ...all.filter((o) => !shut(o))];
  });
  const lookAgain = () => {
    again = true;
    setLooks(looks() + 1);
  };
  // Asking for the repositories also shows which keys still work, and whose they are.
  const [list, { refetch }] = createRead(
    () => ({ keys: keysTick(), of: here.latest }),
    () => call<KeyList>("access.list", {}),
  );
  const [adding, setAdding] = createSignal<{
    org?: string;
    renew?: Key;
    server?: string;
  } | null>(null);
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
  const ruled = () => (list.latest?.bindings ?? []).filter((b) => b.by === "you");
  const Rename = (o: { id: string; name: string }) => (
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
  );
  const count = (n: number) => `${n} ${n === 1 ? "repository" : "repositories"}`;
  const usedFor = (k: Key) => {
    const one = k.used_by.filter((u) => u.scope === "repo").length;
    const more = k.used_by.filter((u) => u.scope !== "repo").map(useText);
    return [...more, ...(one ? [count(one)] : [])].join(", ");
  };
  /** Whether it works, as one word and its tone. */
  const health = (k: Key): [string, string] => {
    if (!k.there) return ["Its file is gone", "key-warn"];
    if (k.takes === false) return ["No longer accepted", "key-warn"];
    if (k.takes) return ["Works", "key-ok"];
    return ["", ""];
  };

  const OwnerRow = (p: { o: Owner }) => {
    const o = () => p.o;
    const shut = () => !o().key || o().tried.length > 0;
    return (
      <div class="key-row">
        <Icon
          name={shut() ? "warning" : "check"}
          size={14}
          class={shut() ? "key-warn" : "key-ok"}
        />
        <div class="key-main">
          <div class="key-line">
            <span class="strong truncate">{o().owner}</span>
            <span
              class="meta"
              title={o()
                .repos.map((r) => r.repo)
                .join("\n")}
            >
              {count(o().repos.length)}
              {o().server === "github.com" ? "" : ` on ${o().server}`}
            </span>
          </div>
          <Show
            when={shut()}
            fallback={
              <div class="fg2">
                Opened as <span class="strong">{o().key?.name}</span>
                {o().ssh ? ". Git itself goes over SSH." : ""}
              </div>
            }
          >
            <div class="fg2">
              <Show when={o().tried.length} fallback="Not signed in.">
                <For each={o().tried}>
                  {(t) => (
                    <div>
                      <span class="strong">{nameOf(t.key)}</span>{" "}
                      <span class="meta">{KINDS[t.key.kind]}</span> {whyText(t)}.
                    </div>
                  )}
                </For>
              </Show>
              <Show when={o().tried.some((t) => t.why === "unseen")}>
                <div class="fg3">
                  Either the account does not belong to {o().owner}, or {o().owner} has not allowed
                  the key yet. GitHub does not say which.
                </div>
              </Show>
            </div>
          </Show>
        </div>
        <Show
          when={shut()}
          fallback={
            <button
              type="button"
              class="btn ghost sm"
              onClick={() =>
                pickOwnerKey(o(), list.latest?.keys ?? [], list.latest?.bindings ?? [])
              }
            >
              Change…
            </button>
          }
        >
          <button
            type="button"
            class="btn primary sm"
            onClick={() =>
              o().tried.length ? openFix(o(), lookAgain) : setAdding({ server: o().server })
            }
          >
            {o().tried.length ? "Fix…" : "Sign in"}
          </button>
        </Show>
      </div>
    );
  };

  return (
    <div class="keylist">
      <Show when={list.error}>
        <div class="prefs-empty">
          The accounts could not be read: {String(list.error?.message)}.{" "}
          <button type="button" class="log-ref" onClick={() => void refetch()}>
            Try again
          </button>
        </div>
      </Show>
      <Show when={asked()} keyed>
        {(a) => (
          <section class="keys-add" aria-label={a.renew ? "Renew a key" : "Sign in"}>
            <h3>{a.renew ? `Renew ${a.renew.name}` : "Sign in"}</h3>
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

      <Show when={ws()?.root}>
        <section>
          <div class="keys-org">
            <h3 class="grow">Repositories of this workspace</h3>
            <button type="button" class="btn ghost sm" disabled={here.loading} onClick={lookAgain}>
              {here.loading ? "Looking…" : "Look again"}
            </button>
          </div>
          <For
            each={owners()}
            fallback={
              <div class="prefs-empty">
                {here.error
                  ? `This could not be read: ${String(here.error?.message)}`
                  : here.loading
                    ? "Asking which account opens them…"
                    : "No repository here has a server."}
              </div>
            }
          >
            {(o) => <OwnerRow o={o} />}
          </For>
        </section>
      </Show>

      <For each={list.latest?.orgs.length ? list.latest.orgs : [{ id: "", name: "" }]}>
        {(o, n) => {
          const several = () => (list.latest?.orgs.length ?? 0) > 1;
          const mine = () => (list.latest?.keys ?? []).filter((k) => k.org === o.id);
          return (
            <section>
              <div class="keys-org">
                <h3 class="grow">{several() ? o.name : "Accounts and keys"}</h3>
                <Show when={several()}>
                  <Rename id={o.id} name={o.name} />
                  <Show when={!mine().length}>
                    <button
                      type="button"
                      class="btn ghost sm"
                      onClick={() => void run(() => call("access.org.remove", { id: o.id }))}
                    >
                      Remove
                    </button>
                  </Show>
                </Show>
                <Show when={n() === 0 && !asked()}>
                  <button type="button" class="btn sm" onClick={() => setAdding({})}>
                    Add an account…
                  </button>
                </Show>
              </div>
              <For
                each={mine()}
                fallback={
                  <div class="prefs-empty">
                    {list.latest ? "None yet." : list.error ? "" : "Reading…"}
                  </div>
                }
              >
                {(k) => {
                  const end = endText(k.expires);
                  return (
                    <div class="key-row">
                      <Icon name={k.kind === "ssh" ? "terminal" : "lock"} size={14} class="fg3" />
                      <div class="key-main">
                        <div class="key-line">
                          <span class="strong truncate">{nameOf(k)}</span>
                          <span class="meta">
                            {KINDS[k.kind]} on {k.server}
                          </span>
                          <span class={health(k)[1]}>{health(k)[0]}</span>
                          <Show when={end}>
                            {(e) => <span class={e().soon ? "key-warn" : "meta"}>{e().text}</span>}
                          </Show>
                          <Show when={k.limit && k.limit.remaining * 5 < k.limit.limit && k.limit}>
                            {(l) => (
                              <span class="key-warn">
                                {l().remaining} requests left until{" "}
                                {new Date(l().reset * 1000).toLocaleTimeString([], {
                                  hour: "2-digit",
                                  minute: "2-digit",
                                })}
                              </span>
                            )}
                          </Show>
                        </div>
                        <div class="fg2 truncate" title={k.used_by.map(useText).join("\n")}>
                          {k.used_by.length
                            ? `Used for ${usedFor(k)}`
                            : "Not used for anything yet"}
                          <span class="fg3" title={rightsText(k)}>
                            {" "}
                            · Rights: {rightsText(k)}
                          </span>
                        </div>
                      </div>
                      <Show when={k.takes === false && k.kind !== "ssh"}>
                        <button
                          type="button"
                          class="btn sm"
                          onClick={() => setAdding({ renew: k })}
                        >
                          Renew…
                        </button>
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

      <Show when={ruled().length}>
        <section>
          <div class="keys-org">
            <h3>Rules you set</h3>
          </div>
          <For each={ruled()}>
            {(b: Binding) => (
              <div class="key-row slim">
                <span class="grow truncate">
                  {useText(b)} <span class="meta">{b.server}</span>
                </span>
                <span class="truncate">always {keyName(b.key)}</span>
                <button
                  type="button"
                  class="fbox-btn"
                  aria-label={`Forget this for ${useText(b)}`}
                  title="Forget it: the account is looked for again"
                  onClick={() => void run(() => call("access.unbind", { ...b }))}
                >
                  <Icon name="close" size={12} />
                </button>
              </div>
            )}
          </For>
        </section>
      </Show>
      <p class="fg3">
        A repository finds its account by itself. Keys stay in the system keychain and only go to
        their own server.
      </p>
    </div>
  );
}
