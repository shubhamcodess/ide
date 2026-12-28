/**
 * The Git page (northstar §9.5): what there is on the left — branches as
 * folders, tags, stashes, worktrees — and the history of it on the right.
 */

import { createMemo, createSignal, Show } from "solid-js";
import { ago, loadSpaces } from "../core/estate";
import { ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { match } from "../core/palette";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import {
  type Branches,
  fits,
  type Local,
  newBranch,
  openStashes,
  short,
  switchBranch,
} from "../editor/branches";
import { folders } from "../editor/branchTree";
import { compareName, compares, dropCompare, point } from "../editor/compares";
import {
  branchMenu,
  bringBack,
  cleanUp,
  type Ghost,
  newTag,
  openLost,
  openRules,
  openUndoList,
  remoteMenu,
  type Stash,
  startWork,
  stashMenu,
  tagMenu,
  type Worktree,
  worktreeMenu,
} from "../editor/gitActions";
import { openTimeline } from "../editor/history";
import { gitTick } from "../editor/state";
import { Grip, remembered } from "../kit/Grip";
import { Icon, type IconName } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { Log, type LogPlace } from "./log";
import type { ViewProps } from "./registry";

const ROW = 24;
interface Tag {
  name: string;
  sha: string;
  date: string;
  subject: string;
}
interface Row {
  key: string;
  label: string;
  depth: number;
  icon?: IconName;
  meta?: string;
  title?: string;
  /** Set where it can be folded. */
  open?: boolean;
  head?: boolean;
  here?: boolean;
  gone?: boolean;
  click?: () => void;
  enter?: () => void;
  menu?: () => MenuEntry[];
}

const [width, setWidth] = remembered("git.side", 260);

/** Sections and folders that were folded or opened by hand; the rest have a default. */
const [flipped, setFlipped] = createSignal<ReadonlySet<string>>(new Set<string>());
const flip = (key: string) => {
  const next = new Set(flipped());
  if (!next.delete(key)) next.add(key);
  setFlipped(next);
};

function Side(props: { at: LogPlace }) {
  let list: HTMLDivElement | undefined;
  const root = () => props.at.root();
  const [filter, setFilter] = createSignal("");
  const [on, setOn] = createSignal("");
  const ask = () => (root() ? { root: root(), tick: gitTick() } : null);
  const [all] = createRead(ask, async (q) => {
    const at = { root: q.root };
    const space = ws()?.space;
    const [b, t, s, w, g] = await Promise.all([
      call<Branches>("git.branches", at),
      call<{ tags: Tag[] }>("git.tags", at),
      call<{ stashes: Stash[] }>("git.stashes", at),
      call<{ worktrees: Worktree[] }>("git.worktrees", at),
      space ? call<Ghost[]>("ghost.list", { ws: space }).catch(() => []) : [],
    ]);
    return { root: q.root, b, tags: t.tags, stashes: s.stashes, trees: w.worktrees, ghosts: g };
  });

  const rows = createMemo((): Row[] => {
    const d = all.error ? undefined : all.latest;
    // Right after a switch these are still the other repository's.
    if (!d || d.root !== root()) return [];
    const r = d.root;
    const q = filter().trim();
    const here = d.b.local.find((x) => x.current)?.name ?? null;
    // Where you are and the main branch lead; the rest stay by last commit.
    const first = (b: Local) => (b.current ? 2 : b.name === d.b.default ? 1 : 0);
    const local = [...d.b.local].sort((a, b) => first(b) - first(a));
    // While filtering, everything that fits is on screen.
    const isOpen = (key: string, normally: boolean) => !!q || flipped().has(key) !== normally;
    const out: Row[] = [];
    const section = (
      key: string,
      label: string,
      count: number,
      normally: boolean,
      body: () => Row[],
      menu?: () => MenuEntry[],
    ) => {
      if (!count) return;
      const open = isOpen(key, normally);
      const inside = open ? body() : [];
      if (q && !inside.length) return;
      out.push({ key, label, depth: 0, head: true, open, meta: String(count), menu });
      out.push(...inside);
    };
    const tree = <T extends { name: string }>(
      id: string,
      items: T[],
      leaf: (x: T, label: string) => Omit<Row, "key" | "label" | "depth">,
    ): Row[] =>
      folders(
        items.filter((x) => match(q, x.name)),
        (k) => isOpen(`${id}:${k}`, id !== "remote" || !k.includes("/")),
        1,
      ).map((n) => ({
        key: `${id}:${n.key}`,
        label: n.label,
        depth: n.depth,
        ...(n.item
          ? leaf(n.item, n.label)
          : { icon: "folder" as const, open: n.open, meta: String(n.count) }),
      }));
    const track = (b: Local) =>
      [
        b.upstream_gone ? "gone on the server" : "",
        b.ahead ? `↑${b.ahead}` : "",
        b.behind ? `↓${b.behind}` : "",
      ]
        .filter(Boolean)
        .join(" ");

    const repos = props.at.repos();
    section("repos", "Repositories", repos.length > 1 ? repos.length : 0, false, () => {
      const by = new Map<string, typeof repos>();
      for (const x of q ? fits(repos, q) : repos) by.set(x.org, [...(by.get(x.org) ?? []), x]);
      return [...by].flatMap(([org, list]): Row[] => {
        const key = `repos:${org}`;
        const open = isOpen(key, true);
        return [
          {
            key,
            label: org || "Without a server",
            depth: 1,
            icon: "server",
            open,
            meta: String(list.length),
          },
          ...(open ? list : []).map((x) => ({
            key: `repo:${x.path}`,
            label: x.name,
            depth: 2,
            icon: "folder" as const,
            here: x.path === r,
            meta: `${x.branch}${x.dirty ? " · changed" : ""}`,
            title: `${x.name}\n${x.path}\n${x.branch}`,
            click: () => x.path !== r && props.at.setRoot(x.path),
          })),
        ];
      });
    });
    section(
      "local",
      "Branches",
      d.b.local.length,
      true,
      () =>
        tree("local", local, (b) => ({
          icon: b.worktree && !b.current ? "layers" : "branch",
          here: b.current,
          gone: b.upstream_gone || (b.merged && !b.current && b.name !== d.b.default),
          meta: track(b),
          title: [
            b.name,
            b.current ? "You are on it" : "",
            b.worktree && !b.current ? `Open in ${b.worktree}` : "",
            b.merged && b.name !== d.b.default ? `All of it is in ${d.b.default}` : "",
            b.upstream ? `Follows ${b.upstream}` : "Not on a server yet",
            `${b.subject} · ${ago(b.date)}`,
          ]
            .filter(Boolean)
            .join("\n"),
          click: () => props.at.showRev(b.name),
          enter: () => !b.current && switchBranch(r, b.name),
          menu: () => branchMenu(r, b, here),
        })),
      () => [
        { label: "New branch…", run: () => newBranch(r) },
        { label: "Start work…", run: () => void startWork(r) },
        { label: "Clean up merged branches…", run: () => cleanUp(r, d.b) },
        "-",
        { label: "Naming and branching rules…", run: openRules },
      ],
    );
    section("remote", "On the server", d.b.remote.length, false, () =>
      tree("remote", d.b.remote, (b) => ({
        icon: "branch",
        title: `${b.name}\n${b.subject} · ${ago(b.date)}`,
        click: () => props.at.showRev(b.name),
        enter: () => switchBranch(r, b.name),
        menu: () =>
          remoteMenu(
            r,
            b.name,
            here,
            d.b.local.find((x) => x.upstream === b.name),
          ),
      })),
    );
    section(
      "stash",
      "Stashes",
      d.stashes.length,
      true,
      () =>
        d.stashes
          .filter((s) => match(q, s.message))
          .map((s) => ({
            key: `stash:${s.sha}`,
            // "On main: the text": where it was made is in the hint.
            label: s.message.replace(/^(On|WIP on) [^:]+: /, ""),
            depth: 1,
            icon: "layers" as const,
            meta: s.date ? ago(s.date) : "",
            title: s.message,
            click: () =>
              props.at.compare({
                title: s.message,
                from: `${s.sha}^1`,
                to: s.sha,
                also: `${s.sha}^3`,
              }),
            menu: () => stashMenu(r, s),
          })),
      () => [{ label: "Stash my changes, or bring one back…", run: () => void openStashes(r) }],
    );
    const kept = compares()[r] ?? [];
    section(
      "compare",
      "Comparisons",
      kept.length,
      true,
      () =>
        kept
          .filter((c) => match(q, compareName(c)))
          .map((c) => ({
            key: `compare:${c.from}:${c.to}`,
            label: compareName(c),
            depth: 1,
            icon: "layers" as const,
            title: `What ${c.to ? point(c.to) : "the files now"} ${c.to ? "has" : "have"} different from ${point(c.from)}`,
            click: () => props.at.compare({ title: "", ...c }),
            menu: (): MenuEntry[] => [
              ...(c.to
                ? [
                    {
                      label: "The other way round",
                      run: () => props.at.compare({ title: "", from: c.to, to: c.from }),
                    },
                  ]
                : []),
              { label: "Remove from the list", run: () => dropCompare(r, c) },
            ],
          })),
      () => [
        {
          label: "Remove all",
          run: () => {
            for (const c of kept) dropCompare(r, c);
          },
        },
      ],
    );
    const removed = d.ghosts;
    section(
      "tree",
      "Worktrees",
      d.trees.length > 1 || removed.length ? d.trees.length : 0,
      true,
      () => [
        ...d.trees
          .filter((w) => match(q, `${w.branch ?? ""} ${short(w.path)}`))
          .map((w) => ({
            key: `tree:${w.path}`,
            label: w.branch ?? w.sha?.slice(0, 8) ?? short(w.path),
            depth: 1,
            icon: "folder" as const,
            here: w.current,
            gone: w.missing,
            meta: w.missing ? "folder is gone" : short(w.path),
            title: w.path,
            click: () => w.branch && props.at.showRev(w.branch),
            menu: () => worktreeMenu(r, w),
          })),
        ...removed
          .filter((g) => match(q, `${g.branch} ${g.repo}`))
          .map((g) => ({
            key: `ghost:${g.id}`,
            label: g.branch,
            depth: 1,
            icon: "trash" as const,
            gone: true,
            meta: `${g.repo}, removed`,
            title: "Removed; it can come back",
            enter: () => bringBack(g, loadSpaces),
            menu: (): MenuEntry[] => [
              { label: "Bring it back…", run: () => bringBack(g, loadSpaces) },
            ],
          })),
      ],
    );
    section(
      "tag",
      "Tags",
      d.tags.length,
      false,
      () =>
        tree("tag", d.tags, (t) => ({
          icon: "target",
          meta: ago(t.date),
          title: `${t.name}\n${t.subject}`,
          click: () => props.at.showRev(t.name, t.sha),
          menu: () => tagMenu(r, t),
        })),
      () => [{ label: "New tag on this commit…", run: () => newTag(r, "HEAD") }],
    );
    return out;
  });

  const at = createMemo(() => rows().findIndex((x) => x.key === on()));
  const choose = (x: Row) => {
    setOn(x.key);
    if (x.open !== undefined) flip(x.key);
    else x.click?.();
  };
  const go = (i: number) => {
    const to = Math.max(0, Math.min(rows().length - 1, i));
    setOn(rows()[to]?.key ?? "");
    revealRow(list, to, ROW);
  };
  const keys = (e: KeyboardEvent) => {
    const x = rows()[at()];
    if (e.key === "ArrowDown") go(at() + 1);
    else if (e.key === "ArrowUp") go(at() - 1);
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(rows().length - 1);
    else if (x && (e.key === "Enter" || e.key === " ")) choose(x);
    else if (x && e.key === "ArrowRight" && x.open === false) flip(x.key);
    else if (x && e.key === "ArrowLeft") {
      if (x.open) flip(x.key);
      else {
        let up = at() - 1;
        while (up > 0 && (rows()[up]?.depth ?? 0) >= x.depth) up--;
        go(up);
      }
    } else if (x?.menu && (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey))) {
      const box = list?.querySelector(`#git-${at()}`)?.getBoundingClientRect();
      if (box) openContextMenu(box.left + 24, box.bottom, x.menu());
    } else return;
    e.preventDefault();
  };

  return (
    <>
      <div class="git-side" style={{ "flex-basis": `${width()}px` }}>
        <div class="git-side-top">
          <div class="fbox">
            <Icon name="filter" size={14} />
            <input
              aria-label="Filter branches, tags and stashes"
              placeholder="Filter"
              spellcheck={false}
              value={filter()}
              onInput={(e) => setFilter(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape" && filter()) {
                  e.stopPropagation();
                  setFilter("");
                }
                if (e.key !== "ArrowDown") return;
                e.preventDefault();
                list?.focus();
                go(Math.max(0, at()));
              }}
            />
          </div>
          <button type="button" class="btn sm" onClick={() => void startWork(root())}>
            Start work
          </button>
          <button
            type="button"
            class="icon-btn"
            title="More"
            aria-label="More"
            onClick={(e) => {
              const box = e.currentTarget.getBoundingClientRect();
              const d = all.latest;
              openContextMenu(box.left, box.bottom + 2, [
                { label: "New branch…", run: () => newBranch(root()) },
                { label: "New tag…", run: () => newTag(root(), "HEAD") },
                { label: "Stashes…", run: () => void openStashes(root()) },
                "-",
                { label: "Undo a Git action…", run: () => void openUndoList(root()) },
                { label: "Find a lost commit…", run: () => void openLost(root()) },
                "-",
                { label: "Timeline of this repository", run: () => openTimeline(root()) },
                "-",
                {
                  label: "Clean up merged branches…",
                  disabled: !d,
                  run: () => d && cleanUp(root(), d.b),
                },
                { label: "Naming and branching rules…", run: openRules },
              ]);
            }}
          >
            <Icon name="more" size={14} />
          </button>
        </div>
        <Show
          when={rows().length}
          fallback={
            <div class="view-empty">
              {all.error
                ? String((all.error as Error).message ?? all.error)
                : filter()
                  ? "Nothing fits."
                  : "Reading the branches…"}
            </div>
          }
        >
          <VirtualList
            items={rows()}
            rowHeight={ROW}
            role="tree"
            label="Branches, stashes, worktrees and tags"
            class="git-side-list"
            activeId={at() >= 0 ? `git-${at()}` : undefined}
            ref={(el) => {
              list = el;
            }}
            onKeyDown={keys}
          >
            {(x, i) => (
              <button
                type="button"
                role="treeitem"
                id={`git-${i}`}
                tabIndex={-1}
                aria-level={x.depth + 1}
                aria-selected={on() === x.key}
                aria-expanded={x.open}
                class="row tree-row git-row"
                classList={{ on: on() === x.key, head: x.head, here: x.here, gone: x.gone }}
                style={{ "padding-left": `${8 + x.depth * 14}px` }}
                title={x.title}
                onClick={() => choose(x)}
                onDblClick={() => x.enter?.()}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setOn(x.key);
                  if (x.menu) openContextMenu(e.clientX, e.clientY, x.menu());
                }}
              >
                <Show when={x.open !== undefined}>
                  <Icon name="chevron" size={12} class={x.open ? "" : "rot"} />
                </Show>
                <Show when={x.icon}>{(n) => <Icon name={n()} size={14} />}</Show>
                <Mid text={x.label} class="git-name" />
                <span class="meta truncate">{x.meta}</span>
              </button>
            )}
          </VirtualList>
        </Show>
      </div>
      <Grip
        label="Width of the branches"
        size={width()}
        min={180}
        max={560}
        grows="right"
        set={setWidth}
      />
    </>
  );
}

export function GitPage(props: ViewProps) {
  return <Log {...props} side={(at) => <Side at={at} />} />;
}
