/** One thread, one comment that waits, or one being written; beside the code or in a list. */
import { createSignal, For, type JSX, Match, onMount, Show, Switch } from "solid-js";
import { text } from "../core/access";
import { ago } from "../core/estate";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { bumpPulls, plain, type Trouble } from "../core/pulls";
import { reviewOf } from "../core/review";
import { call } from "../core/rpc";
import {
  type Comment,
  carry,
  dropItem,
  finishWriting,
  fresh,
  type Item,
  lines,
  loadTalk,
  newId,
  type PrFile,
  partsOf,
  quoteOf,
  type Reply,
  resolveThread,
  rewrite,
  saveItem,
  sendNow,
  setFresh,
  spotOf,
  stopWriting,
  type Thread,
  talkOf,
  type Writing,
  write,
  writingOf,
} from "../core/talk";
import { Icon } from "../kit/icons";
import { Markdown } from "../kit/Markdown";
import { applyEditSet } from "./apply";
import { currentText } from "./compare";
import { copyText } from "./gitActions";
import { diffLines } from "./lineDiff";

const web = (url: string) =>
  void openWeb(url).catch((e) => notify({ kind: "error", text: text(e) }));

/** Old lines and new ones, in the tones of every difference. */
function Change(props: { before: string; after: string }) {
  const Lines = (p: { text: string; tone: "add" | "del" }) => (
    <For each={lines(p.text)}>{(l) => <div class={`talk-line ${p.tone}`}>{l || " "}</div>}</For>
  );
  return (
    <div class="talk-change">
      <Show when={props.before}>
        <Lines text={props.before} tone="del" />
      </Show>
      <Show when={props.after} fallback={<div class="talk-line fg3">Take these lines out</div>}>
        <Lines text={props.after} tone="add" />
      </Show>
    </div>
  );
}

/** Puts a suggestion into the file of a review copy, where its lines still are. */
async function applyIt(f: PrFile, t: Thread, code: string) {
  const at = spotOf(f, t);
  try {
    const head = await call<{ text: string | null }>("git.file", {
      root: f.root,
      path: f.path,
      rev: f.head,
    });
    const now = await currentText(f.root, f.path);
    const edits = diffLines(lines(head.text ?? ""), lines(now));
    const [a, b] = at ? [carry(edits, at.from), carry(edits, at.to)] : [null, null];
    const all = lines(now);
    if (!at || a === null || b === null || b - a !== at.to - at.from)
      return void notify({
        kind: "info",
        text: "Those lines have changed since; nothing was done.",
      });
    const eol = now.includes("\r\n") ? "\r\n" : "\n";
    // Without a line of code the lines themselves go, not only their text.
    const last = b < all.length;
    const range =
      code || !last
        ? { start: { line: a - 1, col: 0 }, end: { line: b - 1, col: (all[b - 1] ?? "").length } }
        : { start: { line: a - 1, col: 0 }, end: { line: b, col: 0 } };
    const file = `${f.root.replace(/[\\/]+$/, "")}/${f.path}`;
    const edit = { range, text: lines(code).join(eol) };
    const done = await applyEditSet(
      { changes: [{ kind: "text", path: file, edits: [edit] }], edits: 1, files: 1 },
      "Apply suggestion",
      { expect: { [file]: now } },
    );
    if (done) notify({ kind: "success", text: "Suggestion put into the file of this copy." });
  } catch (e) {
    notify({ kind: "error", text: text(e) });
  }
}

/** Commits a suggestion on the branch of the pull request; no folder here changes. */
async function commitIt(f: PrFile, t: Thread, comment: number, code: string, title: string) {
  try {
    const a = await call<{ problem?: Trouble; branch: string }>(
      "pulls.suggestion.commit",
      { root: f.root, number: f.number, head: f.head, thread: t.id, comment, code, title },
      120_000,
    );
    if (a.problem) return void notify({ kind: "error", text: plain(a.problem.message) });
    notify({
      kind: "success",
      text: `Committed on ${a.branch}, on the server. A folder with that branch gets it with the next pull.`,
    });
    await loadTalk(f);
    bumpPulls();
  } catch (e) {
    notify({ kind: "error", text: text(e) });
  }
}

