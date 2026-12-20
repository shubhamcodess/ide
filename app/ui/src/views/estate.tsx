/**
 * Home (Estate): every workspace with its repositories and what each needs:
 * changes, commits to push, how far behind, stashes, the last fetch.
 */
import { createMemo, createResource, createSignal, For, onMount, Show } from "solid-js";
import { runCommand } from "../core/commands";
import {
  ago,
  type Checkout,
  loadSpaces,
  needs,
  openSpace,
  type RepoState,
  spaces,
} from "../core/estate";
import { closeWorkspace, state, switchWorkspace, ws } from "../core/layout";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { Icon } from "../kit/icons";

interface Entry {
  key: string;
  name: string;
  root: string;
  /** The daemon's workspace; none for a plain folder. */
  space?: string;
  /** The open one here, if it has been opened. */
  open?: string;
}

const gb = (mb: number) => `${(mb / 1024).toFixed(1)} GB`;

function Machine() {
  const [info] = createResource(async () => {
    const [lsp, run] = await Promise.all([
      call<{ servers: unknown[] }>("lsp.status", {}).catch(() => ({ servers: [] })),
      call<{
        runs: unknown[];
        governor?: { used_mb: number; physical_mb: number };
      }>("run.list", {}).catch(() => ({ runs: [], governor: undefined })),
    ]);
    return { servers: lsp.servers.length, runs: run.runs.length, memory: run.governor };
  });
  return (
    <Show when={info()}>
      {(i) => (
        <span class="meta num">
          {i().servers} language {i().servers === 1 ? "server" : "servers"} · {i().runs} running
          {i().memory?.used_mb
            ? ` · ${gb(i().memory?.used_mb ?? 0)} of ${gb(i().memory?.physical_mb ?? 0)} in use by them`
            : ""}
        </span>
      )}
    </Show>
  );
}

