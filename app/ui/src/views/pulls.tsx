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
import { openWeb } from "../core/os";
import {
  markSeen,
  openPull,
  parts,
  pullRef,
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
import { DiffStat } from "./diff";

/** While the list is on screen, it is read again now and then. */
const EVERY = 5 * 60_000;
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
      return w ? { ...w, tick: tick(), keys: keysTick() } : null;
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
  const [open, setOpen] = createSignal<Record<string, boolean>>({ asked: true, own: true });
  const isOpen = (id: string) => !!filter().trim() || !!open()[id];
  const [whole, setWhole] = createSignal("");
  const go = (p: Row) => {
    markSeen(p);
    showPull(p);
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
        <span class="pull-top">
          <span class="truncate grow" classList={{ strong: unread(p.r()) }}>
            {p.r().title}
          </span>
          <DiffStat added={p.r().added} removed={p.r().removed} />
        </span>
        <span class="pull-under">
          <span class="truncate grow">
            {p.r().repo.split("/").pop()} #{p.r().number} · {p.r().author} · {ago(p.r().updated)}
          </span>
          <span class={`pull-state ${w().tone}`}>{w().text}</span>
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
          <select
            class="input grow"
            aria-label="Repository"
            value={one()}
            onChange={(e) => setOne(e.currentTarget.value)}
          >
            <option value="">All repositories</option>
            <For each={repos()}>
              {(r) => (
                <option
                  value={`${r.server}/${r.repo}`}
                  selected={one() === `${r.server}/${r.repo}`}
                >
                  {r.repo}
                </option>
              )}
            </For>
          </select>
        </div>
      </Show>
      <div class="scroll grow">
        <For each={troubles()}>
          {(x) => {
            const fix = remedy(x.t, x.server, refresh);
            return (
              <div class="pull-trouble">
                {x.t.message}{" "}
                <Show when={x.at}>
                  {(at) => <span class="fg3">Shown as read {ago(at())}. </span>}
                </Show>
                <Show when={x.n > 1}>
                  <span class="fg3">({x.n} repositories) </span>
                </Show>
                <button type="button" class="log-ref" onClick={fix.run}>
                  {fix.label}
                </button>
              </div>
            );
          }}
        </For>
        <Show when={fresh.error}>
          <div class="pull-trouble">{String(fresh.error?.message)}</div>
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
          <For each={["asked", "own", "given", "all"]}>
            {(id) => {
              const part = () => all().find((x) => x.id === id);
              const rows = () => part()?.rows ?? [];
              return (
                <section class="space">
                  <div class="space-head">
                    <button
                      type="button"
                      class="space-toggle"
                      aria-expanded={isOpen(id)}
                      onClick={() => setOpen({ ...open(), [id]: !open()[id] })}
                    >
                      <Icon name="chevron" size={12} class={isOpen(id) ? "" : "rot"} />
                      <span class="strong">{part()?.title}</span>
                      <span class="meta">{part()?.total}</span>
                    </button>
                  </div>
                  <Show when={isOpen(id)}>
                    <Rows
                      each={whole() === id ? rows() : rows().slice(0, SHOWN)}
                      by={(r) => `${r.server}/${r.repo}#${r.number}`}
                      fallback={
                        <div class="pull-none">
                          {fresh.loading && !fresh.latest ? "Asking the server…" : "Nothing here."}
                        </div>
                      }
                    >
                      {(r) => <Line r={r} />}
                    </Rows>
                    <Show when={rows().length > SHOWN && whole() !== id}>
                      <button type="button" class="btn ghost sm" onClick={() => setWhole(id)}>
                        Show the other {rows().length - SHOWN}
                      </button>
                    </Show>
                  </Show>
                </section>
              );
            }}
          </For>
        </Show>
      </div>
    </div>
  );
}