/** Two buttons under a suggestion; the second asks for the words of the commit first. */
function TakeIt(props: {
  code: string;
  apply?: (code: string) => void;
  commit?: (code: string, title: string) => Promise<void>;
}) {
  const [title, setTitle] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const go = async () => {
    const t = title()?.trim();
    if (!t || busy()) return;
    setBusy(true);
    await props.commit?.(props.code, t);
    setBusy(false);
  };
  return (
    <div class="talk-foot">
      <Show
        when={title() !== null}
        fallback={
          <>
            <Show when={props.apply}>
              {(run) => (
                <button type="button" class="btn sm" onClick={() => run()(props.code)}>
                  Put it into the file
                </button>
              )}
            </Show>
            <Show when={props.commit}>
              <button
                type="button"
                class="btn sm"
                title="On the branch of the pull request, on the server"
                onClick={() => setTitle("Apply suggestion from review")}
              >
                Commit it…
              </button>
            </Show>
          </>
        }
      >
        <input
          class="input sm grow"
          aria-label="Message of the commit"
          value={title() ?? ""}
          ref={(el) => requestAnimationFrame(() => el.select())}
          onInput={(e) => setTitle(e.currentTarget.value)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") void go();
            else if (e.key === "Escape") setTitle(null);
          }}
        />
        <button type="button" class="btn ghost sm" onClick={() => setTitle(null)}>
          Not yet
        </button>
        <button
          type="button"
          class="btn primary sm"
          disabled={busy() || !title()?.trim()}
          onClick={() => void go()}
        >
          {busy() ? "Committing…" : "Commit"}
        </button>
      </Show>
    </div>
  );
}

function Body(props: {
  text: string;
  before: string;
  apply?: (code: string) => void;
  commit?: (code: string, title: string) => Promise<void>;
}) {
  return (
    <For each={partsOf(props.text)}>
      {(p) => (
        <Show when={p.kind === "suggestion"} fallback={<Markdown text={p.text} open={web} />}>
          <Change before={props.before} after={p.text} />
          <Show when={props.apply || props.commit}>
            <TakeIt code={p.text} apply={props.apply} commit={props.commit} />
          </Show>
        </Show>
      )}
    </For>
  );
}

const place = (x: { side: string; from: number | null; to: number | null }) =>
  x.to === null
    ? "The whole file"
    : `${x.side === "old" ? "Old line" : "Line"}${x.from === x.to ? "" : "s"} ${x.from}${x.from === x.to ? "" : ` to ${x.to}`}`;

function Field(props: {
  value: string;
  label: string;
  code?: boolean;
  focus?: boolean;
  set: (v: string) => void;
  done: () => void;
  cancel: () => void;
}) {
  let el: HTMLTextAreaElement | undefined;
  onMount(() => {
    if (!props.focus) return;
    // The code editor takes the keyboard once more after the click that opened this.
    requestAnimationFrame(() => {
      el?.focus({ preventScroll: true });
      setFresh("");
    });
  });
  return (
    <textarea
      ref={(x) => {
        el = x;
        // Set once: what is typed goes out, and coming back would move the cursor.
        x.value = props.value;
      }}
      class="input talk-field"
      classList={{ code: props.code }}
      aria-label={props.label}
      placeholder={props.label}
      spellcheck={!props.code}
      rows={Math.min(16, Math.max(props.code ? 1 : 3, lines(props.value).length))}
      onInput={(e) => props.set(e.currentTarget.value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          props.done();
        } else if (e.key === "Escape") {
          e.preventDefault();
          props.cancel();
        }
      }}
    />
  );
}

