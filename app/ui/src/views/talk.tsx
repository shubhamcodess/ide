/**
 * The review as a whole (U4e): every thread and every comment that waits, and
 * the end of it: comment, approve or ask for changes. What is sent and where
 * to is shown first, exactly as it goes out.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onMount,
  Show,
  Switch,
  untrack,
} from "solid-js";
import { text } from "../core/access";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { plain, remedy, type Trouble } from "../core/pulls";
import { call } from "../core/rpc";
import {
  type Comment,
  loadTalk,
  type Plan,
  type PrFile,
  partsOf,
  type Summary,
  saveItem,
  settle,
  spotOf,
  type Thread,
  talkOf,
  type Verdict,
  writingOf,
} from "../core/talk";
import { TalkBox } from "../editor/TalkBox";
import { Icon } from "../kit/icons";

const VERDICTS: [Verdict, string][] = [
  ["comment", "Comment"],
  ["approve", "Approve"],
  ["request_changes", "Request changes"],
];
const SEND: Record<Verdict, string> = {
  comment: "Send comments",
  approve: "Send approval",
  request_changes: "Send request for changes",
};

export interface TalkProps {
  root: string;
  number: number;
  /** The commit that is read, and where the pull request left its base. */
  head: string;
  from: string;
  /** Shows the lines of a box. */
  go: (x: Thread | Comment) => void;
  /** After it was sent. */
  sent?: () => void;
  /** Without the end of the review: it is elsewhere on the screen. */
  bare?: boolean;
}

export function TalkList(props: TalkProps) {
  const file = (path: string): PrFile => ({
    root: props.root,
    number: props.number,
    head: props.head,
    from: props.from,
    path,
  });
  const pr = () => ({ root: props.root, number: props.number });
  const talk = () => talkOf(pr());
  onMount(() => void loadTalk(pr()));
  const drafts = createMemo(() => talk()?.drafts ?? []);
  const comments = createMemo(() => drafts().filter((d): d is Comment => d.kind === "comment"));
  const waiting = () => drafts().filter((d) => d.kind !== "summary").length;
  const [resolved, setResolved] = createSignal(false);
  const threads = createMemo(() =>
    (talk()?.threads ?? []).filter((t) => resolved() || !t.resolved),
  );
  const done = () => (talk()?.threads ?? []).filter((t) => t.resolved).length;
  /** One whose lines are not in the text that is shown opens here instead. */
  const [here, setHere] = createSignal("");
  const pick = (x: Thread | Comment) => {
    if (spotOf(file(x.path), x)) props.go(x);
    else setHere(here() === x.id ? "" : x.id);
  };
  const Line = (p: { x: Thread | Comment }) => {
    const x = () => p.x;
    const thread = () => ("comments" in p.x ? p.x : null);
    const said = () => {
      const t = thread();
      const body = t ? (t.comments[0]?.body ?? "") : (x() as Comment).body;
      const first = partsOf(body)[0];
      const words = first?.kind === "text" ? first.text.trim().split("\n")[0] : "";
      return words || "Suggested change";
    };
    const spot = () => spotOf(file(x().path), x());
    return (
      <>
        <button
          type="button"
          class="row talk-row"
          classList={{ on: here() === x().id }}
          title={x().path}
          onClick={() => pick(x())}
        >
          <span class="truncate talk-said">
            <Show when={thread()}>
              {(t) => <span class="strong">{t().comments[0]?.who} </span>}
            </Show>
            {said()}
          </span>
          <Show when={thread()?.resolved}>
            <span class="meta">resolved</span>
          </Show>
          <span class="meta truncate">
            {x().path.split("/").pop()}
            {spot()
              ? `${x().side === "old" ? ", old line " : ":"}${spot()?.from}`
              : spot() === null && !thread()?.whole
                ? ", older code"
                : ""}
          </span>
        </button>
        <Show when={here() === x().id}>
          <TalkBox file={file(x().path)} id={x().id} />
        </Show>
      </>
    );
  };
  const trouble = () => talk()?.problem;
  return (
    <div class="talk-list">
      <Show when={trouble()}>
        {(t) => <Fault t={t()} server="" again={() => void loadTalk(pr())} kept={!!talk()?.at} />}
      </Show>
      <div class="review-line review-head">
        <span class="grow">
          Comments
          <span class="meta num">
            {[
              waiting() ? ` ${waiting()} not sent` : "",
              (talk()?.threads.length ?? 0) > done()
                ? ` ${(talk()?.threads.length ?? 0) - done()} open`
                : "",
            ]
              .filter(Boolean)
              .join(",")}
          </span>
        </span>
        <Show when={done()}>
          <label class="review-check">
            <input
              type="checkbox"
              checked={resolved()}
              onChange={(e) => setResolved(e.currentTarget.checked)}
            />
            {done()} resolved
          </label>
        </Show>
      </div>
      <For each={comments()}>{(c) => <Line x={c} />}</For>
      <For each={threads()}>{(t) => <Line x={t} />}</For>
      <Show when={talk() && !comments().length && !threads().length}>
        <div class="pull-none">
          No comments yet. Point at a line and press its +; drag it for several lines.
        </div>
      </Show>
      <Show when={talk()?.more}>
        <div class="pull-none">More threads are on GitHub.</div>
      </Show>
      <Show when={!props.bare}>
        <Finish {...props} />
      </Show>
    </div>
  );
}

