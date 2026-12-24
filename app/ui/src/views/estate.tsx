/**
 * Home: every open organisation and project, what each project is built with
 * and what it needs: changes, commits to push, how far behind, the last fetch.
 */

import { createMemo, createSignal, For, onMount, Show } from "solid-js";
import { failed, remote } from "../core/access";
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
import { closeWorkspace, openView, state, switchWorkspace, ws } from "../core/layout";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { addProject, arrived, clones, type Look, look, say, sayLook, tidy } from "../core/places";
import { createRead, settle } from "../core/read";
import { call } from "../core/rpc";
import { bringBack, type Ghost } from "../editor/gitActions";
import { filesTick, setShowAt } from "../editor/state";
import { Icon } from "../kit/icons";
import { AddWays, Clones } from "../shell/PlaceSheet";
import { Earlier } from "./welcome";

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
  const [info] = createRead(async () => {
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

interface RepoRow {
  name: string;
  path: string;
  build: string;
  c: Checkout | null;
  r: RepoState | null;
  first: boolean;
}
/** Projects with what Git says of them; one that is not under Git is there too. */
export function rowsOf(l: Look | null, repos: RepoState[]): RepoRow[] {
  const build = (path: string) => l?.projects.find((p) => p.path === path)?.build ?? "";
  const known = new Set(repos.flatMap((r) => r.worktrees.map((c) => c.path)));
  return [
    ...repos.flatMap((r) =>
      r.worktrees.map((c, i) => ({
        name: r.repo,
        path: c.path,
        build: build(c.path),
        c,
        r,
        first: i === 0,
      })),
    ),
    ...(l?.projects ?? [])
      .filter((p) => !p.git && !known.has(p.path))
      .map((p) => ({
        name: p.name,
        path: p.path,
        build: p.build ?? "",
        c: null,
        r: null,
        first: true,
      })),
  ].sort((a, b) => (a.name === b.name ? 0 : a.name.localeCompare(b.name)));
}

/** Goes to the organisation and picks the project in its files. */
function showProject(e: Entry, path: string) {
  goTo(e);
  const root = ws()?.root;
  if (!root || !path.startsWith(root)) return;
  openView("files", { singleton: true });
  setShowAt({
    root,
    path: path
      .slice(root.length)
      .replace(/^[\\/]+/, "")
      .replaceAll("\\", "/"),
  });
}
const goTo = (e: Entry) => {
  if (e.space) openSpace({ id: e.space, name: e.name, root: e.root });
  else if (e.open) switchWorkspace(e.open);
};

function Repos(props: { entry: Entry; look: Look | null }) {
  const [list, { refetch }] = createRead(
    () => ({ at: arrived(), entry: props.entry.key }),
    async () => {
      const r = props.entry.space
        ? await call<{ repos: RepoState[] }>("repo.dashboard", { ws: props.entry.space }, 60_000)
        : await call<{ repos: RepoState[] }>("repo.scan", { path: props.entry.root }, 60_000);
      return r.repos;
    },
  );
  const [busy, setBusy] = createSignal("");
  const rows = createMemo<RepoRow[]>((last) => settle(last, rowsOf(props.look, list() ?? [])), []);
  const org = () => ({ name: props.entry.name, root: props.entry.root, space: props.entry.space });
  const fetch = async (c: Checkout) => {
    setBusy(c.path);
    try {
      await remote("git.fetch", { root: c.path }, () => void fetch(c), 120_000);
      await refetch();
    } catch (e) {
      failed(e, "Fetch failed: ");
    } finally {
      setBusy("");
    }
  };
  return (
    <Show
      when={!list.loading || list.latest}
      fallback={<div class="view-empty">Looking at the projects…</div>}
    >
      <Show
        when={!list.error}
        fallback={<div class="view-empty">{String(list.error?.message)}</div>}
      >
        <Show when={rows().length}>
          <Clones org={org()} />
        </Show>
        <For
          each={rows()}
          fallback={
            <Show
              when={props.entry.open === ws()?.id}
              fallback={<div class="view-empty">No projects yet.</div>}
            >
              <div class="home-start">
                <p class="fg2">No projects in {props.entry.name} yet. Add the first one:</p>
                <AddWays org={org()} />
              </div>
            </Show>
          }
        >
          {(row) => (
            <div class="row repo-row" title={row.c?.path}>
              <Show when={row.first} fallback={<span class="repo-name" />}>
                <button
                  type="button"
                  class="repo-name repo-open truncate"
                  title="Show it in the files"
                  onClick={() => showProject(props.entry, row.path)}
                >
                  {row.name}
                </button>
              </Show>
              <span class="meta repo-build truncate">{row.first ? row.build : ""}</span>
              <Show when={row.c} fallback={<span class="grow fg3">not under Git</span>}>
                {(c) => (
                  <>
                    <span class="repo-branch mono truncate">
                      {c().status.branch ?? c().branch ?? "no branch"}
                    </span>
                    <span class="repo-needs truncate">
                      <For
                        each={needs(c(), row.first ? (row.r?.stashes ?? 0) : 0)}
                        fallback={<span class="fg3">clean</span>}
                      >
                        {(n) => <span class={n.tone ? `s-${n.tone}` : "fg2"}>{n.text}</span>}
                      </For>
                    </span>
                    <span class="meta num repo-when">
                      {busy() === c().path
                        ? "fetching…"
                        : row.r?.last_fetch
                          ? ago(row.r.last_fetch)
                          : "not fetched"}
                    </span>
                    <button
                      type="button"
                      class="btn ghost sm"
                      title="Ask the server for news; your files stay as they are"
                      disabled={!!busy()}
                      onClick={() => void fetch(c())}
                    >
                      Fetch
                    </button>
                    <Show when={props.entry.space}>
                      <button
                        type="button"
                        class="btn ghost sm"
                        onClick={() =>
                          remove(props.entry.space ?? "", row.name, c(), () => void refetch())
                        }
                      >
                        Remove
                      </button>
                    </Show>
                  </>
                )}
              </Show>
            </div>
          )}
        </For>
      </Show>
    </Show>
  );
}

/** One organisation or project: its name, where it is, what it holds. */
function Section(props: { entry: Entry }) {
  const mine = () => props.entry.open && props.entry.open === ws()?.id;
  const [shut, setShut] = createSignal<boolean>();
  const isOpen = () => shut() ?? !!mine();
  const [seen] = createRead(
    () => ({ root: props.entry.root, at: arrived(), files: mine() ? filesTick() : 0 }),
    ({ root }) => look(root).catch(() => null),
  );
  const what = () => seen.latest ?? null;
  const takes = () => !!what() && what()?.kind !== "project" && what()?.kind !== "missing";
  const org = () => ({ name: props.entry.name, root: props.entry.root, space: props.entry.space });
  /** Off the list; a workspace the daemon keeps goes only when it is empty. */
  const away = async () => {
    const e = props.entry;
    if (e.space && what()?.kind === "empty") {
      try {
        await call("workspace.remove", { id: e.space });
      } catch (x) {
        return failed(x);
      }
      await loadSpaces().catch(() => {});
    }
    if (e.open) closeWorkspace(e.open);
  };
  const working = () => clones().filter((c) => c.into === props.entry.root && !c.failed).length;
  return (
    <section class="space">
      <div class="space-head">
        <button
          type="button"
          class="space-toggle"
          aria-expanded={isOpen()}
          onClick={() => setShut(isOpen())}
        >
          <Icon name="chevron" size={12} class={isOpen() ? "" : "rot"} />
          <span class="strong truncate">{props.entry.name}</span>
          <span class="meta truncate grow" title={props.entry.root}>
            {tidy(props.entry.root)}
          </span>
          <span class="meta num">
            <Show when={what()}>{(l) => sayLook(l())}</Show>
            {working() ? `, ${say(working(), "clone")} on the way` : ""}
          </span>
        </button>
        <Show when={takes()}>
          <button type="button" class="btn ghost sm" onClick={() => addProject(org())}>
            Add projects
          </button>
        </Show>
        <Show when={!mine()} fallback={<span class="meta space-now">open now</span>}>
          <button type="button" class="btn sm" onClick={() => goTo(props.entry)}>
            Open
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          aria-label={`Close ${props.entry.name}`}
          title={
            props.entry.space && what()?.kind === "empty"
              ? "Delete this empty workspace"
              : "Close; the files stay on disk"
          }
          onClick={() => void away()}
        >
          <Icon name="close" size={12} />
        </button>
      </div>
      <Show when={isOpen()}>
        <Repos entry={props.entry} look={what()} />
      </Show>
    </section>
  );
}

/** Checkouts taken away; each can come back. */
function Removed() {
  const [list, { refetch }] = createRead(() =>
    call<Ghost[]>("ghost.list", {}).catch(() => [] as Ghost[]),
  );
  const back = async () => {
    await refetch();
    await loadSpaces();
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
              <button type="button" class="btn ghost sm" onClick={() => bringBack(g, back)}>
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
  const [list] = createRead(async () => {
    const r = await call<{
      entries: { seq: number; ts: string; summary: string; repo: string | null }[];
    }>("history.timeline", { limit: 8 }).catch(() => ({ entries: [] }));
    return r.entries;
  });
  return (
    <Show when={list()?.length}>
      <section class="space">
        <div class="space-head">
          <span class="strong fg2 grow">Recent work</span>
          <Show when={ws()}>
            <button
              type="button"
              class="btn ghost sm"
              onClick={() => openView("work", { singleton: true })}
            >
              Daily update…
            </button>
          </Show>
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
  const byKey = createMemo(() => new Map(entries().map((e) => [e.key, e])));
  return (
    <div class="home">
      <div class="prefs-bar">
        <span class="strong fg2">Organisations and projects</span>
        <span class="grow">
          <Machine />
        </span>
        <button type="button" class="btn sm" onClick={() => runCommand("workspace.openFolder")}>
          Open folder
        </button>
        <button type="button" class="btn sm" onClick={() => runCommand("workspace.new")}>
          New organisation
        </button>
      </div>
      <div class="scroll grow">
        <For
          each={entries().map((e) => e.key)}
          fallback={
            <div class="view-empty">Nothing is open. Open a folder or make an organisation.</div>
          }
        >
          {(key) => <Show when={byKey().get(key)}>{(e) => <Section entry={e()} />}</Show>}
        </For>
        <Earlier title="Open again" />
        <Removed />
        <Recent />
      </div>
    </div>
  );
}
