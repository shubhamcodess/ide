/** Git log (U4): the graph, searchable; a commit shows its message and files, a file its difference. */
import { createEffect, createMemo, createResource, createSignal, For, on, Show } from "solid-js";
import { ago } from "../core/estate";
import { openView } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { newBranch, reposHere } from "../editor/branches";
import { type GraphRow, graphRows, type LogCommit, refsOf } from "../editor/graph";
import { gitTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { DiffStat } from "./diff";
import type { ViewProps } from "./registry";

const ROW = 24;
const LANE = 12;
const PAGE = 400;
/** Wider graphs are cut here, so the subject keeps its place. */
const MAX_LANES = 12;

interface FileDiff {
  path: string;
  old_path?: string | null;
  status: string;
  binary?: boolean;
  hunks: { lines: { kind: string }[] }[];
}
interface Shown {
  commit: LogCommit;
  message: string;
  files: FileDiff[];
}

function Graph(props: { row: GraphRow; col: number; lanes: number }) {
  const x = (c: number) => c * LANE + LANE / 2;
  const mid = ROW / 2;
  const curve = (a: number, ya: number, b: number, yb: number) =>
    a === b
      ? `M${x(a)} ${ya}V${yb}`
      : `M${x(a)} ${ya}C${x(a)} ${(ya + yb) / 2} ${x(b)} ${(ya + yb) / 2} ${x(b)} ${yb}`;
  return (
    <svg class="log-graph" width={props.lanes * LANE} height={ROW} aria-hidden="true">
      <For each={props.row.up}>
        {([a, b]) => <path class={`lane${Math.max(a, b) % 5}`} d={curve(a, 0, b, mid)} />}
      </For>
      <For each={props.row.down}>
        {([a, b]) => <path class={`lane${Math.max(a, b) % 5}`} d={curve(a, mid, b, ROW)} />}
      </For>
      <circle class={`lane${props.col % 5}`} cx={x(props.col)} cy={mid} r="3.5" />
    </svg>
  );
}

export function Log(props: ViewProps) {
  let list: HTMLDivElement | undefined;
  const [picked, setPicked] = createSignal("");
  const [all, setAll] = createSignal(true);
  const [text, setText] = createSignal("");
  const [grep, setGrep] = createSignal("");
  const [limit, setLimit] = createSignal(PAGE);
  const [sha, setSha] = createSignal("");
  const [repos] = createResource(() => reposHere().catch(() => []));
  // Opened for a repository again: that one is shown.
  createEffect(
    on(
      () => props.view.props?.root,
      (r) => r && setPicked(r),
    ),
  );
  createEffect(
    on(
      () => props.view.props?.sha,
      (s) => s && setSha(s),
    ),
  );
  const root = () => picked() || repos()?.[0] || "";
  createEffect(
    on([root, all, grep], () => {
      setLimit(PAGE);
      if (list) list.scrollTop = 0;
    }),
  );
  let timer: ReturnType<typeof setTimeout> | undefined;
  const search = (v: string) => {
    setText(v);
    clearTimeout(timer);
    timer = setTimeout(() => setGrep(v.trim()), 250);
  };
  const [log] = createResource(
    () =>
      root() ? { root: root(), all: all(), grep: grep(), limit: limit(), tick: gitTick() } : null,
    (q) =>
      call<{ commits: LogCommit[] }>("git.log", {
        root: q.root,
        all: q.all,
        grep: q.grep || undefined,
        limit: q.limit,
      }).then((r) => r.commits),
  );
  const commits = () => (log.error ? [] : (log.latest ?? []));
  const graph = createMemo(() => graphRows(commits()));
  // Commits that only match a search are not joined to each other.
  const lanes = createMemo(() =>
    grep() ? 0 : Math.min(MAX_LANES, Math.max(1, ...graph().map((g) => g.width))),
  );
  const at = createMemo(() => commits().findIndex((c) => c.sha === sha()));
  const [shown] = createResource(
    () => (sha() && root() ? { root: root(), rev: sha() } : null),
    (q) => call<Shown>("git.show", { ...q, context: 0 }),
  );
  const move = (i: number) => {
    const to = Math.max(0, Math.min(commits().length - 1, i));
    setSha(commits()[to]?.sha ?? "");
    revealRow(list, to, ROW);
  };
  const more = (e: Event) => {
    const el = e.currentTarget as HTMLElement;
    if (log.loading || commits().length < limit()) return;
    if (el.scrollTop + el.clientHeight > el.scrollHeight - 40 * ROW) setLimit(limit() + PAGE * 2);
  };
  const copy = async (what: string) => {
    try {
      await navigator.clipboard.writeText(what);
      notify({ kind: "info", text: `Copied ${what.length > 48 ? "the message" : what}.` });
    } catch {
      notify({ kind: "error", text: "Writing to the clipboard is not allowed here." });
    }
  };
  const openFile = (s: Shown, f: FileDiff) => {
    const id = s.commit.sha.slice(0, 8);
    openView("diff", {
      props: {
        title: `${f.path.split("/").pop()} (${id})`,
        mode: "commit",
        root: root(),
        path: f.path,
        old: f.old_path ?? f.path,
        rev: s.commit.sha,
        base: s.commit.parents[0] ?? "",
      },
    });
  };
  const size = (f: FileDiff, kind: string) =>
    f.hunks.reduce((n, h) => n + h.lines.filter((l) => l.kind === kind).length, 0);
  const name = (r: string) => r.split(/[\\/]/).filter(Boolean).pop() ?? r;

  return (
    <div class="log">
      <div class="log-bar">
        <button
          type="button"
          class="log-repo"
          title="Choose a repository"
          disabled={(repos()?.length ?? 0) < 2}
          onClick={() =>
            openPicker({
              title: "Log of",
              placeholder: "Repository",
              items: (q) =>
                (repos() ?? [])
                  .filter((r) => name(r).toLowerCase().includes(q.toLowerCase()))
                  .map((r) => ({
                    id: r,
                    label: name(r),
                    description: r,
                    icon: "folder" as const,
                    run: () => {
                      setPicked(r);
                      setSha("");
                    },
                  })),
            })
          }
        >
          <span class="strong truncate">{name(root())}</span>
          <Show when={(repos()?.length ?? 0) > 1}>
            <Icon name="chevron" size={12} />
          </Show>
        </button>
        <div class="fbox log-search">
          <Icon name="search" size={14} />
          <input
            aria-label="Search commit messages"
            placeholder="Search messages, e.g. a ticket"
            spellcheck={false}
            value={text()}
            onInput={(e) => search(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key !== "ArrowDown") return;
              e.preventDefault();
              list?.focus();
              move(Math.max(0, at()));
            }}
          />
        </div>
        <button
          type="button"
          class="fbox-btn words"
          classList={{ on: all() }}
          aria-pressed={all()}
          title="Every branch, or only the current one"
          onClick={() => setAll(!all())}
        >
          All branches
        </button>
      </div>
      <Show
        when={commits().length}
        fallback={
          <div class="view-empty">
            {log.error
              ? String((log.error as Error).message ?? log.error)
              : log.loading || repos.loading
                ? "Reading the log…"
                : grep()
                  ? `No commit message holds “${grep()}”.`
                  : "No commits yet."}
          </div>
        }
      >
        <div class="log-body">
          <VirtualList
            items={commits()}
            rowHeight={ROW}
            role="listbox"
            label="Commits"
            class="log-list"
            activeId={at() >= 0 ? `log-${at()}` : undefined}
            ref={(el) => {
              list = el;
              el.addEventListener("scroll", more, { passive: true });
            }}
            onKeyDown={(e) => {
              const page = Math.max(1, Math.floor((list?.clientHeight ?? 240) / ROW) - 1);
              const step: Record<string, number> = {
                ArrowDown: at() + 1,
                ArrowUp: at() - 1,
                PageDown: at() + page,
                PageUp: at() - page,
                Home: 0,
                End: commits().length - 1,
              };
              const to = step[e.key];
              if (to === undefined) return;
              e.preventDefault();
              move(to);
            }}
          >
            {(c, i) => (
              <button
                type="button"
                role="option"
                id={`log-${i}`}
                tabIndex={-1}
                aria-selected={sha() === c.sha}
                class="row tree-row log-row"
                classList={{ on: sha() === c.sha }}
                onClick={() => setSha(c.sha)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setSha(c.sha);
                  openContextMenu(e.clientX, e.clientY, [
                    {
                      label: "New branch here…",
                      run: () => newBranch(root(), c.sha, c.sha.slice(0, 8)),
                    },
                    "-",
                    { label: "Copy commit id", run: () => void copy(c.sha) },
                    { label: "Copy message", run: () => void copy(c.subject) },
                  ]);
                }}
              >
                <Show when={lanes() ? graph()[i] : undefined}>
                  {(g) => <Graph row={g()} col={c.col} lanes={lanes()} />}
                </Show>
                <For each={refsOf(c.refs)}>
                  {(r) => <span class={`log-ref ${r.kind} truncate`}>{r.name}</span>}
                </For>
                <span class="log-subject truncate" title={c.subject}>
                  {c.subject}
                </span>
                <span class="log-who meta truncate">{c.author}</span>
                <span class="log-when meta num" title={new Date(c.date).toLocaleString()}>
                  {ago(c.date)}
                </span>
              </button>
            )}
          </VirtualList>
          <Show when={sha() && !shown.error ? shown.latest : undefined}>
            {(s) => (
              <div class="log-detail scroll">
                <div class="log-message">{s().message}</div>
                <div class="log-meta">
                  <span>{s().commit.author}</span>
                  <span>{new Date(s().commit.date).toLocaleString()}</span>
                  <button
                    type="button"
                    class="log-id mono"
                    title="Copy commit id"
                    onClick={() => void copy(s().commit.sha)}
                  >
                    {s().commit.sha.slice(0, 8)}
                  </button>
                </div>
                <div class="log-files-head">
                  {s().files.length} {s().files.length === 1 ? "file" : "files"}
                </div>
                <For each={s().files}>
                  {(f) => (
                    <button
                      type="button"
                      class="row tree-row"
                      title={
                        f.old_path && f.old_path !== f.path ? `${f.old_path} → ${f.path}` : f.path
                      }
                      disabled={f.binary}
                      onClick={() => openFile(s(), f)}
                    >
                      <span class="find-name truncate">{f.path.split("/").pop()}</span>
                      <span class="find-dir meta truncate">
                        {f.path.split("/").slice(0, -1).join("/")}
                      </span>
                      <Show when={!f.binary} fallback={<span class="meta">binary</span>}>
                        <DiffStat added={size(f, "+")} removed={size(f, "-")} />
                      </Show>
                    </button>
                  )}
                </For>
              </div>
            )}
          </Show>
        </div>
      </Show>
    </div>
  );
}
