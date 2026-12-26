/**
 * Beside the tree of a review copy (U4e): what the author did since, the
 * touched files with what was read of them, and what is said about them. What
 * is done with the review as a whole is in the bar over the window.
 */
import { createMemo, createSignal, For, Show } from "solid-js";
import { openView, ws } from "../core/layout";
import { showPull } from "../core/pulls";
import { openChanged, type Review, reviewOf, reviewView, setViewed } from "../core/review";
import { busy, lookForNews, pullState, takeNews } from "../core/reviewWork";
import { type Comment, setSeek, type Thread } from "../core/talk";
import { isTrusted, trust, trusted } from "../core/trust";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { fileKind, KIND } from "./fileKinds";
import { TalkList } from "./talk";
import "./review.css";

export function ReviewPanel() {
  const root = () => ws()?.root ?? "";
  // One panel for each folder: what was open for one is not shown for another.
  return (
    <Show
      keyed
      when={reviewOf(root()) && root()}
      fallback={<div class="view-empty">This folder is not a review.</div>}
    >
      {(at) => <Show when={reviewOf(at)}>{(r) => <Panel root={at} r={r()} />}</Show>}
    </Show>
  );
}

function Panel(props: { root: string; r: Review }) {
  const r = () => props.r;
  const root = () => props.root;
  /** The lines of a comment, in the view its file can be read in. */
  const go = (x: Thread | Comment) => {
    setSeek(x.id);
    const f = r().files.find((f) => f.path === x.path);
    if (!f) return void openView("editor", { props: { root: root(), path: x.path } });
    // The whole file shows no old lines.
    openChanged(
      root(),
      x.path,
      x.side === "old" && reviewView() === "file" ? "split" : reviewView(),
    );
  };
  const [sinceOnly, setSinceOnly] = createSignal(false);
  const since = () => (sinceOnly() ? r().since : null);
  const files = createMemo(() => (since() ? r().files.filter((f) => f.since) : r().files));
  const done = () => r().files.filter((f) => f.viewed).length;
  const risky = () => r().files.filter((f) => f.risky && !f.viewed);
  const all = () => files().length > 0 && files().every((f) => f.viewed);

  return (
    <div class="review scroll">
      <div class="review-top">
        <div class="review-title">
          <h2 title={r().title}>{r().title || `Pull request #${r().number}`}</h2>
          <button
            type="button"
            class="icon-btn"
            title="Look for new commits"
            aria-label="Look for new commits"
            disabled={busy()}
            onClick={() => void lookForNews(root(), true)}
          >
            <Icon name="reload" size={14} />
          </button>
        </div>
        <div class="meta">
          {r().repo} into {r().base}
          {r().fork ? ", from a fork" : ""}
          {pullState(root()) === "open" ? "" : `, ${pullState(root())}`} ·{" "}
          <button
            type="button"
            class="log-ref"
            onClick={() => showPull({ root: root(), number: r().number, repo: r().repo })}
          >
            Pull request page
          </button>
        </div>
      </div>

      <Show when={r().newer}>
        <div class="review-note">
          <span class="grow">
            {r().new_commits === 1
              ? "1 new commit from the author."
              : `${r().new_commits} new commits from the author.`}
          </span>
          <button
            type="button"
            class="btn sm"
            disabled={busy()}
            onClick={() => void takeNews(root())}
          >
            Get {r().new_commits === 1 ? "it" : "them"}
          </button>
        </div>
      </Show>
      <Show when={trusted() !== null && !isTrusted(root())}>
        <div class="review-note">
          <span class="grow">Somebody else's code: nothing of it runs by itself.</span>
          <button type="button" class="btn sm" onClick={() => void trust(root())}>
            Trust
          </button>
        </div>
      </Show>
      <Show when={risky().length}>
        <div class="review-note tall">
          <span>Read before you run anything, these decide what runs:</span>
          <For each={risky()}>
            {(f) => (
              <button
                type="button"
                class="log-ref review-risk"
                onClick={() => openChanged(root(), f.path)}
              >
                {f.path}
              </button>
            )}
          </For>
        </div>
      </Show>

      <div class="review-part-head">
        <h3 class="grow">
          Files <span class="meta num">{`${done()} of ${r().files.length} viewed`}</span>
        </h3>
        <Show when={r().since}>
          <label class="review-check">
            <input
              type="checkbox"
              checked={sinceOnly()}
              onChange={(e) => setSinceOnly(e.currentTarget.checked)}
            />
            Since my last look
          </label>
        </Show>
        <Show when={files().length > 1}>
          <button
            type="button"
            class="log-ref"
            onClick={() =>
              void setViewed(
                root(),
                files().map((f) => f.path),
                !all(),
              )
            }
          >
            {all() ? "None viewed" : "All viewed"}
          </button>
        </Show>
      </div>
      <For each={files()} fallback={<div class="pull-none">No files.</div>}>
        {(f) => {
          const at = () => f.path.lastIndexOf("/");
          return (
            <div class="review-file" classList={{ read: f.viewed }}>
              <input
                type="checkbox"
                checked={f.viewed}
                aria-label={`Viewed ${f.path}`}
                title="Viewed"
                onChange={(e) => void setViewed(root(), [f.path], e.currentTarget.checked)}
              />
              <button
                type="button"
                class="review-open"
                title={f.old_path ? `${f.old_path} → ${f.path}` : f.path}
                onClick={() => openChanged(root(), f.path, reviewView(), since())}
              >
                <FileIcon kind={fileKind(f.path)} />
                <span class="review-file-name">
                  <span class="truncate">{f.path.slice(at() + 1)}</span>
                  <Show when={at() > 0}>
                    <span class="review-path">
                      <bdi>{f.path.slice(0, at())}</bdi>
                    </span>
                  </Show>
                </span>
                <span class={`log-kind ${f.status}`}>{KIND[f.status]}</span>
              </button>
            </div>
          );
        }}
      </For>
      <TalkList bare root={root()} number={r().number} head={r().head} from={r().from} go={go} />
    </div>
  );
}
