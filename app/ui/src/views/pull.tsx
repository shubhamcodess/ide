/**
 * One pull request (U4e). Its text and checks come from the server; its files
 * and commits through git, so those are there with an SSH key alone.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { failed, keysTick, remote } from "../core/access";
import { ago } from "../core/estate";
import { openFolder, openView, setViewProps, ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import {
  bumpPulls,
  markSeen,
  type PullAnswer,
  plain,
  pullsTick,
  type Run,
  remedy,
  type Trouble,
  waits,
} from "../core/pulls";
import { createRead } from "../core/read";
import { loadReview, reviewOf, showReview } from "../core/review";
import { call } from "../core/rpc";
import { setSeek, talkOf } from "../core/talk";
import { copyText } from "../editor/gitActions";
import type { LogCommit } from "../editor/graph";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Markdown } from "../kit/Markdown";
import { type FileDiff, FileList, type Shown } from "./commitDetail";
import { Diff } from "./diff";
import { MergeBox, type Stands, type Turn, turn } from "./merge";
import type { ViewProps } from "./registry";
import { TalkList } from "./talk";

interface Code {
  head: string;
  from: string;
  base: string;
  files: FileDiff[];
  commits: LogCommit[];
}
type Tab = "overview" | "files" | "comments" | "commits" | "checks";
const COMMITS = 250;
/** What a page held when its tab went behind another: the way back is instant and in the same place. */
interface Held {
  read: number;
  said?: PullAnswer;
  code?: Code;
  tab: Tab;
  path: string;
  only: LogCommit | null;
}
const held = new Map<string, Held>();
const FRESH = 3 * 60_000;
const [width, setWidth] = remembered("pull.files", 280);

const WORD: Record<Run["state"], string> = {
  pass: "passed",
  fail: "failed",
  running: "running",
  skipped: "skipped",
};
const REVIEW: Record<string, string> = {
  approved: "approved",
  changes_requested: "asked for changes",
  commented: "commented",
  dismissed: "dismissed",
};
/** `1 min 20 s`; nothing while it runs or when the server does not say. */
export function took(r: Pick<Run, "started" | "ended">): string {
  const s = Math.round((Date.parse(r.ended ?? "") - Date.parse(r.started ?? "")) / 1000);
  if (!(s >= 0)) return "";
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  return m < 60
    ? `${m} min${s % 60 ? ` ${s % 60} s` : ""}`
    : `${Math.floor(m / 60)} h ${m % 60} min`;
}