function Fault(props: { t: Trouble; server: string; again: () => void; kept?: boolean }) {
  const fix = () =>
    (props.t.kind as string) === "pending" && props.t.url
      ? { label: "Open it", run: () => void openWeb(props.t.url ?? "").catch(() => {}) }
      : remedy(props.t, props.server, props.again);
  return (
    <div class="pull-trouble">
      <Icon name="warning" size={14} />
      <span class="grow">
        {plain(props.t.message)}
        <Show when={props.kept}>
          <span class="fg3"> Shown as read before.</span>
        </Show>
      </span>
      <button type="button" class="btn sm" onClick={() => fix().run()}>
        {fix().label}
      </button>
    </div>
  );
}

/** The end of a review. With `close` it is all there is on a sheet, and open at once. */
export function Finish(props: Omit<TalkProps, "go"> & { close?: () => void }) {
  const pr = () => ({ root: props.root, number: props.number });
  const talk = () => talkOf(pr());
  const [open, setOpen] = createSignal(!!untrack(() => props.close));
  const [verdict, setVerdict] = createSignal<Verdict>("comment");
  const [plan, setPlan] = createSignal<Plan | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [fault, setFault] = createSignal<Trouble | null>(null);
  const summary = () => talk()?.drafts.find((d): d is Summary => d.kind === "summary")?.body ?? "";
  const [body, setBody] = createSignal("");
  createEffect(
    on(summary, (s) => {
      if (!untrack(body).trim()) setBody(s);
    }),
  );
  const unfinished = () => writingOf(pr()).filter((w) => w.item.body.trim()).length;

  let asked = 0;
  const read = async () => {
    const mine = ++asked;
    try {
      const p = await call<Plan>(
        "pulls.review.plan",
        { ...pr(), head: props.head, from: props.from, verdict: verdict() },
        60_000,
      );
      if (mine === asked) setPlan(p);
    } catch (e) {
      if (mine === asked) setPlan(null);
      notify({ kind: "error", text: text(e) });
    }
  };
  // The draft, the verdict and the commit decide what is sent: shown anew with each.
  createEffect(() => {
    if (!open()) return;
    const [head, from] = [props.head, props.from];
    verdict();
    // Lines that only moved go along; looked at here so that it runs again once they are found.
    for (const d of talk()?.drafts ?? [])
      if (d.kind === "comment") spotOf({ ...pr(), path: d.path, head, from }, d);
    JSON.stringify(talk()?.drafts);
    void settle(untrack(pr), head, from).then(read);
  });
  const keepSummary = async () => {
    if (body().trim() === summary().trim()) return;
    await saveItem(pr(), { id: "summary", kind: "summary", body: body() });
  };
  let later: ReturnType<typeof setTimeout> | undefined;
  const typed = (v: string) => {
    setBody(v);
    // What is shown below is of the text as it was; until it follows, nothing can be sent.
    setPlan(null);
    clearTimeout(later);
    later = setTimeout(async () => {
      if (body().trim() === summary().trim()) void read();
      else void keepSummary();
    }, 500);
  };
  const send = async () => {
    const p = plan();
    if (!p) return;
    setBusy(true);
    setFault(null);
    try {
      const a = await call<{ sent?: boolean; url?: string; problem?: Trouble }>(
        "pulls.review.send",
        { ...pr(), head: props.head, from: props.from, verdict: verdict(), stamp: p.stamp },
        120_000,
      );
      if (a.problem) setFault(a.problem);
      else {
        if (!props.close) setOpen(false);
        setBody("");
        setPlan(null);
        notify({
          kind: "success",
          text: `Review sent to ${p.repo} #${props.number}.`,
          actions: a.url
            ? [{ label: "Open on GitHub", run: () => void openWeb(a.url ?? "").catch(() => {}) }]
            : [],
        });
        props.sent?.();
      }
    } catch (e) {
      notify({ kind: "error", text: text(e) });
    }
    await loadTalk(pr());
    setBusy(false);
  };
  const own = () => talk()?.own === true;
  onMount(() => {
    if (!talk()) void loadTalk(pr());
  });
  return (
    <div class="talk-finish" classList={{ "review-part": !props.close }}>
      <Show
        when={open()}
        fallback={
          <button type="button" class="btn primary sm" onClick={() => setOpen(true)}>
            Finish review…
          </button>
        }
      >
        <textarea
          class="input talk-field"
          rows={4}
          aria-label="Summary"
          placeholder={
            verdict() === "request_changes" ? "What has to change" : "Summary, if you like"
          }
          value={body()}
          onInput={(e) => typed(e.currentTarget.value)}
        />
        <div class="segmented talk-verdict">
          <For each={VERDICTS}>
            {([id, label]) => (
              <button
                type="button"
                class="btn"
                classList={{ on: verdict() === id }}
                aria-pressed={verdict() === id}
                disabled={own() && id !== "comment"}
                title={
                  own() && id !== "comment"
                    ? "GitHub lets nobody approve or refuse their own pull request"
                    : undefined
                }
                onClick={() => {
                  setPlan(null);
                  setVerdict(id);
                }}
              >
                {label}
              </button>
            )}
          </For>
        </div>
        <Show when={plan()} fallback={<div class="meta">Working out what is sent…</div>}>
          {(p) => <Shown p={p()} verdict={verdict()} number={props.number} me={talk()?.me} />}
        </Show>
        <Show when={unfinished()}>
          <div class="review-warn">
            {unfinished() === 1 ? "One comment is" : `${unfinished()} comments are`} still being
            written and will not be sent.
          </div>
        </Show>
        <Show when={fault()}>
          {(t) => <Fault t={t()} server={plan()?.server ?? ""} again={() => void send()} />}
        </Show>
        <div class="review-foot">
          <button
            type="button"
            class="btn ghost"
            onClick={() => (props.close ? props.close() : setOpen(false))}
          >
            Not yet
          </button>
          <button
            type="button"
            class="btn primary"
            disabled={busy() || !plan() || !!plan()?.problems.length}
            onClick={() => void send()}
          >
            {busy() ? "Sending…" : SEND[verdict()]}
          </button>
        </div>
      </Show>
    </div>
  );
}