function Write(props: { file: PrFile; w: Writing }) {
  const item = () => props.w.item;
  const code = () => {
    const i = item();
    return i.kind === "comment" ? i.suggestion : null;
  };
  const known = () => talkOf(props.file)?.drafts.some((d) => d.id === props.w.id);
  const empty = () => !item().body.trim() && code() === null;
  const done = () => {
    if (!empty()) void finishWriting(props.file, props.w.id);
  };
  // What was typed is not thrown away by one key.
  const giveUp = () => {
    const i = item();
    if (!i.body.trim() && (i.kind === "reply" || code() === null || code() === i.quote))
      stopWriting(props.w.id);
  };
  const [sending, setSending] = createSignal(false);
  const now = async () => {
    if (empty() || sending()) return;
    setSending(true);
    await sendNow(props.file, props.w.id);
    setSending(false);
  };
  const begun = () => talkOf(props.file)?.drafts.some((d) => d.kind !== "summary");
  const focus = fresh() === props.w.id;
  return (
    <div class="talk-write">
      <Field
        value={item().body}
        label={item().kind === "reply" ? "Your reply" : "Your comment"}
        focus={focus}
        set={(body) => rewrite(props.w.id, { body })}
        done={done}
        cancel={giveUp}
      />
      <Show when={code() !== null}>
        <div class="meta">The lines as you would have them:</div>
        <Field
          value={code() ?? ""}
          label="Suggested code"
          code
          set={(suggestion) => rewrite(props.w.id, { suggestion })}
          done={done}
          cancel={giveUp}
        />
      </Show>
      <div class="talk-foot">
        <Show when={item().kind === "comment" && (item() as Comment).side === "new"}>
          <button
            type="button"
            class="btn ghost sm"
            onClick={() =>
              rewrite(props.w.id, {
                suggestion: code() === null ? (item() as Comment).quote : null,
              })
            }
          >
            {code() === null ? "Suggest a change" : "Without a suggestion"}
          </button>
        </Show>
        <span class="grow" />
        <button type="button" class="btn ghost sm" onClick={() => stopWriting(props.w.id)}>
          {known() ? "Leave as it was" : "Discard"}
        </button>
        <Show when={!known()}>
          <button
            type="button"
            class="btn sm"
            title="Everyone sees it at once, without a review"
            disabled={empty() || sending()}
            onClick={() => void now()}
          >
            {sending() ? "Sending…" : item().kind === "reply" ? "Reply now" : "Comment now"}
          </button>
        </Show>
        <button
          type="button"
          class="btn primary sm"
          title="⌘/Ctrl+Enter: it waits here until you finish the review"
          disabled={empty() || sending()}
          onClick={done}
        >
          {known() ? "Save" : begun() ? "Add to review" : "Start a review"}
        </button>
      </div>
    </div>
  );
}

function Waiting(props: { file: PrFile; item: Comment | Reply; children?: JSX.Element }) {
  const i = () => props.item;
  return (
    <div class="talk-said">
      <div class="talk-top">
        <span class="chip accent">Not sent</span>
        <span class="meta truncate grow">
          {i().kind === "comment" ? place(i() as Comment) : "Your reply"}
        </span>
        <button
          type="button"
          class="icon-btn"
          title="Edit"
          aria-label="Edit"
          onClick={() => write(props.file, i())}
        >
          <Icon name="edit" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Remove"
          aria-label="Remove"
          onClick={() => void dropItem(props.file, i() as Item)}
        >
          <Icon name="close" size={14} />
        </button>
      </div>
      <Show when={i().body.trim()}>
        <Body text={i().body} before="" />
      </Show>
      <Show when={i().kind === "comment" && (i() as Comment).suggestion !== null}>
        <Change before={(i() as Comment).quote} after={(i() as Comment).suggestion ?? ""} />
      </Show>
      {props.children}
    </div>
  );
}

/** A comment whose lines are gone: shown with them, and put on others by number. */
function Lost(props: { file: PrFile; item: Comment }) {
  const [line, setLine] = createSignal("");
  const n = () => Number(line());
  return (
    <>
      <pre class="talk-quote">{props.item.quote}</pre>
      <div class="talk-foot">
        <span class="meta grow">These lines have changed.</span>
        <input
          class="input sm talk-num"
          inputmode="numeric"
          placeholder="Line"
          aria-label="New line of the comment"
          value={line()}
          onInput={(e) => setLine(e.currentTarget.value)}
        />
        <button
          type="button"
          class="btn sm"
          disabled={!Number.isInteger(n()) || n() < 1}
          onClick={() =>
            // The suggestion was for other lines.
            void saveItem(props.file, {
              ...props.item,
              body: props.item.body.trim() || "See this line.",
              side: "new",
              from: n(),
              to: n(),
              sha: props.file.head,
              suggestion: null,
              quote: "",
            })
          }
        >
          Put it there
        </button>
      </div>
    </>
  );
}

