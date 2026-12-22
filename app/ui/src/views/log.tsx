/** Git log (U4): the graph, searchable; a commit shows its message and files, a file its difference. */

import { createEffect, createMemo, createSignal, For, type JSX, on, Show } from "solid-js";
import { ago } from "../core/estate";
import { openView, setViewProps } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { pickRepo, type RepoAt, reposByOrg, short } from "../editor/branches";
import { keepCompare, point } from "../editor/compares";
import { commitMenu, copyText } from "../editor/gitActions";
import { type GraphRow, graphRows, type LogCommit, refsOf } from "../editor/graph";
import { openHistory, openTimeline } from "../editor/history";
import { noticeOutside, type RepoState, type StateAt, stateAt } from "../editor/replay";
import { gitTick } from "../editor/state";
import { remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { CommitFacts, DetailPane, type FileDiff, FileList, type Shown } from "./commitDetail";
import { HalfDone } from "./halfDone";
import { Chip, pickAuthor, pickChanged, pickScope, pickTime, timeLabel } from "./logBar";
import type { ViewProps } from "./registry";

const ROW = 24;
const LANE = 12;
const PAGE = 400;
/** Wider graphs are cut here, so the subject keeps its place. */
const MAX_LANES = 12;

/** Two points against each other; `to` empty is the files as they are now. */
export interface Compared {
  title: string;
  from: string;
  to: string;
  /** A stash keeps its new files in a commit of their own. */
  also?: string;
}
interface LogReply {
  commits: LogCommit[];
  /** Made here and on no server yet; on the server and not in this branch. */
  unpushed?: string[];
  incoming?: string[];
  ahead?: number;
}
export interface LogPlace {
  root: () => string;
  repos: () => RepoAt[];
  setRoot: (root: string) => void;
  state: () => RepoState | undefined;
  rev: () => string;
  /** The history of one branch, tag or range; empty is all of it. */
  showRev: (rev: string, sha?: string) => void;
  compare: (c: Compared) => void;
}

const [sideOpen, setSideOpen] = remembered("git.side.open", true);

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

export function Log(props: ViewProps & { side?: (at: LogPlace) => JSX.Element }) {
  let list: HTMLDivElement | undefined;
  const [picked, setPicked] = createSignal("");
  const [all, setAll] = createSignal(true);
  const [text, setText] = createSignal("");
  const [grep, setGrep] = createSignal("");
  const [limit, setLimit] = createSignal(PAGE);
  const [sha, pickSha] = createSignal("");
  const [rev, setRev] = createSignal("");
  const [compared, setCompared] = createSignal<Compared | null>(null);
  const setSha = (s: string) => {
    setCompared(null);
    pickSha(s);
  };
  const [author, setAuthor] = createSignal("");
  const [since, setSince] = createSignal("");
  const [path, setPath] = createSignal("");
  /** Code that a commit added or removed. */
  const [changed, setChanged] = createSignal("");
  const [repos] = createRead(gitTick, () => reposByOrg().catch(() => [] as RepoAt[]));
  // Opened for a repository again: that one is shown.
  createEffect(
    on(
      () => props.view.props?.root,
      (r) => {
        if (!r || r === picked()) return;
        setPicked(r);
        // A branch or commit chosen before is of the other repository.
        setSha("");
        setRev("");
        setPath("");
      },
    ),
  );
  createEffect(
    on(
      () => props.view.props?.sha,
      (s) => {
        if (!s) return;
        setSha(s);
        setRev("");
      },
    ),
  );
  createEffect(
    on(
      () => props.view.props?.rev,
      (r) => {
        if (!r) return;
        setSha("");
        setRev(r);
      },
    ),
  );
  // Opened to compare two points: their files, and the commits between them.
  createEffect(
    on(
      () => [props.view.props?.from, props.view.props?.to] as const,
      ([from, to]) => {
        if (from) compare({ title: "", from, to: to ?? "" });
      },
    ),
  );
  const root = () => picked() || repos.latest?.[0]?.path || "";
  const compare = (c: Compared) => {
    if (!c.also) keepCompare(root(), { from: c.from, to: c.to });
    pickSha("");
    setCompared(c);
    // A stash is not between anything: the history stays as it is.
    if (!c.also) setRev(`${c.from}..${c.to || "HEAD"}`);
  };
  const [state] = createRead(
    () => (root() ? { root: root(), tick: gitTick() } : null),
    (q): Promise<StateAt | undefined> => stateAt(q.root),
  );
  noticeOutside(() => (state.error ? undefined : state.latest));
  const standing = () =>
    state.error || state.latest?.root !== root() ? undefined : state.latest?.at;
  createEffect(
    on([root, all, grep, rev, author, since, path, changed], () => {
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
  const [log] = createRead(
    () =>
      root()
        ? {
            root: root(),
            all: all() && !rev(),
            rev: rev(),
            grep: grep(),
            author: author(),
            since: since(),
            path: path(),
            changed: changed(),
            limit: limit(),
            tick: gitTick(),
          }
        : null,
    (q) =>
      call<LogReply>(
        "git.log",
        {
          root: q.root,
          all: q.all,
          rev: q.rev || undefined,
          grep: q.grep || undefined,
          author: q.author || undefined,
          since: q.since || undefined,
          path: q.path || undefined,
          changed: q.changed || undefined,
          limit: q.limit,
        },
        // Looking for code reads every commit there is.
        q.changed ? 300_000 : 60_000,
      ).then((r) => ({
        ...r,
        root: q.root,
        up: new Set(r.unpushed),
        down: new Set(r.incoming),
      })),
  );
  const read = () => (log.error ? undefined : log.latest);
  const commits = () => read()?.commits ?? [];
  /** How far the branch and its server are apart. */
  const apart = () => {
    const r = read();
    return r?.root === root() ? { up: r.ahead ?? 0, down: r.down.size } : { up: 0, down: 0 };
  };
  const graph = createMemo(() => graphRows(commits()));
  // Commits that only match a search are not joined to each other.
  const some = () => !!(grep() || author() || path() || changed());
  const lanes = createMemo(() =>
    some() ? 0 : Math.min(MAX_LANES, Math.max(1, ...graph().map((g) => g.width))),
  );
  const at = createMemo(() => commits().findIndex((c) => c.sha === sha()));
  const [shown] = createRead(
    () => (sha() && root() ? { root: root(), rev: sha() } : null),
    (q): Promise<Shown | undefined> => call<Shown>("git.show", { ...q, context: 0 }),
  );
  const [between] = createRead(
    () => {
      const c = compared();
      return c && root() ? { root: root(), c, tick: c.to ? 0 : gitTick() } : null;
    },
    async (q) => {
      const { from, to, also } = q.c;
      const [main, extra] = await Promise.all([
        call<{ files: FileDiff[] }>("git.diff", { root: q.root, from, to: to || undefined }),
        also
          ? call<Shown>("git.show", { root: q.root, rev: also, context: 0 }).catch(() => null)
          : null,
      ]);
      return { ...q.c, files: main.files, fresh: extra?.files ?? [] };
    },
  );
  /** The commits below HEAD among those read: what is on this branch. */
  const mine = createMemo(() => {
    const by = new Map(commits().map((c) => [c.sha, c]));
    const seen = new Set<string>();
    const todo = [standing()?.head ?? ""];
    for (let s = todo.pop(); s !== undefined; s = todo.pop()) {
      const c = by.get(s);
      if (!c || seen.has(s)) continue;
      seen.add(s);
      todo.push(...c.parents);
    }
    return seen;
  });
  // Chosen from elsewhere (a branch, a parent): bring it into view.
  createEffect(on(at, (i) => i >= 0 && revealRow(list, i, ROW)));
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
  const openBetween = (c: Compared, f: FileDiff, fresh = false) => {
    openView("diff", {
      props: {
        title: `${f.path.split("/").pop()} (${c.title || `${point(c.from)} ↔ ${c.to ? point(c.to) : "now"}`})`,
        mode: "commit",
        root: root(),
        path: f.path,
        old: f.old_path ?? f.path,
        rev: fresh ? (c.also ?? "") : c.to,
        base: fresh ? "" : c.from,
        ...(c.to ? {} : { now: "1" }),
        ...(c.also
          ? { name: "Stash", baseName: "Before it" }
          : { name: point(c.to), baseName: point(c.from) }),
      },
    });
  };
  const place: LogPlace = {
    root,
    repos: () => repos.latest ?? [],
    // Kept with the view, so it stays when the view moves to another side.
    setRoot: (r) => setViewProps(props.view.id, { root: r, sha: "", from: "", to: "" }),
    state: standing,
    rev,
    showRev: (r, s = "") => {
      setSha(s);
      setRev(r);
    },
    compare,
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
  const here = () => repos.latest?.find((r) => r.path === root());
  const showAll = () => {
    setAll(true);
    setRev("");
    setCompared(null);
  };
  const closeDetail = () => {
    setSha("");
    list?.focus();
  };
  const scope = () =>
    rev()
      ? rev().split("..").map(point).join(" → ")
      : all()
        ? "All branches"
        : (standing()?.branch ?? "current commit");
  const fileMenu =
    (from: string, open: (f: FileDiff) => void) =>
    (f: FileDiff): MenuEntry[] => [
      { label: "Show what changed", disabled: f.binary, run: () => open(f) },
      {
        label: "Compare with the file as it is now",
        disabled: f.binary || f.status === "deleted",
        run: () => openBetween({ title: "", from, to: "" }, { ...f, old_path: f.path }),
      },
      {
        label: "Open the file",
        disabled: f.binary || f.status === "deleted",
        run: () => openView("editor", { props: { root: root(), path: f.path } }),
      },
      "-",
      {
        label: "History of this file",
        run: () => void openHistory(`${root()}/${f.path}`),
      },
      {
        label: "Only commits that changed this file",
        run: () => {
          setPath(f.path);
          setRev("");
        },
      },
      {
        label: "Timeline of this file",
        run: () => openTimeline(root(), f.path),
      },
      "-",
      { label: "Copy path", run: () => void copyText(`${root()}/${f.path}`, "the path") },
      { label: "Copy relative path", run: () => void copyText(f.path, "the path") },
    ];

  return (
    <div class="log">
      <div class="log-bar">
        <Show when={props.side}>
          <button
            type="button"
            class="icon-btn"
            classList={{ on: sideOpen() }}
            aria-pressed={sideOpen()}
            title={sideOpen() ? "Hide the branches" : "Show branches, stashes and tags"}
            aria-label="Branches, stashes and tags"
            onClick={() => setSideOpen(!sideOpen())}
          >
            <Icon name="panelLeft" size={15} />
          </button>
        </Show>
        <button
          type="button"
          class="log-repo"
          title={`${here()?.org ? `${here()?.org}/` : ""}${here()?.name ?? ""}\n${root()}\nClick to choose a repository`}
          disabled={(repos.latest?.length ?? 0) < 2}
          onClick={() =>
            pickRepo("Repository", repos.latest ?? [], (r) => {
              place.setRoot(r.path);
              showAll();
            })
          }
        >
          <Mid text={here()?.name ?? short(root())} class="strong" />
          <Show when={(repos.latest?.length ?? 0) > 1}>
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
        <Chip
          name="Branch"
          value={scope()}
          set={!all() || !!rev()}
          title="Which branch's history is shown. Click to choose."
          pick={() =>
            void pickScope(root(), standing()?.branch ?? null, {
              all: showAll,
              current: () => {
                setAll(false);
                setRev("");
              },
              rev: (r) => place.showRev(r),
            })
          }
          clear={showAll}
        />
        <Chip
          name="Author"
          value={author() || "Anyone"}
          set={!!author()}
          title="Whose commits are shown. Click to choose."
          pick={() => pickAuthor(commits(), setAuthor)}
          clear={() => setAuthor("")}
        />
        <Chip
          name="Date"
          value={since() ? timeLabel(since()) : "Any time"}
          set={!!since()}
          title="How far back. Click to choose."
          pick={() => pickTime(setSince)}
          clear={() => setSince("")}
        />
        <Chip
          name="Code"
          value={changed() || "Any"}
          set={!!changed()}
          title="Only commits that added or removed this text in a file. Click to type it."
          pick={() => pickChanged(changed(), setChanged)}
          clear={() => setChanged("")}
        />
        <Show when={path()}>
          <Chip
            name="File"
            value={path().split("/").pop() ?? path()}
            set={true}
            title={`Only commits that changed ${path()}`}
            clear={() => setPath("")}
          />
        </Show>
        <Show when={apart().up || apart().down}>
          <span
            class="log-apart num"
            title={`${standing()?.branch ?? "This branch"}: ${apart().up} to push, ${apart().down} on the server to bring here`}
          >
            <Show when={apart().up}>
              <span>↑{apart().up} to push</span>
            </Show>
            <Show when={apart().down}>
              <span>↓{apart().down} to pull</span>
            </Show>
          </span>
        </Show>
      </div>
      <Show when={standing()}>{(s) => <HalfDone root={root()} at={s()} />}</Show>
      <div class="log-main">
        <Show when={sideOpen() ? props.side : undefined}>{(side) => side()(place)}</Show>
        <div class="log-rest">
          <Show
            when={commits().length || compared()}
            fallback={
              <div class="view-empty">
                {log.error
                  ? String((log.error as Error).message ?? log.error)
                  : log.loading || repos.loading
                    ? changed()
                      ? "Looking through every commit’s code…"
                      : "Reading the log…"
                    : grep()
                      ? `No commit message holds “${grep()}”.`
                      : some() || since()
                        ? "No commit fits these filters."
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
                  if (e.key === "Escape" && (sha() || compared())) {
                    e.preventDefault();
                    return closeDetail();
                  }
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
                      const at = standing();
                      if (at)
                        openContextMenu(
                          e.clientX,
                          e.clientY,
                          commitMenu(root(), c, at, mine().has(c.sha)),
                        );
                    }}
                  >
                    <Show when={lanes() ? graph()[i] : undefined}>
                      {(g) => <Graph row={g()} col={c.col} lanes={lanes()} />}
                    </Show>
                    <For each={refsOf(c.refs).slice(0, 2)}>
                      {(r) => (
                        <span class={`log-ref ${r.kind} truncate`} title={r.name}>
                          {r.name}
                        </span>
                      )}
                    </For>
                    <Show when={refsOf(c.refs).length > 2}>
                      <span
                        class="log-ref more"
                        title={refsOf(c.refs)
                          .slice(2)
                          .map((r) => r.name)
                          .join("\n")}
                      >
                        +{refsOf(c.refs).length - 2}
                      </span>
                    </Show>
                    <span class="log-subject truncate" title={c.subject}>
                      {c.subject}
                    </span>
                    <Show when={read()?.up.has(c.sha)}>
                      <span class="log-side" title="Not on the server yet">
                        <Icon name="up" size={12} />
                      </span>
                    </Show>
                    <Show when={read()?.down.has(c.sha)}>
                      <span class="log-side" title="On the server, not in your branch yet">
                        <Icon name="down" size={12} />
                      </span>
                    </Show>
                    <span class="log-who meta truncate">{c.author}</span>
                    <span class="log-when meta num" title={new Date(c.date).toLocaleString()}>
                      {ago(c.date)}
                    </span>
                  </button>
                )}
              </VirtualList>
              <Show when={sha() && !shown.error ? shown.latest : undefined}>
                {(s) => (
                  <DetailPane
                    title="Commit"
                    close={closeDetail}
                    more={() => {
                      const at = standing();
                      const c = s().commit;
                      return at ? commitMenu(root(), c, at, mine().has(c.sha)) : [];
                    }}
                  >
                    <CommitFacts root={root()} s={s()} showRev={place.showRev} />
                    <FileList
                      files={s().files}
                      open={(f) => openFile(s(), f)}
                      menu={fileMenu(s().commit.sha, (f) => openFile(s(), f))}
                    />
                  </DetailPane>
                )}
              </Show>
              <Show when={compared() && !between.error ? between.latest : undefined}>
                {(c) => (
                  <DetailPane
                    title={c().also ? "Stash" : "Comparison"}
                    close={() => {
                      closeDetail();
                      if (rev().includes("..")) setRev("");
                    }}
                  >
                    <div class="log-message strong">
                      {c().title ||
                        `What ${c().to ? point(c().to) : "the files now"} ${c().to ? "has" : "have"} different from ${point(c().from)}`}
                    </div>
                    <FileList
                      files={[...c().files, ...c().fresh]}
                      open={(f) => openBetween(c(), f, c().fresh.includes(f))}
                    />
                  </DetailPane>
                )}
              </Show>
            </div>
          </Show>
        </div>
      </div>
    </div>
  );
}
