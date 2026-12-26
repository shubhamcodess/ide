/**
 * Pull requests (U4e): of every repository in the workspace, by what they
 * want from the person. What was read last is there at once; the servers are
 * asked behind it.
 */
import { createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { keysTick } from "../core/access";
import { ago } from "../core/estate";
import { ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { openNewPull } from "../core/newPull";
import { openWeb } from "../core/os";
import { openPicker } from "../core/palette";
import {
  markSeen,
  openPull,
  type Part,
  parts,
  plain,
  pullRef,
  pullsTick,
  type RepoPulls,
  type Row,
  remedy,
  reposHere,
  rootHere,
  showPull,
  type Trouble,
  unread,
  waits,
} from "../core/pulls";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { repoHere } from "../core/running";
import { copyText } from "../editor/gitActions";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Choice } from "./Choice";
import { DiffStat } from "./diff";

/** While the list is on screen, it is read again now and then. */
const EVERY = 5 * 60_000;
/** The parts as short tabs, and what an empty one says. */
const TABS = {
  asked: ["Review", "Nothing waits for your review."],
  own: ["Mine", "You have no open pull request."],
  given: ["Assigned", "Nothing is assigned to you."],
  all: ["All", "No open pull request."],
} as const;
/** What was read less than this long ago is not asked for again by itself. */
const FRESH = 3 * 60_000;
const ALL = "*";
const LAST = "ui.pulls.last:";
/** Rows drawn at once in one part. */
const SHOWN = 100;

export function Pulls() {
  const [filter, setFilter] = createSignal("");
  const [tick, setTick] = createSignal(0);
  let quiet = true;
  const refresh = () => {
    quiet = false;
    setTick(tick() + 1);
  };
  const at = () => {
    const w = ws();
    return w?.root ? { root: w.root, space: w.space } : null;
  };
  const [kept] = createRead(
    () => at(),
    async (w) => {
      const found = await reposHere(w);
      const roots = found.flatMap((r) => r.worktrees[0]?.path ?? []);
      const list = await call<{ repos: RepoPulls[] }>("pulls.list", { roots, kept: true }, 60_000);
      return { ...list, found, of: w.root };
    },
  );
  const idOf = (r: { server: string; repo: string }) => `${r.server}/${r.repo}`;
  const known = createMemo(() => {
    const k = kept.error ? undefined : kept.latest;
    return k?.of === at()?.root ? k : undefined;
  });
  /**
   * The repository that is shown: the one picked here, else the one worked in,
   * else the last one looked at. Only that one is asked for on the server.
   */
  const [picks, setPicks] = createSignal<Record<string, string>>({});
  const one = createMemo(() => {
    const k = known();
    const w = at();
    if (!k || !w) return "";
    const pick = picks()[w.root];
    if (pick === ALL || k.repos.some((r) => idOf(r) === pick)) return pick ?? "";
    const here = rootHere(k.found, repoHere()?.root ?? w.root);
    const mine = k.repos.find((r) => r.root === here);
    if (mine) return idOf(mine);
    const last = localStorage.getItem(`${LAST}${w.root}`);
    return k.repos.some((r) => idOf(r) === last) ? (last ?? "") : "";
  });
  const setOne = (id: string) => {
    const w = at();
    if (!w) return;
    setPicks({ ...picks(), [w.root]: id });
    if (id !== ALL) localStorage.setItem(`${LAST}${w.root}`, id);
  };
  const stamp = () => `${tick()}:${keysTick()}:${pullsTick()}`;
  let read = stamp();
  const [fresh] = createRead(
    () => {
      const [k, w, id] = [known(), at(), one()];
      if (!k || !w || !id) return null;
      const want = k.repos.filter((r) => id === ALL || idOf(r) === id);
      return { root: w.root, roots: want.map((r) => r.root), stamp: stamp() };
    },
    async (w) => {
      const asked = w.stamp !== read;
      read = w.stamp;
      const list = (more: object) =>
        call<{ repos: RepoPulls[] }>("pulls.list", { roots: w.roots, ...more }, 180_000);
      if (!asked) {
        // Read a moment ago: looked at again without asking the server.
        const now = await list({ kept: true });
        const young = (r: RepoPulls) => Date.now() - (r.at ?? 0) * 1000 < FRESH;
        if (now.repos.every(young)) return { ...now, of: w.root };
      }
      const got = await list({ quiet });
      quiet = true;
      return { ...got, of: w.root };
    },
  );
  onMount(() => {
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") setTick(tick() + 1);
    }, EVERY);
    onCleanup(() => clearInterval(timer));
  });
  // Another folder's list is never shown as this one's.
  const repos = createMemo(() => {
    const f = fresh.error ? undefined : fresh.latest;
    const now = new Map((f?.of === at()?.root ? f?.repos : [])?.map((r) => [idOf(r), r]));
    return known()?.repos.map((r) => now.get(idOf(r)) ?? r);
  });
  const chosen = () => (repos() ?? []).find((r) => idOf(r) === one());
  const inView = () => (one() === ALL ? (repos() ?? []) : [chosen() ?? []].flat());
  const all = createMemo(() => parts(inView(), filter()));
  /** One line for each thing in the way, however many repositories it stops. */
  const troubles = createMemo(() => {
    const by = new Map<string, { t: Trouble; server: string; n: number; at: number | null }>();
    for (const r of inView()) {
      if (!r.problem) continue;
      const id = `${r.server} ${r.problem.message}`;
      const old = by.get(id);
      by.set(id, { t: r.problem, server: r.server, n: (old?.n ?? 0) + 1, at: r.at });
    }
    return [...by.values()];
  });
  /** The tab the person chose; until then, the first with something in it. */
  const [picked, setPicked] = createSignal<Part["id"] | null>(null);
  // What is typed is looked for in everything.
  const shown = createMemo(() => {
    if (filter().trim()) return "all";
    return picked() ?? all().find((x) => x.rows.length)?.id ?? "all";
  });
  const part = () => all().find((x) => x.id === shown());
  const rows = () => part()?.rows ?? [];
  const [whole, setWhole] = createSignal("");
  const go = (p: Row) => {
    markSeen(p);
    showPull(p);
  };
  const fresher = () => {
    const c = chosen();
    const all = c ? [c] : (repos() ?? []);
    const [first] = all;
    if (first && all.length === 1) return openNewPull(first.root);
    openPicker({
      title: "New pull request in",
      placeholder: "Which repository",
      items: () =>
        all.map((r) => ({
          id: `${r.server}/${r.repo}`,
          label: r.repo,
          run: () => openNewPull(r.root),
        })),
    });
  };
  const enter = () => {
    const ref = pullRef(filter());
    const [first] = all()[3]?.rows ?? [];
    const c = chosen();
    if (ref && !ref.repo && c) showPull({ ...c, number: ref.number });
    else if (ref) void openPull(ref);
    else if (filter().trim() && first) go(first);
  };

  const Line = (p: { r: () => Row }) => {
    const w = () => waits(p.r());
    return (
      <button
        type="button"
        class="row pull-row"
        title={`${p.r().title}\n${p.r().head} into ${p.r().base}`}
        onClick={() => go(p.r())}
        onContextMenu={(e) => {
          e.preventDefault();
          const r = p.r();
          openContextMenu(e.clientX, e.clientY, [
            { label: "Open", run: () => go(r) },
            { label: "Open on GitHub", run: () => void openWeb(r.url) },
            "-",
            { label: "Copy link", run: () => void copyText(r.url, "Link") },
            { label: "Copy branch name", run: () => void copyText(r.head, "Branch name") },
          ]);
        }}
      >
        <Icon name="pull" size={14} class={`pull-mark ${w().tone}`} />
        <span class="pull-text">
          <span class="pull-top" classList={{ strong: unread(p.r()) }}>
            {p.r().title}
          </span>
          <span class="pull-under">
            <span class="truncate">
              {p.r().repo.split("/").pop()} #{p.r().number} · {p.r().author} · {ago(p.r().updated)}
            </span>
          </span>
          <span class="pull-under">
            <span class={`pull-state grow truncate ${w().tone}`}>{w().text}</span>
            <DiffStat added={p.r().added} removed={p.r().removed} />
          </span>
        </span>
      </button>
    );
  };

  return (
    <div class="home pulls">
      <div class="pull-bar">
        <Choice
          label="Repository"
          value={one()}
          none={repos() ? "Choose a repository" : "Looking…"}
          choose={setOne}
          options={[
            ...(repos() ?? []).map((r) => ({
              value: idOf(r),
              label: r.repo,
              meta: r.total ? String(r.total) : undefined,
            })),
            ...((repos()?.length ?? 0) > 1 ? [{ value: ALL, label: "All repositories" }] : []),
          ]}
        />
        <button
          type="button"
          class="icon-btn"
          title="New pull request"
          aria-label="New pull request"
          disabled={!repos()?.length}
          onClick={fresher}
        >
          <Icon name="plus" size={16} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Read again"
          aria-label="Read the pull requests again"
          disabled={fresh.loading || !one()}
          onClick={refresh}
        >
          <Icon name="reload" size={16} />
        </button>
      </div>
      <div class="pull-bar">
        <div class="fbox grow">
          <Icon name="search" size={14} />
          <input
            aria-label="Filter pull requests"
            placeholder="Filter, or paste a link or #12"
            spellcheck={false}
            value={filter()}
            onInput={(e) => setFilter(e.currentTarget.value)}
            onKeyDown={(e) => e.key === "Enter" && enter()}
          />
        </div>
      </div>
      <Show when={one()}>
        <div class="segmented pull-parts">
          <For each={all().map((x) => x.id)}>
            {(id) => (
              <button
                type="button"
                class="btn"
                classList={{ on: shown() === id }}
                aria-pressed={shown() === id}
                title={all().find((x) => x.id === id)?.title}
                onClick={() => setPicked(id)}
              >
                <span class="truncate">{TABS[id][0]}</span>
                <Show when={all().find((x) => x.id === id)?.total}>
                  {(n) => <span class="meta num">{n()}</span>}
                </Show>
              </button>
            )}
          </For>
        </div>
      </Show>
      <div class="scroll grow">
        <For each={troubles()}>
          {(x) => {
            const fix = remedy(x.t, x.server, refresh);
            return (
              <div class="pull-trouble">
                <Icon name="warning" size={14} />
                <span class="grow" title={x.t.message}>
                  {x.t.kind === "unseen"
                    ? `None of your accounts opens ${x.t.owner}.`
                    : plain(x.t.message)}
                  <Show when={x.n > 1}> ({x.n} repositories)</Show>
                  <Show when={x.at}>
                    {(at) => <span class="fg3"> Shown as read {ago(at())}.</span>}
                  </Show>
                </span>
                <button type="button" class="btn sm" onClick={fix.run}>
                  {fix.label}
                </button>
              </div>
            );
          }}
        </For>
        <Show when={fresh.error}>
          <div class="pull-trouble">
            <Icon name="warning" size={14} />
            <span class="grow">{plain(String(fresh.error?.message))}</span>
            <button type="button" class="btn sm" onClick={refresh}>
              Try again
            </button>
          </div>
        </Show>
        <Show
          when={one()}
          fallback={
            <div class="view-empty">
              {kept.loading
                ? "Looking for repositories…"
                : repos()?.length
                  ? "Choose a repository above, or open a file of one."
                  : "No repository here has a server with pull requests."}
            </div>
          }
        >
          <Rows
            each={whole() === shown() ? rows() : rows().slice(0, SHOWN)}
            by={(r) => `${r.server}/${r.repo}#${r.number}`}
            fallback={
              <div class="view-empty">
                {fresh.loading && !fresh.latest
                  ? "Asking the server…"
                  : filter().trim()
                    ? "Nothing matches."
                    : TABS[shown()][1]}
              </div>
            }
          >
            {(r) => <Line r={r} />}
          </Rows>
          <Show when={rows().length > SHOWN && whole() !== shown()}>
            <button type="button" class="btn ghost sm" onClick={() => setWhole(shown())}>
              Show the other {rows().length - SHOWN}
            </button>
          </Show>
        </Show>
      </div>
    </div>
  );
}