/** Takes a checkout away; the daemon refuses while it holds work, then the person decides. */
function remove(space: string, repo: string, c: Checkout, after: () => void) {
  const send = async (extra: Record<string, string> = {}) => {
    try {
      const r = await call<{ removed: boolean; reason?: string }>(
        "worktree.remove",
        { ws: space, path: c.path, ...extra },
        120_000,
      );
      if (r.removed) {
        notify({ kind: "success", text: `Removed ${repo}; its branch and commits are kept.` });
        after();
        return;
      }
      openPicker({
        title: `${repo}: ${r.reason ?? "it holds work"}`,
        placeholder: "It holds work that is nowhere else",
        items: () => [
          {
            id: "push",
            label: "Push it first, then remove",
            run: () => void send({ resolution: "push" }),
          },
          {
            id: "stash",
            label: "Keep the changes in a safe place, then remove",
            run: () => void send({ resolution: "stash" }),
          },
          { id: "discard", label: "Discard the changes…", run: () => queueMicrotask(discard) },
        ],
      });
    } catch (e) {
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
  };
  const discard = () =>
    openPicker({
      title: "Discard changes for good",
      placeholder: `Type ${c.branch} to discard its changes`,
      items: (q) => [
        {
          id: "go",
          label: "Discard and remove",
          description: "uncommitted changes cannot be brought back",
          disabled: q.trim() !== c.branch,
          run: () => void send({ resolution: "discard", confirm: q.trim() }),
        },
      ],
    });
  void send();
}

function Repos(props: { entry: Entry }) {
  const [list, { refetch }] = createResource(async () => {
    const r = props.entry.space
      ? await call<{ repos: RepoState[] }>("repo.dashboard", { ws: props.entry.space }, 60_000)
      : await call<{ repos: RepoState[] }>("repo.scan", { path: props.entry.root }, 60_000);
    return r.repos;
  });
  const [busy, setBusy] = createSignal("");
  const rows = createMemo(() =>
    (list() ?? []).flatMap((r) => r.worktrees.map((c, i) => ({ r, c, first: i === 0 }))),
  );
  const fetch = async (c: Checkout) => {
    setBusy(c.path);
    try {
      await call("git.fetch", { root: c.path }, 120_000);
      await refetch();
    } catch (e) {
      notify({ kind: "error", text: `Fetch failed: ${e instanceof Error ? e.message : e}` });
    } finally {
      setBusy("");
    }
  };
  return (
    <Show
      when={!list.loading || list.latest}
      fallback={<div class="view-empty">Looking at the repositories…</div>}
    >
      <Show
        when={!list.error}
        fallback={<div class="view-empty">{String(list.error?.message)}</div>}
      >
        <For each={rows()} fallback={<div class="view-empty">No repositories here yet.</div>}>
          {({ r, c, first }) => (
            <div class="row repo-row" title={c.path}>
              <span class="repo-name truncate">{first ? r.repo : ""}</span>
              <span class="repo-branch mono truncate">
                {c.status.branch ?? c.branch ?? "no branch"}
              </span>
              <span class="repo-needs truncate">
                <For
                  each={needs(c, first ? (r.stashes ?? 0) : 0)}
                  fallback={<span class="fg3">clean</span>}
                >
                  {(n) => <span class={n.tone ? `s-${n.tone}` : "fg2"}>{n.text}</span>}
                </For>
              </span>
              <span class="meta num repo-when">
                {busy() === c.path ? "fetching…" : r.last_fetch ? ago(r.last_fetch) : "not fetched"}
              </span>
              <button
                type="button"
                class="btn ghost sm"
                disabled={!!busy()}
                onClick={() => void fetch(c)}
              >
                Fetch
              </button>
              <Show when={props.entry.space}>
                <button
                  type="button"
                  class="btn ghost sm"
                  onClick={() => remove(props.entry.space ?? "", r.repo, c, () => void refetch())}
                >
                  Remove
                </button>
              </Show>
            </div>
          )}
        </For>
      </Show>
    </Show>
  );
}

interface Ghost {
  id: number;
  ws: string;
  repo: string;
  branch: string;
  ticket: string | null;
  drift?: { state?: string } | null;
}

/** Checkouts taken away; each can come back. */
function Removed() {
  const [list, { refetch }] = createResource(() =>
    call<Ghost[]>("ghost.list", {}).catch(() => [] as Ghost[]),
  );
  const restore = (g: Ghost) => {
    const bring = async (mode: string) => {
      try {
        await call("ghost.restore", { id: g.id, mode }, 180_000);
        notify({ kind: "success", text: `${g.repo} is back on ${g.branch}.` });
        await refetch();
        await loadSpaces();
      } catch (e) {
        notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
      }
    };
    openPicker({
      title: `Bring back ${g.repo}`,
      placeholder: g.branch,
      items: () => [
        {
          id: "remote",
          label: "As the branch is on the server now",
          run: () => void bring("remote"),
        },
        {
          id: "remembered",
          label: "As it was here when removed",
          description: "on a new branch",
          run: () => void bring("remembered"),
        },
        {
          id: "base",
          label: "Fresh from the default branch",
          description: "on a new branch",
          run: () => void bring("base"),
        },
      ],
    });
  };
  return (
    <Show when={list()?.length}>
      <section class="space">
        <div class="space-head">
          <span class="strong fg2">Removed</span>
        </div>
        <For each={list()}>
          {(g) => (
            <div class="row repo-row">
              <span class="repo-name truncate">{g.repo}</span>
              <span class="repo-branch mono truncate">{g.branch}</span>
              <span class="repo-needs fg3 truncate">
                {[g.ticket, spaces().find((s) => s.id === g.ws)?.name].filter(Boolean).join(" · ")}
              </span>
              <button type="button" class="btn ghost sm" onClick={() => restore(g)}>
                Bring back
              </button>
            </div>
          )}
        </For>
      </section>
    </Show>
  );
}

/** The last things done here, from the history the daemon keeps. */
function Recent() {
  const [list] = createResource(async () => {
    const r = await call<{
      entries: { seq: number; ts: string; summary: string; repo: string | null }[];
    }>("history.timeline", { limit: 8 }).catch(() => ({ entries: [] }));
    return r.entries;
  });
  return (
    <Show when={list()?.length}>
      <section class="space">
        <div class="space-head">
          <span class="strong fg2">Recent work</span>
        </div>
        <For each={list()}>
          {(e) => (
            <div class="row repo-row">
              <span class="grow truncate">{e.summary}</span>
              <span class="meta truncate">{e.repo ?? ""}</span>
              <span class="meta num repo-when">{ago(e.ts)}</span>
            </div>
          )}
        </For>
      </section>
    </Show>
  );
}

export function Estate() {
  onMount(() => void loadSpaces().catch(() => {}));
  const entries = createMemo<Entry[]>(() => {
    const open: Entry[] = state.workspaces
      .filter((w) => w.root)
      .map((w) => ({
        key: w.root ?? w.id,
        name: w.name,
        root: w.root ?? "",
        space: w.space,
        open: w.id,
      }));
    const rest: Entry[] = spaces()
      .filter((s) => !open.some((e) => e.space === s.id))
      .map((s) => ({ key: s.root, name: s.name, root: s.root, space: s.id }));
    const now = ws()?.id;
    return [...open, ...rest].sort((a, b) => Number(b.open === now) - Number(a.open === now));
  });
  const [shut, setShut] = createSignal<Record<string, boolean>>({});
  const isOpen = (e: Entry) => shut()[e.key] ?? e.open === ws()?.id;
  const go = (e: Entry) => {
    if (e.space) openSpace({ id: e.space, name: e.name, root: e.root });
    else if (e.open) switchWorkspace(e.open);
  };
  return (
    <div class="home">
      <div class="prefs-bar">
        <span class="strong fg2">Workspaces</span>
        <span class="grow">
          <Machine />
        </span>
        <button type="button" class="btn sm" onClick={() => runCommand("ui.open.catalog")}>
          Repositories
        </button>
        <button type="button" class="btn sm" onClick={() => runCommand("workspace.openFolder")}>
          Open folder
        </button>
        <button type="button" class="btn sm" onClick={() => runCommand("workspace.new")}>
          New workspace
        </button>
      </div>
      <div class="scroll grow">
        <For
          each={entries()}
          fallback={<div class="view-empty">No workspaces yet. Open a folder or make one.</div>}
        >
          {(e) => (
            <section class="space">
              <div class="space-head">
                <button
                  type="button"
                  class="space-toggle"
                  aria-expanded={isOpen(e)}
                  onClick={() => setShut({ ...shut(), [e.key]: !isOpen(e) })}
                >
                  <Icon name="chevron" size={12} class={isOpen(e) ? "" : "rot"} />
                  <span class="strong">{e.name}</span>
                  <span class="meta truncate">{e.space ? "workspace" : e.root}</span>
                </button>
                <Show
                  when={e.open !== ws()?.id || !e.open}
                  fallback={<span class="meta">open now</span>}
                >
                  <button type="button" class="btn sm" onClick={() => go(e)}>
                    Open
                  </button>
                </Show>
                <Show when={e.open && e.open !== ws()?.id}>
                  <button
                    type="button"
                    class="btn ghost sm"
                    title="Take it off this list; files stay on disk"
                    onClick={() => closeWorkspace(e.open ?? "")}
                  >
                    Close
                  </button>
                </Show>
              </div>
              <Show when={isOpen(e)}>
                <Repos entry={e} />
              </Show>
            </section>
          )}
        </For>
        <Removed />
        <Recent />
      </div>
    </div>
  );
}
