/**
 * The visual rebase (U4b): the commits to put in order, join, reword or leave
 * out, beside what comes of it. It is tried on the side first, so a clash is
 * known before anything runs.
 */
import {
  createEffect,
  createMemo,
  createResource,
  createSignal,
  For,
  Index,
  on,
  Show,
} from "solid-js";
import { ago } from "../core/estate";
import { closeView } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { call } from "../core/rpc";
import { said, short } from "../editor/branches";
import { change } from "../editor/gitActions";
import type { LogCommit } from "../editor/graph";
import {
  ACTIONS,
  type Action,
  changedFrom,
  comingOf,
  moveRow,
  type PlanRow,
  problemOf,
  todoOf,
} from "../editor/rebasePlan";
import { empty, type RepoState, stateOf } from "../editor/replay";
import { gitTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { HalfDone } from "./halfDone";
import type { ViewProps } from "./registry";

const MOST = 200;
interface Tried {
  supported: boolean;
  steps: { sha: string; clash: string[]; sure: boolean }[];
  files_differ: number | null;
}

export function Rebase(props: ViewProps) {
  const root = () => props.view.props?.root ?? "";
  const onto = () => props.view.props?.onto ?? "";
  const [state] = createResource(
    () => (root() ? { root: root(), tick: gitTick() } : null),
    (q): Promise<RepoState | undefined> => stateOf(q.root),
    empty<RepoState>(),
  );
  const [read] = createResource(
    () => (root() && onto() ? { root: root(), onto: onto(), tick: gitTick() } : null),
    async (q) => {
      const list = (rev: string) =>
        call<{ commits: LogCommit[] }>("git.log", { root: q.root, rev, limit: MOST + 1 }).then(
          (r) => r.commits,
        );
      const [commits, unsent] = await Promise.all([
        list(`${q.onto}..HEAD`),
        // Fails without a branch on the server: then nothing was sent.
        list("@{upstream}..HEAD").catch(() => null),
      ]);
      const own = new Set(unsent?.map((c) => c.sha));
      return { commits, sent: unsent ? commits.filter((c) => !own.has(c.sha)).length : 0 };
    },
  );
  const commits = () => (read.error ? [] : (read.latest?.commits ?? []));
  const merges = () => commits().some((c) => c.parents.length > 1);
  const [rows, setRows] = createSignal<PlanRow[]>([]);
  const [at, setAt] = createSignal(0);
  const [over, setOver] = createSignal(-1);
  let dragged = -1;
  let list: HTMLDivElement | undefined;
  const reset = () =>
    setRows(
      commits().map((c) => ({
        sha: c.sha,
        subject: c.subject,
        author: c.author,
        date: c.date,
        action: "pick",
      })),
    );
  // Only other commits start the plan again, not every look at the repository.
  createEffect(
    on(
      () =>
        commits()
          .map((c) => c.sha)
          .join(),
      () => {
        reset();
        setAt(0);
      },
    ),
  );
  const problem = createMemo(() => problemOf(rows()));
  const touched = () =>
    changedFrom(
      rows(),
      commits().map((c) => c.sha),
    );
  const coming = createMemo(() => comingOf(rows()));

  // Tried a moment after the last change; an older answer never replaces a newer one.
  const [ask, setAsk] = createSignal<{ root: string; onto: string; rows: PlanRow[] } | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on([rows, problem], ([r, bad]) => {
      clearTimeout(timer);
      if (!r.length || bad || merges() || r.length > MOST) return void setAsk(null);
      timer = setTimeout(() => setAsk({ root: root(), onto: onto(), rows: r }), 300);
    }),
  );
  const [tried] = createResource(
    ask,
    (q): Promise<Tried | undefined> =>
      call<Tried>(
        "git.rebase.preview",
        {
          root: q.root,
          onto: q.onto,
          todo: todoOf(q.rows),
        },
        60_000,
      ),
    empty<Tried>(),
  );
  const answer = () =>
    tried.error || !ask() || !tried.latest?.supported ? undefined : tried.latest;
  const clashOf = (sha: string) => answer()?.steps.find((s) => s.sha === sha && s.clash.length);
  const clashing = () => answer()?.steps.filter((s) => s.clash.length).length ?? 0;

  const focusRow = (i: number) => {
    setAt(i);
    requestAnimationFrame(() =>
      list?.querySelectorAll<HTMLElement>(".rb-row")[i]?.focus({ preventScroll: false }),
    );
  };
  const set = (i: number, action: Action) => {
    const row = rows()[i];
    if (!row) return;
    setRows(rows().map((r, n) => (n === i ? { ...r, action } : r)));
    if (action !== "reword" || row.message !== undefined) return;
    // The whole message, not only its first line.
    void call<{ message: string }>("git.show", { root: root(), rev: row.sha, context: 0 })
      .then((s) => s.message.trimEnd())
      .catch(() => row.subject)
      .then((message) =>
        setRows(
          rows().map((r) => (r.sha === row.sha && r.message === undefined ? { ...r, message } : r)),
        ),
      );
  };
  const move = (from: number, to: number) => {
    const next = moveRow(rows(), from, to);
    if (next === rows()) return;
    setRows(next);
    focusRow(to);
  };
  const keys = (e: KeyboardEvent, i: number) => {
    if ((e.target as HTMLElement).tagName === "TEXTAREA" || e.metaKey || e.ctrlKey) return;
    const dir = e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
    const action = ACTIONS.find((a) => a.key === e.key.toLowerCase());
    if (dir && e.altKey) move(i, i + dir);
    else if (dir) focusRow(Math.max(0, Math.min(rows().length - 1, i + dir)));
    else if (action && !e.altKey) set(i, action.id);
    else return;
    e.preventDefault();
  };
  const menu = (i: number): MenuEntry[] => [
    ...ACTIONS.map((a) => ({
      label: a.label,
      meta: a.key.toUpperCase(),
      run: () => set(i, a.id),
    })),
    "-",
    { label: "Move up", meta: "⌥↑", disabled: i === 0, run: () => move(i, i - 1) },
    {
      label: "Move down",
      meta: "⌥↓",
      disabled: i === rows().length - 1,
      run: () => move(i, i + 1),
    },
  ];
  const run = () =>
    change(
      root(),
      "git.rebase",
      { onto: onto(), todo: todoOf(rows()) },
      `${state.latest?.branch ?? "The branch"} now has ${coming().length} ${coming().length === 1 ? "commit" : "commits"} on ${name()}.`,
      () => closeView(props.view.id),
    );
  const name = () => props.view.props?.name || onto().slice(0, 8);
  const busy = () => !!(state.latest?.state || state.latest?.bisect);

  return (
    <div class="rb">
      <Show when={busy() ? state.latest : undefined}>
        {(s) => <HalfDone root={root()} at={s()} />}
      </Show>
      <div class="diff-bar">
        <span class="strong truncate">{state.latest?.branch ?? short(root())}</span>
        <span class="fg3 truncate">
          {commits().length} {commits().length === 1 ? "commit" : "commits"} on top of {name()}
        </span>
        <span class="grow" />
        <button type="button" class="btn ghost sm" disabled={!touched()} onClick={reset}>
          Start over
        </button>
        <button
          type="button"
          class="btn sm primary"
          disabled={!rows().length || !!problem() || merges() || busy() || rows().length > MOST}
          title={problem() || "Nothing is lost: Undo brings the branch back as it is now"}
          onClick={run}
        >
          Rebase
        </button>
      </div>
      <Show
        when={rows().length && !merges() && rows().length <= MOST}
        fallback={
          <div class="view-empty">
            {read.error
              ? said(read.error)
              : read.loading
                ? "Reading the commits…"
                : merges()
                  ? "There are merges among these commits, so they cannot be put in another order. Start from a newer commit."
                  : rows().length
                    ? `These are more than ${MOST} commits. Start from a newer one.`
                    : `Nothing is on top of ${name()}.`}
          </div>
        }
      >
        <div class="rb-body">
          <div
            class="rb-list scroll"
            role="listbox"
            aria-label="Commits, newest first"
            ref={(el) => {
              list = el;
            }}
          >
            <Index each={rows()}>
              {(r, i) => (
                <div
                  class="rb-row"
                  role="option"
                  aria-selected={at() === i}
                  aria-label={`${r().subject}: ${ACTIONS.find((a) => a.id === r().action)?.label}`}
                  tabIndex={at() === i ? 0 : -1}
                  classList={{
                    on: at() === i,
                    joined: r().action === "squash" || r().action === "fixup",
                    out: r().action === "drop",
                    over: over() === i,
                  }}
                  draggable={r().action !== "reword"}
                  onFocusIn={() => setAt(i)}
                  onKeyDown={(e) => keys(e, i)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setAt(i);
                    openContextMenu(e.clientX, e.clientY, menu(i));
                  }}
                  onDragStart={(e) => {
                    dragged = i;
                    if (e.dataTransfer) {
                      e.dataTransfer.effectAllowed = "move";
                      e.dataTransfer.setData("text/plain", r().subject);
                    }
                  }}
                  onDragOver={(e) => {
                    if (dragged < 0) return;
                    e.preventDefault();
                    setOver(i);
                  }}
                  onDragEnd={() => {
                    dragged = -1;
                    setOver(-1);
                  }}
                  onDrop={(e) => {
                    if (dragged < 0) return;
                    e.preventDefault();
                    move(dragged, i);
                    dragged = -1;
                    setOver(-1);
                  }}
                >
                  <div class="rb-line">
                    <button
                      type="button"
                      class="btn sm rb-act"
                      tabIndex={-1}
                      title={ACTIONS.find((a) => a.id === r().action)?.about}
                      onClick={(e) => {
                        const b = e.currentTarget.getBoundingClientRect();
                        openContextMenu(b.left, b.bottom, menu(i));
                      }}
                    >
                      <span class="grow">{ACTIONS.find((a) => a.id === r().action)?.short}</span>
                      <Icon name="chevron" size={11} />
                    </button>
                    <span class="truncate grow rb-subject" title={r().subject}>
                      {r().subject}
                    </span>
                    <Show when={clashOf(r().sha)}>
                      {(c) => (
                        <span
                          class="rb-clash s-warn"
                          title={`${c().sure ? "Will clash in" : "May clash in"} ${c().clash.join(", ")}`}
                        >
                          <Icon name="alert" size={12} />
                          {c().sure ? "clashes" : "may clash"}
                        </span>
                      )}
                    </Show>
                    <span class="meta truncate rb-who">{r().author}</span>
                    <span class="meta rb-when">{ago(Date.parse(r().date) / 1000)}</span>
                  </div>
                  <Show when={r().action === "reword"}>
                    <textarea
                      class="input commit-message rb-message"
                      aria-label="New message"
                      rows={Math.min(8, Math.max(2, (r().message ?? "").split("\n").length))}
                      value={r().message ?? ""}
                      onChange={(e) => {
                        const message = e.currentTarget.value;
                        setRows(rows().map((x) => (x.sha === r().sha ? { ...x, message } : x)));
                      }}
                    />
                  </Show>
                </div>
              )}
            </Index>
          </div>
          <aside class="rb-after scroll" aria-label="How it will be">
            <div class="rb-head strong">How it will be</div>
            <div class="rb-word" role="status">
              <Show when={!problem()} fallback={<span class="s-danger">{problem()}</span>}>
                <Show
                  when={answer()}
                  fallback={
                    <span class="fg3">
                      {tried.loading ? "Trying it…" : "Clashes cannot be known beforehand here."}
                    </span>
                  }
                >
                  {(a) => (
                    <Show
                      when={!clashing()}
                      fallback={
                        <span class="s-warn">
                          {clashing()} {clashing() === 1 ? "commit clashes" : "commits clash"}. You
                          choose what stays when it gets there.
                        </span>
                      }
                    >
                      <span class="s-ok">
                        Nothing clashes
                        {a().files_differ === 0
                          ? ", and the files end up as they are now."
                          : `. ${a().files_differ} ${a().files_differ === 1 ? "file ends" : "files end"} up different.`}
                      </span>
                    </Show>
                  )}
                </Show>
              </Show>
            </div>
            <Show when={read.latest?.sent}>
              <div class="rb-word fg3">
                {read.latest?.sent} of them {read.latest?.sent === 1 ? "is" : "are"} on the server
                already. Others may have them, and the next push has to replace them.
              </div>
            </Show>
            <For each={coming()}>
              {(c) => (
                <div class="rb-new">
                  <Icon name="commit" size={13} />
                  <span class="truncate grow" title={c.subject}>
                    {c.subject}
                  </span>
                  <Show when={c.of > 1}>
                    <span class="meta">{c.of} in one</span>
                  </Show>
                  <Show when={c.stops}>
                    <span class="meta">stops here</span>
                  </Show>
                </div>
              )}
            </For>
            <div class="rb-new fg3">
              <Icon name="branch" size={13} />
              <span class="truncate">{name()}</span>
            </div>
          </aside>
        </div>
      </Show>
    </div>
  );
}