export function PullView(props: ViewProps) {
  const root = () => props.view.props?.root ?? "";
  const number = () => Number(props.view.props?.number);
  const [tick, setTick] = createSignal(0);
  const refresh = () => setTick(tick() + 1);
  const id = `${root()}#${number()}`;
  const last = held.get(id);
  const mine: Held = last ?? { read: 0, tab: "overview", path: "", only: null };
  held.set(id, mine);
  const young = () => Date.now() - mine.read < FRESH;
  const web = (url: string) => void openWeb(url).catch((e) => failed(e));

  const [said] = createRead(
    () => ({ root: root(), number: number(), tick: tick(), keys: keysTick() }),
    async (q) => {
      if (!q.tick && mine.said && !mine.said.problem && young()) return mine.said;
      const a = await call<PullAnswer>("pulls.get", { root: q.root, number: q.number }, 60_000);
      mine.said = a;
      mine.read = Date.now();
      return a;
    },
  );
  const answer = () => (said.error ? undefined : said.latest);
  const pull = () => answer()?.pull;
  // Something was done to it from here, on this page or another.
  createEffect(on(pullsTick, refresh, { defer: true }));

  /** Whether and how it can be merged. GitHub works that out after each push: asked a few times. */
  const [asks, setAsks] = createSignal(0);
  const [plan] = createRead(
    () => {
      const [a, p] = [answer(), pull()];
      if (!a || !p || a.problem || p.state === "merged") return null;
      return {
        root: root(),
        number: number(),
        sha: p.sha,
        state: p.state,
        tick: tick(),
        asks: asks(),
      };
    },
    async (q) => {
      const s = await call<Stands>("pulls.merge.plan", { root: q.root, number: q.number }, 60_000);
      return { ...s, of: q.sha };
    },
  );
  const stands = () => {
    const s = plan.error ? undefined : plan.latest;
    const p = pull();
    return s && !s.problem && p && p.state !== "merged" && s.of === p.sha ? s : undefined;
  };
  let left = 4;
  createEffect(
    on(stands, (s) => {
      if (!s?.unknown) left = 4;
      else if (left-- > 0) {
        const timer = setTimeout(() => setAsks((n) => n + 1), 3000);
        onCleanup(() => clearTimeout(timer));
      }
    }),
  );
  const to = (t: Turn) => {
    const s = stands();
    if (s) void turn({ root: root(), number: number() }, s.head, t, bumpPulls);
  };
  const [starting, setStarting] = createSignal(false);
  /** Runs one job of the checks again, or everything that failed. */
  const again = async (which: Run[]) => {
    setStarting(true);
    const one = which.length === 1;
    const runs = one ? which : [...new Map(which.map((r) => [r.run, r])).values()];
    let done = 0;
    for (const r of runs) {
      try {
        const a = await call<{ problem?: Trouble }>(
          "pulls.checks.rerun",
          { root: root(), run: r.run, job: one ? r.job : undefined },
          60_000,
        );
        if (a.problem) notify({ kind: "error", text: plain(a.problem.message) });
        else done++;
      } catch (e) {
        failed(e);
      }
    }
    if (done) {
      notify({
        kind: "success",
        text: one ? `${which[0]?.name} runs again.` : "The failed checks run again.",
      });
      // The server needs a moment to show them as running.
      setTimeout(bumpPulls, 2500);
    }
    setStarting(false);
  };
  const lost = () => (pull()?.runs ?? []).filter((r) => r.state === "fail" && r.run);
  createEffect(() => {
    const [p, a] = [pull(), answer()];
    if (p && a) markSeen({ repo: a.repo, number: p.number, updated: p.updated });
  });

  // The files wait for the server's word on the base, but do not need it.
  const [code] = createRead(
    () => {
      const a = answer();
      if (!a && !said.error) return null;
      if (a?.problem?.kind === "gone") return null;
      const p = a?.pull;
      return {
        root: root(),
        number: number(),
        remote: a?.remote,
        base: p?.base,
        base_sha: p?.base_sha,
        sha: p?.sha,
        kept: a?.problem?.kind === "offline",
        tick: tick(),
      };
    },
    async ({ tick: _, sha, ...q }): Promise<Code> => {
      // The same commit has the same files; nothing to fetch.
      if (mine.code && sha && mine.code.head === sha && mine.code.base === q.base) return mine.code;
      const got = await remote<{ head: string; from: string; base: string }>(
        "git.fetch.pull",
        q,
        refresh,
      );
      const [d, l] = await Promise.all([
        call<{ files: FileDiff[] }>(
          "git.diff",
          { root: q.root, from: got.from, to: got.head, context: 0 },
          60_000,
        ),
        call<{ commits: LogCommit[] }>("git.log", {
          root: q.root,
          rev: `${got.from}..${got.head}`,
          limit: COMMITS,
        }),
      ]);
      mine.code = { ...got, files: d.files, commits: l.commits };
      return mine.code;
    },
  );
  const at = () => (code.error ? undefined : code.latest);

  const [tab, setTab] = createSignal<Tab>(mine.tab);
  /** One commit of it alone, instead of everything. */
  const [only, setOnly] = createSignal<LogCommit | null>(mine.only);
  const [single] = createRead(
    () => {
      const c = only();
      return c ? { root: root(), rev: c.sha } : null;
    },
    (q) => call<Shown>("git.show", { ...q, context: 0 }),
  );
  const files = createMemo(() => {
    const c = only();
    if (!c) return at()?.files;
    const s = single.error ? undefined : single.latest;
    return s?.commit.sha === c.sha ? s.files : undefined;
  });
  const [path, setPath] = createSignal(mine.path);
  createEffect(() => {
    mine.tab = tab();
    mine.only = only();
    mine.path = path();
  });
  const file = createMemo(() => files()?.find((f) => f.path === path()) ?? null);
  createEffect(
    on(files, (f) => {
      if (f && !f.some((x) => x.path === path())) setPath(f.find((x) => !x.binary)?.path ?? "");
    }),
  );
  /** The comparison of the chosen file; the same object while nothing in it changes. */
  const shown = createMemo(
    () => {
      const [f, a, c] = [file(), at(), only()];
      if (!f || !a) return null;
      return {
        mode: "commit",
        root: root(),
        path: f.path,
        old: f.old_path ?? f.path,
        rev: c ? c.sha : a.head,
        base: c ? (c.parents[0] ?? "") : a.from,
        name: c ? c.sha.slice(0, 8) : `#${number()}`,
        baseName: c ? "Before it" : a.base,
        // One commit alone is not what a comment is about.
        ...(c ? {} : { pull: String(number()), from: a.from }),
      } as Record<string, string>;
    },
    null,
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );

  createEffect(() => {
    const a = answer();
    const title = a && `${a.repo.split("/").pop()} #${number()}`;
    if (title && props.view.props?.title !== title)
      setViewProps(props.view.id, { ...props.view.props, title });
  });

  const [opening, setOpening] = createSignal(false);
  /** The pull request's own folder: fetched, opened, the person's work untouched. */
  const review = async () => {
    const a = answer();
    const p = pull();
    if (!a || reviewOf(root())?.number === number()) return showReview();
    setOpening(true);
    try {
      const got = await remote<{ head: string; from: string; base: string }>(
        "git.fetch.pull",
        {
          root: root(),
          number: number(),
          remote: a.remote,
          base: p?.base,
          base_sha: p?.base_sha,
          kept: a.problem?.kind === "offline",
        },
        () => void review(),
      );
      const open = await call<{ path: string }>(
        "git.review.open",
        {
          root: root(),
          number: number(),
          remote: a.remote,
          head: got.head,
          from: got.from,
          base: got.base,
          server: a.server,
          repo: a.repo,
          title: p?.title,
          fork: p?.fork,
        },
        180_000,
      );
      openFolder(open.path, {
        name: `Review ${a.repo.split("/").pop()} #${number()}`,
        // A review opened from a review leads back to where the first one came from.
        from: reviewOf(ws()?.root) ? ws()?.from : ws()?.id,
      });
      await loadReview(open.path);
      showReview();
      openView("files", { singleton: true });
    } catch (e) {
      failed(e);
    }
    setOpening(false);
  };

  const people = () => {
    const p = pull();
    if (!p) return [];
    const said = p.reviews.filter((r) => r.who !== p.author);
    return [
      ...said.map((r) => ({ who: r.who, text: REVIEW[r.state] ?? r.state })),
      ...p.reviewers
        .filter((w) => !said.some((r) => r.who === w))
        .map((who) => ({ who, text: "asked" })),
      ...(p.teams ? [{ who: p.teams === 1 ? "A team" : `${p.teams} teams`, text: "asked" }] : []),
    ];
  };
  const runs = () => pull()?.runs ?? [];
  const talk = () => talkOf({ root: root(), number: number() });
  const talks = () => {
    const t = talk();
    const waiting = t?.drafts.filter((d) => d.kind !== "summary").length ?? 0;
    const n = (t?.threads.length ?? pull()?.threads ?? 0) + waiting;
    return t || pull() ? n : undefined;
  };
  const failedRuns = () => runs().filter((r) => r.state === "fail").length;
  const count = (n: number | undefined) => (n === undefined ? "" : ` ${n}`);
  const Tab = (p: { id: Tab; label: string; n?: number }) => (
    <button
      type="button"
      class="btn sm"
      classList={{ on: tab() === p.id }}
      aria-pressed={tab() === p.id}
      onClick={() => setTab(p.id)}
    >
      {p.label}
      {count(p.n)}
    </button>
  );
  const NoCode = () => (
    <div class="view-empty">
      {code.error
        ? `The files could not be fetched: ${code.error.message.split("fatal: ").pop()}`
        : answer()?.problem?.kind === "gone"
          ? "There is nothing to fetch."
          : "Fetching the pull request…"}
      <Show when={code.error}>
        {" "}
        <button type="button" class="log-ref" onClick={refresh}>
          Try again
        </button>
      </Show>
    </div>
  );

  return (
    <div class="pull">
      <header class="pull-head">
        <div class="pull-title">
          <span class="strong truncate" title={pull()?.title}>
            {pull()?.title ?? `Pull request #${number()}`}
          </span>
          <span class="grow" />
          <Show when={reviewOf(root())?.number !== number()}>
            <button
              type="button"
              class="btn primary sm"
              title="In its own folder; your branch and files stay as they are"
              disabled={opening() || !answer()}
              onClick={() => void review()}
            >
              {opening() ? "Opening…" : "Open for review"}
            </button>
          </Show>
          <button
            type="button"
            class="icon-btn"
            title="Read again"
            aria-label="Read this pull request again"
            disabled={said.loading || code.loading}
            onClick={refresh}
          >
            <Icon name="reload" size={14} />
          </button>
          <button
            type="button"
            class="icon-btn"
            title="More"
            aria-label="More for this pull request"
            onClick={(e) => {
              const box = e.currentTarget.getBoundingClientRect();
              const p = pull();
              const head = at()?.head;
              openContextMenu(box.left, box.bottom + 2, [
                { label: "Open on GitHub", disabled: !p, run: () => p && web(p.url) },
                {
                  label: "Copy link",
                  disabled: !p,
                  run: () => p && void copyText(p.url, "Link"),
                },
                {
                  label: "Copy branch name",
                  disabled: !p,
                  run: () => p && void copyText(p.head, "Branch name"),
                },
                {
                  label: "Copy last commit",
                  disabled: !head,
                  run: () => head && void copyText(head, "Commit"),
                },
                ...(stands()?.state === "open"
                  ? ([
                      "-",
                      {
                        label: "Make it a draft",
                        disabled: stands()?.draft || !stands()?.can_change,
                        run: () => to("draft"),
                      },
                      {
                        label: "Close without a merge",
                        danger: true,
                        disabled: !stands()?.can_close,
                        run: () => to("close"),
                      },
                    ] as const)
                  : []),
              ]);
            }}
          >
            <Icon name="more" size={14} />
          </button>
        </div>
        <div class="pull-under">
          <Show when={pull()} fallback={<span>{said.loading ? "Asking the server…" : ""}</span>}>
            {(p) => (
              <>
                <span class={`pull-state ${waits(p()).tone}`}>{waits(p()).text}</span>
                <span class="truncate">
                  {answer()?.repo} #{p().number} · {p().author} · {p().head} into {p().base} ·{" "}
                  {ago(p().updated)}
                </span>
              </>
            )}
          </Show>
        </div>
        <div class="pull-tabs">
          <div class="segmented">
            <Tab id="overview" label="Overview" />
            <Tab id="files" label="Files" n={at()?.files.length ?? pull()?.files} />
            <Tab id="comments" label="Comments" n={talks()} />
            <Tab id="commits" label="Commits" n={at()?.commits.length} />
            <Tab id="checks" label="Checks" n={pull() ? runs().length : undefined} />
          </div>
          <Show when={tab() === "files" && only()}>
            {(c) => (
              <span class="pull-only truncate">
                Only {c().sha.slice(0, 8)} {c().subject}{" "}
                <button type="button" class="log-ref" onClick={() => setOnly(null)}>
                  Show everything
                </button>
              </span>
            )}
          </Show>
        </div>
      </header>
      <Show when={answer()?.problem ?? (said.error ? { message: said.error.message } : null)}>
        {(t) => {
          const fix = () =>
            "kind" in t()
              ? remedy(t() as NonNullable<PullAnswer["problem"]>, answer()?.server ?? "", refresh)
              : { label: "Try again", run: refresh };
          return (
            <div class="pull-trouble">
              <Icon name="warning" size={14} />
              <span class="grow">
                {plain(t().message)}
                <Show when={answer()?.at}>
                  {(when) => <span class="fg3"> Shown as read {ago(when())}.</span>}
                </Show>
              </span>
              <button type="button" class="btn sm" onClick={() => fix().run()}>
                {fix().label}
              </button>
            </div>
          );
        }}
      </Show>
      <Switch>
        <Match when={tab() === "overview"}>
          <div class="pull-body scroll">
            <Show
              when={pull()}
              fallback={
                <div class="view-empty">
                  {said.loading
                    ? "Asking the server…"
                    : answer()?.problem?.kind === "gone"
                      ? ""
                      : "The text and the checks are on the server. Files and commits are here all the same."}
                </div>
              }
            >
              {(p) => (
                <>
                  <dl class="log-facts pull-facts">
                    <dt>Reviews</dt>
                    <dd>
                      <For each={people()} fallback={<span class="fg3">nobody asked</span>}>
                        {(x) => (
                          <span class="pull-fact">
                            {x.who} <span class="fg3">{x.text}</span>
                          </span>
                        )}
                      </For>
                    </dd>
                    <dt>Checks</dt>
                    <dd>
                      <Show when={runs().length} fallback={<span class="fg3">none</span>}>
                        <button type="button" class="log-ref" onClick={() => setTab("checks")}>
                          {failedRuns()
                            ? `${failedRuns()} of ${runs().length} failed`
                            : p().checks === "running"
                              ? "running"
                              : "passed"}
                        </button>
                      </Show>
                    </dd>
                    <Show when={p().assignees.length}>
                      <dt>Assigned to</dt>
                      <dd>{p().assignees.join(", ")}</dd>
                    </Show>
                    <Show when={p().labels.length}>
                      <dt>Labels</dt>
                      <dd>{p().labels.join(", ")}</dd>
                    </Show>
                    <Show when={p().fork}>
                      <dt>From</dt>
                      <dd>a fork, not a branch of this repository</dd>
                    </Show>
                    <Show when={p().threads}>
                      <dt>Threads</dt>
                      <dd>{p().threads}</dd>
                    </Show>
                  </dl>
                  <Show when={stands()}>
                    {(s) => (
                      <MergeBox
                        root={root()}
                        number={number()}
                        repo={answer()?.repo ?? ""}
                        server={answer()?.server ?? ""}
                        s={s()}
                        after={bumpPulls}
                      />
                    )}
                  </Show>
                  <Show
                    when={p().body.trim()}
                    fallback={<div class="pull-none">No description.</div>}
                  >
                    <Markdown text={p().body} open={web} />
                  </Show>
                  <For each={p().talk ?? []}>
                    {(c) => (
                      <section class="pull-said">
                        <div class="talk-who">
                          <span class="strong">{c.who}</span>{" "}
                          <span class="meta">
                            {c.how ? `${REVIEW[c.how] ?? c.how} · ` : ""}
                            {ago(c.at)}
                          </span>
                        </div>
                        <Markdown text={c.body} open={web} />
                      </section>
                    )}
                  </For>
                </>
              )}
            </Show>
          </div>
        </Match>
        <Match when={tab() === "files"}>
          <Show when={files()} fallback={<NoCode />}>
            {(f) => (
              <div class="pull-split">
                <div class="pull-files scroll" style={{ "flex-basis": `${width()}px` }}>
                  <FileList files={f()} open={(x) => setPath(x.path)} chosen={path()} />
                </div>
                <Grip
                  label="Width of the files"
                  size={width()}
                  min={180}
                  max={700}
                  grows="right"
                  set={setWidth}
                />
                <div class="pull-diff">
                  <Show when={shown()} fallback={<div class="view-empty">No text to compare.</div>}>
                    {(p) => (
                      <Diff view={{ id: props.view.id, type: "diff", props: p() }} ws={props.ws} />
                    )}
                  </Show>
                </div>
              </div>
            )}
          </Show>
        </Match>
        <Match when={tab() === "comments"}>
          <Show when={at()} fallback={<NoCode />}>
            {(a) => (
              <div class="pull-body pull-talk scroll">
                <TalkList
                  root={root()}
                  number={number()}
                  head={a().head}
                  from={a().from}
                  go={(x) => {
                    setOnly(null);
                    setPath(x.path);
                    setTab("files");
                    setSeek(x.id);
                  }}
                  sent={refresh}
                />
              </div>
            )}
          </Show>
        </Match>
        <Match when={tab() === "commits"}>
          <Show when={at()} fallback={<NoCode />}>
            {(a) => (
              <div class="pull-body scroll">
                <For
                  each={a().commits}
                  fallback={<div class="pull-none">Everything in it is already in {a().base}.</div>}
                >
                  {(c) => (
                    <button
                      type="button"
                      class="row pull-line"
                      title="Show only what this commit changed"
                      onClick={() => {
                        setOnly(c);
                        setTab("files");
                      }}
                    >
                      <span class="mono fg3">{c.sha.slice(0, 8)}</span>
                      <span class="truncate grow">{c.subject}</span>
                      <span class="meta truncate">{c.author}</span>
                      <span class="log-when">{ago(c.date)}</span>
                    </button>
                  )}
                </For>
                <Show when={a().commits.length >= COMMITS}>
                  <div class="pull-none">The newest {COMMITS} commits.</div>
                </Show>
              </div>
            )}
          </Show>
        </Match>
        <Match when={tab() === "checks"}>
          <div class="pull-body scroll">
            <Show when={lost().length}>
              <div class="pull-again">
                <button
                  type="button"
                  class="btn sm"
                  disabled={starting()}
                  onClick={() => void again(lost())}
                >
                  Run the failed ones again
                </button>
              </div>
            </Show>
            <For
              each={runs()}
              fallback={
                <div class="pull-none">
                  {said.loading ? "Asking the server…" : pull() ? "No checks ran." : "Not known."}
                </div>
              }
            >
              {(r) => (
                <div class="pull-check">
                  <button
                    type="button"
                    class="row pull-line grow"
                    disabled={!r.url}
                    title={r.url ? "Open it in your browser" : undefined}
                    onClick={() => r.url && web(r.url)}
                  >
                    <span
                      class={`pull-state pull-run ${r.state === "pass" ? "ok" : r.state === "fail" ? "bad" : ""}`}
                    >
                      {WORD[r.state]}
                    </span>
                    <span class="truncate grow">
                      {r.name} <span class="fg3">{r.group ?? r.text ?? ""}</span>
                    </span>
                    <span class="meta">{took(r)}</span>
                  </button>
                  <Show when={r.job && r.state !== "running"}>
                    <button
                      type="button"
                      class="icon-btn"
                      title="Run it again"
                      aria-label={`Run ${r.name} again`}
                      disabled={starting()}
                      onClick={() => void again([r])}
                    >
                      <Icon name="reload" size={14} />
                    </button>
                  </Show>
                </div>
              )}
            </For>
            <Show when={(pull()?.runs_total ?? 0) > runs().length}>
              <div class="pull-none">
                {(pull()?.runs_total ?? 0) - runs().length} more are on GitHub.
              </div>
            </Show>
          </div>
        </Match>
      </Switch>
    </div>
  );
}