/** The review as it goes out, word for word. */
function Shown(props: { p: Plan; verdict: Verdict; number: number; me?: string | null }) {
  const p = () => props.p;
  const what = () =>
    ({ comment: "Comments on", approve: "Approves", request_changes: "Asks for changes in" })[
      props.verdict
    ];
  return (
    <div class="talk-plan">
      <div>
        {what()} <span class="strong">{`${p().repo} #${props.number}`}</span>
        {props.me ? ` as ${props.me}` : ""} on {p().server}. This is what is sent:
      </div>
      <Switch>
        <Match when={p().body}>
          <pre>{p().body}</pre>
        </Match>
      </Switch>
      <For each={p().threads}>
        {(t) => (
          <>
            <div class="meta">
              <span title={t.send.path}>{t.send.path.split("/").pop()}</span>
              {", "}
              {t.send.side === "LEFT" ? "old " : ""}
              {t.send.startLine
                ? `lines ${t.send.startLine} to ${t.send.line}`
                : `line ${t.send.line}`}
            </div>
            <pre>{t.send.body}</pre>
          </>
        )}
      </For>
      <For each={p().replies}>
        {(r) => (
          <>
            <div class="meta">Reply in a thread</div>
            <pre>{r.body}</pre>
          </>
        )}
      </For>
      <Show when={!p().body && !p().threads.length && !p().replies.length}>
        <div class="meta">No text.</div>
      </Show>
      <Show when={p().beside}>
        <div class="meta">
          {p().beside === 1 ? "One comment stands" : `${p().beside} comments stand`} outside what
          the pull request changed. GitHub takes none there, so it goes into the text with a link.
        </div>
      </Show>
      <For each={p().problems}>{(w) => <div class="review-warn">{w}</div>}</For>
    </div>
  );
}
