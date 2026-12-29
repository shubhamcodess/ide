/**
 * Repositories: everything the person's GitHub sign-in can see, filtered as
 * they type, and cloned into an organisation, several at once.
 */

import { createMemo, createSignal, For, onMount, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { failed, isRefusal, refused } from "../core/access";
import {
  ago,
  type CatalogRepo,
  filterCatalog,
  loadSpaces,
  openSpace,
  type Source,
  type Space,
  spaces,
} from "../core/estate";
import { openFolder, state, ws } from "../core/layout";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import {
  clone,
  clones,
  closedBefore,
  type Org,
  orgHere,
  setSheet,
  takesProjects,
  tidy,
} from "../core/places";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { has } from "../core/wild";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";
import { SignIn } from "./signin";

interface Job {
  state: "waiting" | "working" | "ready" | "choose" | "failed";
  text?: string;
  other?: string;
}
interface Opened {
  action: string;
  path?: string;
  existing?: { ws: string };
}

/** Opens an organisation, whichever way it is kept. */
const show = (o: Org) =>
  o.space ? openSpace({ id: o.space, name: o.name, root: o.root }) : openFolder(o.root);

const ROW = 30;
/** Clones at a time: the network, not the machine, is the limit. */
const AT_ONCE = 3;

/** Picks where repositories go: an open organisation, one from before, or a new one. */
export function pickPlace(done: (o: Org) => void) {
  openPicker({
    title: "Put them into",
    placeholder: "Organisation",
    items: () => {
      const open: Org[] = state.workspaces.flatMap((w) =>
        w.root && !(w.id === ws()?.id && !takesProjects())
          ? [{ name: w.name, root: w.root, space: w.space }]
          : [],
      );
      const kept: Org[] = spaces()
        .filter((s) => !open.some((o) => o.space === s.id))
        .map((s) => ({ name: s.name, root: s.root, space: s.id }));
      const all = [...open, ...kept];
      const before = closedBefore()
        .filter((b) => !all.some((o) => o.root === b.root))
        .map((b): Org => ({ name: b.name, root: b.root }));
      return [
        ...[...all, ...before].map((o) => ({
          id: o.root,
          label: o.name,
          description: tidy(o.root),
          run: () => done(o),
        })),
        {
          id: "new",
          label: "New organisation…",
          run: () => queueMicrotask(() => setSheet({ kind: "new", after: done })),
        },
      ];
    },
  });
}

export function Catalog() {
  const [sources, { refetch: again }] = createRead(() =>
    call<{ sources: Source[]; cli: boolean }>("catalog.source.list", {}),
  );
  const ready = () => sources()?.sources.some((s) => s.signed_in);
  const [repos, { refetch }] = createRead(
    () => (ready() ? true : null),
    async () => (await call<{ repos: CatalogRepo[] }>("catalog.list", { limit: 5000 })).repos,
  );
  const [text, setText] = createSignal("");
  const [owner, setOwner] = createSignal<string | null>(null);
  const [language, setLanguage] = createSignal<string | null>(null);
  const [archived, setArchived] = createSignal(false);
  const shown = createMemo(() =>
    filterCatalog(repos() ?? [], {
      text: text(),
      owner: owner(),
      language: language(),
      archived: archived(),
    }),
  );
  const [ticked, setTicked] = createSignal<ReadonlySet<string>>(new Set<string>());
  const [jobs, setJobs] = createStore<Record<string, Job>>({});
  const [target, setTarget] = createSignal<Org | null>(orgHere());
  const [branch, setBranch] = createSignal("");
  const [syncing, setSyncing] = createSignal(false);

  onMount(() => {
    void loadSpaces().catch(() => {});
  });

  const tick = (r: CatalogRepo) => {
    const next = new Set(ticked());
    if (!next.delete(r.full_name)) next.add(r.full_name);
    setTicked(next);
  };
  const sync = async () => {
    setSyncing(true);
    try {
      await call("catalog.sync", {}, 180_000);
      await refetch();
    } catch (e) {
      notify({ kind: "error", text: `Could not refresh: ${e instanceof Error ? e.message : e}` });
    } finally {
      setSyncing(false);
    }
  };
  const choose = (
    title: string,
    values: () => string[],
    set: (v: string | null) => void,
    all: string,
  ) =>
    openPicker({
      title,
      placeholder: title,
      items: (q) => [
        { id: "", label: all, run: () => set(null) },
        ...values()
          .filter((v) => has(v.toLowerCase(), q.toLowerCase()))
          .map((v) => ({ id: v, label: v, run: () => set(v) })),
      ],
    });
  const distinct = (of: (r: CatalogRepo) => string | null) => () =>
    [...new Set((repos() ?? []).map(of).filter((v): v is string => !!v))].sort((a, b) =>
      a.localeCompare(b),
    );

  /** One repository into the organisation; a workspace of the daemon has the choice of §8.3. */
  const open = async (repo: string, into: Org, mode?: "new") => {
    setJobs(repo, { state: "working", text: "Getting it…" });
    if (!into.space) {
      const here = await clone(into, repo, branch().trim() || undefined);
      const why = clones().find((c) => c.into === into.root && c.url === repo)?.failed;
      setJobs(
        repo,
        here ? { state: "ready", text: "ready" } : { state: "failed", text: why ?? "not cloned" },
      );
      return;
    }
    try {
      const r = await call<Opened>(
        "repo.open",
        { ws: into.space, repo, ...(branch().trim() ? { branch: branch().trim() } : {}), mode },
        1_800_000,
      );
      if (isRefusal(r)) {
        setJobs(repo, { state: "failed", text: r.message });
        refused(r, {}, () => void open(repo, into, mode));
      } else if (r.action === "choose") setJobs(repo, { state: "choose", other: r.existing?.ws });
      else
        setJobs(repo, {
          state: "ready",
          text: r.action === "needs_attention" ? "here, with changes of yours" : "ready",
        });
    } catch (e) {
      setJobs(repo, { state: "failed", text: e instanceof Error ? e.message : String(e) });
    }
  };
  const openAll = async (into: Org) => {
    const queue = [...ticked()];
    for (const r of queue) setJobs(r, { state: "waiting" });
    setTicked(new Set<string>());
    const worker = async () => {
      for (let r = queue.shift(); r; r = queue.shift()) await open(r, into);
    };
    await Promise.all(Array.from({ length: AT_ONCE }, worker));
    if (into.space) await loadSpaces();
    const bad = Object.values(jobs).filter((j) => j.state === "failed").length;
    notify({
      kind: bad ? "error" : "success",
      text: bad
        ? `${bad} could not be cloned; the rest are in ${into.name}.`
        : `Ready in ${into.name}.`,
      actions:
        ws()?.root === into.root
          ? undefined
          : [{ label: `Open ${into.name}`, run: () => show(into) }],
    });
  };
  /** Service groups: repositories that go together, ticked in one go. */
  const groups = async () => {
    const list = await call<{ name: string; repos: { repo: string }[] }[]>("group.list", {}).catch(
      () => [],
    );
    const chosen = [...ticked()];
    openPicker({
      title: "Groups",
      placeholder: chosen.length > 1 ? "A group, or a name to save the ticked ones" : "Group",
      items: (q) => {
        const name = q.trim();
        const rows = list
          .filter((g) => g.name.toLowerCase().includes(name.toLowerCase()))
          .flatMap((g) => [
            {
              id: g.name,
              label: g.name,
              description: `tick its ${g.repos.length} repositories`,
              run: () => setTicked(new Set([...ticked(), ...g.repos.map((r) => r.repo)])),
            },
            {
              id: `forget:${g.name}`,
              label: `Forget ${g.name}`,
              description: "the repositories stay",
              run: () => void call("group.delete", { name: g.name }).catch(() => {}),
            },
          ]);
        if (!name || chosen.length < 2) return rows;
        return [
          ...rows,
          {
            id: "save",
            label: `Save the ${chosen.length} ticked as “${name}”`,
            run: () =>
              void call("group.save", { name, repos: chosen })
                .then(() => notify({ kind: "success", text: `Saved the group ${name}.` }))
                .catch((e: Error) => notify({ kind: "error", text: e.message })),
          },
        ];
      },
    });
  };
  const start = () => {
    const into = target();
    if (into) void openAll(into);
    else
      pickPlace((o) => {
        setTarget(o);
        void openAll(o);
      });
  };
  const pin = async (r: CatalogRepo) => {
    await call(r.pinned ? "catalog.unpin" : "catalog.pin", { repo: r.full_name }).catch(() => {});
    await refetch();
  };

  return (
    <div class="home">
      <Show
        when={sources.state !== "pending"}
        fallback={<div class="view-empty">Loading repositories…</div>}
      >
        <Show
          when={ready()}
          fallback={
            <div class="home-narrow">
              <h2 class="home-title">Connect GitHub</h2>
              <p class="fg2">
                Every repository you can see is listed here. Nothing is cloned until you choose it.
              </p>
              <SignIn
                noSsh
                onDone={async (k) => {
                  await call("catalog.sync", { source: k.id }, 180_000).catch((e) => failed(e));
                  await again();
                }}
              />
            </div>
          }
        >
          <div class="prefs-bar">
            <Icon name="search" size={14} />
            <input
              class="prefs-search"
              placeholder="Filter by name, topic or tag"
              value={text()}
              onInput={(e) => setText(e.currentTarget.value)}
            />
            <button
              type="button"
              class="btn sm"
              classList={{ on: !!owner() }}
              onClick={() =>
                choose(
                  "Owner",
                  distinct((r) => r.owner),
                  setOwner,
                  "All owners",
                )
              }
            >
              {owner() ?? "Owner"}
              <Icon name="chevron" size={12} />
            </button>
            <button
              type="button"
              class="btn sm"
              classList={{ on: !!language() }}
              onClick={() =>
                choose(
                  "Language",
                  distinct((r) => r.language),
                  setLanguage,
                  "All languages",
                )
              }
            >
              {language() ?? "Language"}
              <Icon name="chevron" size={12} />
            </button>
            <button
              type="button"
              class="btn sm"
              classList={{ on: archived() }}
              aria-pressed={archived()}
              onClick={() => setArchived(!archived())}
            >
              Archived
            </button>
            <span class="meta num">
              {shown().length} of {repos()?.length ?? 0}
            </span>
            <button type="button" class="btn sm" onClick={() => void groups()}>
              Groups
            </button>
            <button type="button" class="btn sm" disabled={syncing()} onClick={() => void sync()}>
              {syncing() ? "Refreshing…" : "Refresh"}
            </button>
          </div>
          <Show
            when={shown().length}
            fallback={
              <div class="view-empty">
                {repos.loading ? "Loading repositories…" : "No repository matches."}
              </div>
            }
          >
            <VirtualList items={shown()} rowHeight={ROW} role="list" label="Repositories">
              {(r) => (
                <div class="row cat-row" style={{ height: `${ROW}px` }}>
                  <label class="cat-name">
                    <input
                      type="checkbox"
                      checked={ticked().has(r.full_name)}
                      onChange={() => tick(r)}
                    />
                    <span class="truncate">
                      <span class="fg3">{r.owner}/</span>
                      {r.name}
                    </span>
                  </label>
                  <span class="meta cat-lang truncate">{r.language ?? ""}</span>
                  <span class="meta cat-state truncate">
                    <JobState
                      job={jobs[r.full_name]}
                      repo={r}
                      onCopy={() => {
                        const into = target();
                        if (into) void open(r.full_name, into, "new");
                      }}
                    />
                  </span>
                  <span class="meta num cat-when">{ago(r.pushed_at)}</span>
                  <button
                    type="button"
                    class="btn ghost sm"
                    aria-pressed={r.pinned}
                    onClick={() => void pin(r)}
                  >
                    {r.pinned ? "Unpin" : "Pin"}
                  </button>
                </div>
              )}
            </VirtualList>
          </Show>
          <div class="home-foot">
            <span class="grow meta">
              {ticked().size ? `${ticked().size} chosen` : "Tick the repositories you work on"}
            </span>
            <input
              class="input cat-branch"
              placeholder="Default branch"
              aria-label="Branch"
              value={branch()}
              spellcheck={false}
              onInput={(e) => setBranch(e.currentTarget.value)}
            />
            <button type="button" class="btn" onClick={() => pickPlace(setTarget)}>
              {target() ? `Into ${target()?.name}` : "Choose where"}
              <Icon name="chevron" size={12} />
            </button>
            <button type="button" class="btn primary" disabled={!ticked().size} onClick={start}>
              Clone
            </button>
          </div>
        </Show>
      </Show>
    </div>
  );
}

function JobState(props: { job?: Job; repo: CatalogRepo; onCopy: () => void }) {
  const other = () => spaces().find((s) => s.id === props.job?.other);
  return (
    <Show when={props.job} fallback={props.repo.cloned ? "on this computer" : ""}>
      {(j) => (
        <>
          <Show when={j().state === "working"}>
            <span class="busy-ring" aria-hidden="true" />{" "}
          </Show>
          <Show
            when={j().state === "choose"}
            fallback={
              <span
                classList={{ "s-danger": j().state === "failed", "s-ok": j().state === "ready" }}
                title={j().text}
              >
                {j().text ?? "waiting"}
              </span>
            }
          >
            <span>In {other()?.name ?? "another place"}: </span>
            <button type="button" class="hc-link" onClick={props.onCopy}>
              second copy here
            </button>
            <For each={other() ? [other() as Space] : []}>
              {(s) => (
                <>
                  {" or "}
                  <button type="button" class="hc-link" onClick={() => openSpace(s)}>
                    go there
                  </button>
                </>
              )}
            </For>
          </Show>
        </>
      )}
    </Show>
  );
}