function ThreadCard(props: { file: PrFile; t: Thread }) {
  const t = () => props.t;
  const [open, setOpen] = createSignal(!t().resolved);
  const [busy, setBusy] = createSignal(false);
  const replies = () =>
    (talkOf(props.file)?.drafts ?? []).filter(
      (d): d is Reply => d.kind === "reply" && d.thread === t().id,
    );
  const writing = () =>
    writingOf(props.file).filter((w) => w.item.kind === "reply" && w.item.thread === t().id);
  const waiting = () => replies().filter((r) => !writing().some((w) => w.id === r.id));
  const copy = () => !!reviewOf(props.file.root);
  const reply = () => {
    const known = replies()[0];
    write(props.file, known ?? { id: newId(), kind: "reply", thread: t().id, body: "" });
  };
  const resolve = async () => {
    setBusy(true);
    const was = t().resolved;
    await resolveThread(props.file, t());
    setOpen(was);
    setBusy(false);
  };
  const more = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const box = e.currentTarget.getBoundingClientRect();
    const url = t().comments[0]?.url;
    openContextMenu(box.left, box.bottom + 2, [
      { label: "Open on GitHub", disabled: !url, run: () => url && web(url) },
      { label: "Copy link", disabled: !url, run: () => url && void copyText(url, "Link") },
    ]);
  };
  return (
    <>
      <div class="talk-top">
        <button
          type="button"
          class="icon-btn"
          aria-expanded={open()}
          aria-label={open() ? "Fold this thread" : "Show this thread"}
          title={open() ? "Fold" : "Show"}
          onClick={() => setOpen(!open())}
        >
          <Icon name="chevron" size={14} class={open() ? "" : "rot"} />
        </button>
        <span class="meta truncate grow">
          {place(t())}
          {t().outdated ? " of an older commit" : ""} ·{" "}
          {open()
            ? `${t().total} ${t().total === 1 ? "comment" : "comments"}`
            : `${t().comments[0]?.who}: ${partsOf(t().comments[0]?.body ?? "")[0]?.text.trim()}`}
        </span>
        <Show when={t().resolved}>
          <span class="chip" title={t().by ? `By ${t().by}` : undefined}>
            Resolved
          </span>
        </Show>
        <button type="button" class="icon-btn" title="More" aria-label="More" onClick={more}>
          <Icon name="more" size={14} />
        </button>
      </div>
      <Show when={open()}>
        <Show when={spotOf(props.file, t()) === null && t().hunk}>
          <pre class="talk-quote">
            {lines(t().hunk ?? "")
              .slice(1)
              .slice(-6)
              .join("\n")}
          </pre>
        </Show>
        <For each={t().comments}>
          {(c, n) => (
            <div class="talk-said">
              <div class="talk-who">
                <span class="strong">{c.who}</span> <span class="meta">{ago(c.at)}</span>
              </div>
              <Body
                text={c.body}
                before={quoteOf(t())}
                apply={
                  copy() && t().side === "new" && spotOf(props.file, t())
                    ? (code) => void applyIt(props.file, t(), code)
                    : undefined
                }
                commit={
                  // Only for the lines as they are at its last commit.
                  t().side === "new" &&
                  t().to !== null &&
                  !t().resolved &&
                  t().sha === props.file.head &&
                  talkOf(props.file)?.open !== false
                    ? (code, title) => commitIt(props.file, t(), n(), code, title)
                    : undefined
                }
              />
            </div>
          )}
        </For>
        <Show when={t().total > t().comments.length && t().comments.length >= 49}>
          <div class="meta">The rest of this thread is on GitHub.</div>
        </Show>
        <For each={waiting()}>{(r) => <Waiting file={props.file} item={r} />}</For>
        <For each={writing()}>{(w) => <Write file={props.file} w={w} />}</For>
        <Show when={!writing().length}>
          <div class="talk-foot">
            <span class="grow" />
            <Show when={t().can_resolve}>
              <button
                type="button"
                class="btn ghost sm"
                disabled={busy()}
                onClick={() => void resolve()}
              >
                {t().resolved ? "Reopen" : "Resolve"}
              </button>
            </Show>
            <Show when={t().can_reply && !waiting().length}>
              <button type="button" class="btn sm" onClick={reply}>
                Reply
              </button>
            </Show>
          </div>
        </Show>
      </Show>
    </>
  );
}

export function TalkBox(props: { file: PrFile; id: string }) {
  const thread = () => talkOf(props.file)?.threads.find((t) => t.id === props.id);
  const writing = () => writingOf(props.file).find((w) => w.id === props.id);
  const draft = () =>
    talkOf(props.file)?.drafts.find((d): d is Comment => d.id === props.id && d.kind === "comment");
  return (
    <div class="talk-card">
      <Switch>
        <Match when={writing()}>
          {(w) => (
            <>
              <div class="talk-top">
                <span class="meta grow">{place(w().item as Comment)}</span>
              </div>
              <Write file={props.file} w={w()} />
            </>
          )}
        </Match>
        <Match when={draft()}>
          {(d) => (
            <Waiting file={props.file} item={d()}>
              <Show when={spotOf(props.file, d()) === null}>
                <Lost file={props.file} item={d()} />
              </Show>
            </Waiting>
          )}
        </Match>
        <Match when={thread()}>{(t) => <ThreadCard file={props.file} t={t()} />}</Match>
      </Switch>
    </div>
  );
}
