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
  repoRoots,
  showPull,
  type Trouble,
  unread,
  waits,
} from "../core/pulls";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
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
      const roots = await repoRoots(w);
      const list = await call<{ repos: RepoPulls[] }>("pulls.list", { roots, kept: true }, 60_000);
      return { ...list, of: w.root };
    },
  );
  const [fresh] = createRead(
    () => {
      const w = at();
      return w ? { ...w, tick: tick(), keys: keysTick(), done: pullsTick() } : null;
    },
    async (w) => {
      const roots = await repoRoots(w);
      const list = await call<{ repos: RepoPulls[] }>("pulls.list", { roots, quiet }, 180_000);
      quiet = true;
      return { ...list, of: w.root };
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
    const here = at()?.root;
    const f = fresh.error ? undefined : fresh.latest;
    if (f?.of === here) return f?.repos;
    const k = kept.error ? undefined : kept.latest;
    return k?.of === here ? k?.repos : undefined;
  });
  /** One repository alone; kept while the list is open. */
  const [one, setOne] = createSignal("");
  const chosen = () => (repos() ?? []).find((r) => `${r.server}/${r.repo}` === one());
  const all = createMemo(() => {
    const c = chosen();
    return parts(c ? [c] : (repos() ?? []), filter());
  });
  /** One line for each thing in the way, however many repositories it stops. */
  const troubles = createMemo(() => {
    const by = new Map<string, { t: Trouble; server: string; n: number; at: number | null }>();
    for (const r of repos() ?? []) {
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
    if (ref) void openPull(ref);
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
        <button
          type="button"
          class="icon-btn"
          title="New pull request"
          aria-label="New pull request"
          disabled={!repos()?.length}
          onClick={fresher}
        >
          <Icon name="plus" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Read again"
          aria-label="Read the pull requests again"
          disabled={fresh.loading}
          onClick={refresh}
        >
          <Icon name="reload" size={14} />
        </button>
      </div>
      <Show when={(repos()?.length ?? 0) > 1}>
        <div class="pull-bar">
          <Choice
            label="Repository"
            value={one()}
            choose={setOne}
            options={[
              { value: "", label: "All repositories" },
              ...(repos() ?? []).map((r) => ({
                value: `${r.server}/${r.repo}`,
                label: r.repo,
                meta: r.total ? String(r.total) : undefined,
              })),
            ]}
          />
        </div>
      </Show>
      <Show when={repos()?.length}>
        <div class="segmented pull-parts">
          <For each={all().map((x) => x.id)}>
            {(id) => (
              <button
                type="button"
                class="btn sm"
                classList={{ on: shown() === id }}
                aria-pressed={shown() === id}
                title={all().find((x) => x.id === id)?.title}
                onClick={() => setPicked(id)}
              >
                <span class="truncate">{TABS[id][0]}</span>
                <span class="meta num">{all().find((x) => x.id === id)?.total}</span>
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
          when={repos()?.length}
          fallback={
            <div class="view-empty">
              {fresh.loading || kept.loading
                ? "Looking for pull requests…"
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
