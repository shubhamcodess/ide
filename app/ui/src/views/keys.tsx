/** Settings, Accounts: the accounts, the Git identities, and which organisation takes which. */
import { createEffect, createMemo, createSignal, For, Show, untrack } from "solid-js";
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
  type Org,
  type Owner,
  openFix,
  type Refusal,
  refused,
  rightsText,
  setKeysAsk,
  type Use,
  unlockKey,
  useFor,
  useText,
  whyText,
} from "../core/access";
import {
  type Identity,
  idTick,
  movedOwners,
  nameAsk,
  readIdentities,
  setIdTick,
  setNameAsk,
} from "../core/identity";
import { ws } from "../core/layout";
import { cleanMenu, type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { repoRoots } from "../core/pulls";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { takeName } from "../core/whoMenu";
import { Icon } from "../kit/icons";
import { Group } from "./agentParts";
import { Choice } from "./Choice";
import {
  CommitsAs,
  giveIdentity,
  IdentityForm,
  IdentityList,
  identityOf,
  MIXED,
} from "./identities";
import { OrgForm, type Source } from "./orgForm";
import { OrgRepos } from "./orgRepos";
import { SignIn } from "./signin";
import "./toolsPage.css";
import "./agentsPage.css";
import "./keysPage.css";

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

  const check = (k: Key) =>
    run(async () => {
      const r = await call<Refusal | { key: Key }>("access.key.check", { id: k.id }, 300_000);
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
      ...(named().length
        ? [
            {
              label: "Opens the repositories of",
              items: [...named(), BASE].map((o) => ({
                label: o.name || "Any that has no account of its own",
                checked: k.org === o.id,
                run: () => {
                  if (k.org !== o.id)
                    void run(() => call("access.key.edit", { id: k.id, org: o.id }));
                },
              })),
            },
          ]
        : []),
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
      "-",
      { label: "Remove…", danger: true, run: () => void remove(k) },
    ]);
  const [form, setForm] = createSignal<{ org?: Org } | null>(null);
  const [names] = createRead(idTick, readIdentities);
  const [naming, setNaming] = createSignal<{
    identity?: Identity;
    /** Not called `then`: an object with that is taken for a promise. */
    after?: (id: string) => void;
    /** The project it is for. */
    root?: string;
  } | null>(null);
  // A project's menu asked for a new name: once it is saved, that project takes it.
  createEffect(() => {
    const root = nameAsk();
    if (!root) return;
    untrack(() => {
      setNameAsk("");
      setNaming({ after: (id) => void takeName(root, id), root });
    });
  });
  const rootsOf = (ids: string[]) =>
    owners()
      .filter((o) => ids.includes(sourceId(o)))
      .flatMap((o) => o.repos.map((r) => r.root));
  /** An organisation's identity goes along with the owners it takes in or gives away. */
  const follow = async (before: string[], after: string[], was: string, id: string) => {
    const m = movedOwners(before, after, names.latest?.rules ?? []);
    try {
      for (const value of m.forget) await call("git.rule.remove", { scope: "org", value });
      if (m.forget.length) setIdTick(idTick() + 1);
      const fresh = after.filter((o) => !before.includes(o));
      // Nothing to say where nothing was chosen; owners that differ stay as they are.
      if (id === MIXED || (id === was && (!id || !fresh.length)) || !after.length) return;
      const take = id === was ? fresh : after;
      await giveIdentity(take, id, rootsOf(take), names.latest?.identities ?? []);
    } catch (e) {
      failed(e);
    }
  };
  const keys = () => list.latest?.keys ?? [];
  const orgs = () => list.latest?.orgs ?? [];
  const bindings = () => list.latest?.bindings ?? [];
  const keyName = (id: string) => keys().find((k) => k.id === id)?.name ?? id;
  const sourceId = (o: Owner) => `${o.server}/${o.owner}`.toLowerCase();
  const sources = createMemo(() => {
    const all = new Map<string, Source>();
    for (const o of owners()) {
      const id = sourceId(o);
      const at = all.get(id) ?? { id, server: o.server, owner: o.owner, repos: 0 };
      all.set(id, { ...at, repos: at.repos + o.repos.length });
    }
    return [...all.values()].sort((a, b) => a.id.localeCompare(b.id));
  });
  /** The person's own rules that no row above shows. */
  const ruled = () =>
    bindings().filter(
      (b) =>
        b.by === "you" &&
        !(b.scope === "owner" && sources().some((s) => s.id === `${b.server}/${b.value}`)),
    );
  const named = () => orgs().filter((o) => o.id !== "default");
  const count = (n: number) => `${n} ${n === 1 ? "repository" : "repositories"}`;
  /** Whether it works, in a word or two, and its tone. */
  const health = (k: Key): [string, string] => {
    if (!k.there) return ["Its file is gone", "key-warn"];
    if (k.locked) return ["Locked in the keychain", "key-warn"];
    if (k.takes === false) return ["No longer accepted", "key-warn"];
    if (k.takes) return ["Works", "key-ok"];
    return ["", ""];
  };
  const removeOrg = (o: Org) =>
    openPicker({
      title: `Remove ${o.name}?`,
      placeholder: "Its accounts stay signed in",
      items: () => [
        {
          id: "go",
          label: `Remove ${o.name}`,
          description: "accounts and repositories stay",
          icon: "trash" as const,
          run: () => {
            setForm(null);
            void run(() => call("access.org.remove", { id: o.id }));
          },
        },
      ],
    });

  const OwnerRow = (p: { o: Owner }) => {
    const o = () => p.o;
    const shut = () => !o().key || o().tried.length > 0;
    const fits = () => keys().filter((k) => k.server === o().server && k.kind !== "ssh");
    const chosen = () =>
      bindings().find(
        (b) =>
          b.scope === "owner" &&
          b.way === "https" &&
          b.server === o().server &&
          b.value === o().owner.toLowerCase(),
      )?.key ?? "";
    const auto = () => {
      const k = o().key;
      return k && !chosen() ? `Automatic: ${nameOf(k)}` : "Automatic";
    };
    return (
      <div class="acc-owner">
        <Icon
          name={shut() ? "warning" : "check"}
          size={14}
          class={shut() ? "key-warn" : "key-ok"}
        />
        <div class="acc-main">
          <div class="acc-text">
            <span class="truncate">{o().owner}</span>
            <span
              class="meta"
              title={o()
                .repos.map((r) => r.repo)
                .join("\n")}
            >
              {count(o().repos.length)} · {o().server}
              {o().ssh ? " · git itself uses SSH" : ""}
            </span>
          </div>
          <Show when={shut()}>
            <div class="fg2">
              <Show when={o().tried.length} fallback={`No account for ${o().server} yet.`}>
                <For each={o().tried}>
                  {(t) => (
                    <div>
                      <span class="strong">{nameOf(t.key)}</span> {whyText(t)}.
                    </div>
                  )}
                </For>
              </Show>
            </div>
          </Show>
        </div>
        <Show when={fits().length}>
          <div class="acc-pick" title="The account that opens them">
            <Choice
              label={`Account for ${o().owner}`}
              value={chosen()}
              options={[
                { value: "", label: auto() },
                ...fits().map((k) => ({ value: k.id, label: nameOf(k), meta: KINDS[k.kind] })),
              ]}
              choose={(id) => void useFor(o(), id || null, bindings())}
            />
          </div>
        </Show>
        <Show when={shut()}>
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

  /** Whose repositories it opens, once there are organisations. */
  const opens = (k: Key) => {
    if (!named().length) return "";
    const org = named().find((o) => o.id === k.org);
    return org ? `for ${org.name}` : "for any repository";
  };
  const KeyRow = (p: { k: Key }) => {
    const k = () => p.k;
    return (
      <div class="tools-row acc-line">
        <Icon name={k().kind === "ssh" ? "terminal" : "lock"} size={14} class="fg3" />
        <div class="acc-main">
          <div class="acc-text">
            <span class="truncate" title={`Rights: ${rightsText(k())}`}>
              {nameOf(k())}
            </span>
            <span class={health(k())[1]}>{health(k())[0]}</span>
          </div>
          <div class="meta">
            {KINDS[k().kind]} · {k().server}
            {opens(k()) ? ` · ${opens(k())}` : ""}
            <Show when={endText(k().expires)}>
              {(e) => (
                <>
                  {" · "}
                  <span classList={{ "key-warn": e().soon }}>{e().text}</span>
                </>
              )}
            </Show>
          </div>
          <Show
            when={(() => {
              const l = k().limit;
              return l && l.remaining * 5 < l.limit ? l : null;
            })()}
          >
            {(l) => (
              <div class="key-warn">
                {l().remaining} requests left until{" "}
                {new Date(l().reset * 1000).toLocaleTimeString([], {
                  hour: "2-digit",
                  minute: "2-digit",
                })}
              </div>
            )}
          </Show>
          <Show when={k().locked}>
            <div class="fg2">
              The system wants your keychain password before it gives this key. If it takes none you
              know, choose Renew, or remove the account and add it again.
            </div>
          </Show>
        </div>
        <Show when={k().locked}>
          <button type="button" class="btn sm" onClick={() => void unlockKey(k())}>
            Unlock…
          </button>
        </Show>
        <Show when={(k().locked || k().takes === false) && k().kind !== "ssh"}>
          <button type="button" class="btn sm" onClick={() => setAdding({ renew: k() })}>
            Renew…
          </button>
        </Show>
        <button
          type="button"
          class="fbox-btn"
          aria-label={`Actions for ${nameOf(k())}`}
          title="Actions"
          onClick={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            openContextMenu(box.left, box.bottom + 2, menu(k()));
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </div>
    );
  };

  const ownOf = (org: Org) => owners().filter((o) => (o.org ?? "default") === org.id);
  const shut = (o: Owner) => !o.key || o.tried.length > 0;
  /** Open by itself when something is to be done there, or when it is short. */
  const [folds, setFolds] = createSignal<Record<string, boolean>>({});
  const unfolded = (org: Org) => {
    const own = ownOf(org);
    const n = own.reduce((sum, o) => sum + o.repos.length, 0);
    return folds()[org.id] ?? (own.some(shut) || (n > 0 && n <= 5 && named().length < 4));
  };
  const reveal = (el: HTMLElement) => queueMicrotask(() => el.scrollIntoView({ block: "nearest" }));

  const OrgRow = (p: { org: Org }) => {
    const base = () => p.org.id === "default";
    const own = () => ownOf(p.org);
    const repos = () => own().flatMap((o) => o.repos);
    const bad = () => own().filter(shut).length;
    const label = () =>
      !base() ? p.org.name : named().length ? "Everything else" : "All repositories";
    const says = () => {
      if (!ws()?.root) return "Open a folder to see its repositories";
      if (here.error) return `They could not be read: ${String(here.error?.message)}`;
      if (!repos().length)
        return here.loading
          ? "Asking which account opens them…"
          : "No repository in the open folder";
      return `${count(repos().length)} here${own().length > 1 ? `, of ${own().length} owners` : ""}`;
    };
    return (
      <>
        <div class="tools-row acc-line">
          <button
            type="button"
            class="acc-fold"
            aria-expanded={!!own().length && unfolded(p.org)}
            disabled={!own().length}
            onClick={() => setFolds({ ...folds(), [p.org.id]: !unfolded(p.org) })}
          >
            <Icon name="chevron" size={12} />
            <span class="acc-main">
              <span class="acc-text">
                <span class="strong truncate">{label()}</span>
                <Show when={bad()}>
                  <span class="key-warn">
                    {bad() === 1 ? "1 owner needs" : `${bad()} owners need`} an account
                  </span>
                </Show>
              </span>
              <span class="meta truncate">{says()}</span>
            </span>
          </button>
          <Show
            when={names.latest && (base() || p.org.owners.length)}
            fallback={
              <Show when={names.latest}>
                <button type="button" class="btn sm" onClick={() => setForm({ org: p.org })}>
                  Choose its repositories…
                </button>
              </Show>
            }
          >
            <span class="meta">Git identity</span>
            <CommitsAs
              org={base() ? undefined : p.org}
              identities={names.latest?.identities ?? []}
              rules={names.latest?.rules ?? []}
              roots={repos().map((r) => r.root)}
              onNew={(after) => setNaming({ after })}
            />
          </Show>
          <button
            type="button"
            class="fbox-btn"
            aria-label={`Actions for ${label()}`}
            title="Actions"
            onClick={(e) => {
              const box = e.currentTarget.getBoundingClientRect();
              openContextMenu(
                box.left,
                box.bottom + 2,
                cleanMenu([
                  ...(base() ? [] : [{ label: "Edit…", run: () => setForm({ org: p.org }) }]),
                  { label: "Add an account…", run: () => setAdding({ org: p.org.id }) },
                  "-",
                  ...(base()
                    ? []
                    : [{ label: "Remove…", danger: true, run: () => removeOrg(p.org) }]),
                ]),
              );
            }}
          >
            <Icon name="more" size={14} />
          </button>
        </div>
        <Show when={own().length && unfolded(p.org)}>
          <div class="acc-body">
            <h4>Account that opens them</h4>
            <For each={own()}>{(o) => <OwnerRow o={o} />}</For>
            <h4>Git identity of each repository</h4>
            <OrgRepos repos={repos()} identities={names.latest?.identities ?? []} />
          </div>
        </Show>
      </>
    );
  };

  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">Set up once; each repository then takes what is chosen for it.</p>
        <Show when={ws()?.root}>
          <button type="button" class="btn ghost sm" disabled={here.loading} onClick={lookAgain}>
            {here.loading ? "Looking…" : "Look again"}
          </button>
        </Show>
      </div>
      <Group
        title="Accounts"
        says="Sign-ins to GitHub and other servers. They decide what you can open and push."
        end={
          <button type="button" class="btn sm" disabled={!!asked()} onClick={() => setAdding({})}>
            <Icon name="plus" size={12} /> Add an account
          </button>
        }
      >
        <Show when={list.error}>
          <div class="acc-none">
            The accounts could not be read: {String(list.error?.message)}.{" "}
            <button type="button" class="log-ref" onClick={() => void refetch()}>
              Try again
            </button>
          </div>
        </Show>
        <For
          each={keys()}
          fallback={
            <Show when={!list.error}>
              <div class="acc-none">
                {list.latest ? "None yet. Add one to open private repositories." : "Reading…"}
              </div>
            </Show>
          }
        >
          {(k) => <KeyRow k={k} />}
        </For>
        <Show when={asked()} keyed>
          {(a) => (
            <section class="acc-form" aria-label={a.renew ? "Renew a key" : "Sign in"} ref={reveal}>
              <h4>{a.renew ? `Renew ${nameOf(a.renew)}` : "Add an account"}</h4>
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
      </Group>
      <Group
        title="Git identities"
        says="The name and e-mail written on your commits. Only text: nothing is signed in."
        end={
          <button type="button" class="btn sm" disabled={!!naming()} onClick={() => setNaming({})}>
            <Icon name="plus" size={12} /> Add an identity
          </button>
        }
      >
        <IdentityList
          identities={names.latest?.identities ?? []}
          rules={names.latest?.rules ?? []}
          orgs={named()}
          onEdit={(identity) => setNaming({ identity })}
        />
        <Show when={naming()} keyed>
          {(n) => (
            <section class="acc-form" aria-label="Git identity" ref={reveal}>
              <h4>{n.identity ? "Edit the identity" : "New identity"}</h4>
              <IdentityForm
                identity={n.identity}
                identities={names.latest?.identities ?? []}
                root={n.root ?? owners()[0]?.repos[0]?.root}
                onDone={(id) => {
                  setNaming(null);
                  n.after?.(id);
                }}
                onCancel={() => setNaming(null)}
              />
            </section>
          )}
        </Show>
      </Group>
      <Group
        title="Organisations and repositories"
        says="Which account opens a company's repositories, and which identity its commits get."
        end={
          <button
            type="button"
            class="btn sm"
            disabled={!list.latest || !!form() || (!!ws()?.root && !here.latest && here.loading)}
            onClick={() => setForm({})}
          >
            <Icon name="plus" size={12} /> New organisation
          </button>
        }
      >
        <Show when={form()} keyed>
          {(f) => {
            const was = f.org ? identityOf(f.org, names.latest?.rules ?? []) : "";
            return (
              <section class="acc-form" aria-label="Organisation" ref={reveal}>
                <h4>{f.org ? f.org.name : "New organisation"}</h4>
                <OrgForm
                  org={f.org}
                  orgs={orgs()}
                  keys={keys()}
                  sources={sources()}
                  identities={names.latest?.identities ?? []}
                  identity={was}
                  onDone={(name, after, id) => {
                    setForm(null);
                    void follow(f.org?.owners ?? [], after, was, id);
                    keysChanged();
                    say(`${name} is saved.`);
                  }}
                  onCancel={() => setForm(null)}
                  onRemove={f.org ? () => removeOrg(f.org as Org) : undefined}
                />
              </section>
            );
          }}
        </Show>
        <For each={[...named(), orgs().find((o) => o.id === "default") ?? BASE]}>
          {(o) => <OrgRow org={o} />}
        </For>
      </Group>
      <Show when={ruled().length}>
        <Group title="Other rules you set">
          <For each={ruled()}>
            {(b: Binding) => (
              <div class="tools-row">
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
        </Group>
      </Show>
    </div>
  );
}

/** Before anything was added there is no organisation at all. */
const BASE: Org = { id: "default", name: "", owners: [] };
