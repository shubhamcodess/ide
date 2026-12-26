/**
 * Over the window while a review is open: the way back, how far one is, and
 * what a reviewer does with it as a whole. Finishing and copying run settings
 * hang from it as a sheet, so they are in reach from every file.
 */
import { createEffect, createMemo, type JSX, on, onCleanup, onMount, Show } from "solid-js";
import { ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { pullsTick, showPull } from "../core/pulls";
import { openChanged, type Review, reviewOf, showReview } from "../core/review";
import {
  backName,
  busy,
  goBack,
  lookForNews,
  noteSent,
  pullState,
  removeCopy,
  setSheet,
  sheet,
  takeNews,
  wasSent,
} from "../core/reviewWork";
import { loadTalk, talkOf } from "../core/talk";
import { openTerminalAt } from "../editor/terminal";
import { Icon } from "../kit/icons";
import { ReviewSetup } from "./reviewSetup";
import { Finish } from "./talk";
import "./review.css";

export function ReviewBar() {
  const root = createMemo(() => ws()?.root ?? "");
  return (
    <Show keyed when={reviewOf(root()) && root()}>
      {(at) => <Show when={reviewOf(at)}>{(r) => <Bar root={at} r={r()} />}</Show>}
    </Show>
  );
}

function Bar(props: { root: string; r: Review }) {
  const r = () => props.r;
  const root = () => props.root;
  const pr = () => ({ root: root(), number: r().number });
  onMount(() => {
    void lookForNews(root(), false);
    if (!talkOf(pr())) void loadTalk(pr());
  });
  onCleanup(() => setSheet(null));
  // Merged, or with a new commit, from here.
  createEffect(on(pullsTick, () => void lookForNews(root(), false), { defer: true }));

  const viewed = () => r().files.filter((f) => f.viewed).length;
  const waiting = () => (talkOf(pr())?.drafts ?? []).filter((d) => d.kind !== "summary").length;
  const next = () => r().files.find((f) => !f.viewed);
  const toggle = (which: "finish" | "setup") => setSheet(sheet() === which ? null : which);
  const more = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const box = e.currentTarget.getBoundingClientRect();
    openContextMenu(box.left, box.bottom + 4, [
      { label: "Files and comments", icon: "list", run: showReview },
      {
        label: "Pull request page",
        icon: "pull",
        run: () => void showPull({ ...pr(), repo: r().repo }),
      },
      { label: "Terminal here", icon: "terminal", run: () => openTerminalAt(root()) },
      {
        label: "Look for new commits",
        icon: "reload",
        disabled: busy(),
        run: () => void lookForNews(root(), true),
      },
      "-",
      {
        label: "Remove this copy and go back",
        disabled: busy() || !!r().changed,
        reason: r().changed ? "It holds changes of yours" : undefined,
        run: () => void removeCopy(root()),
      },
    ]);
  };

  return (
    <div class="review-bar" role="toolbar" aria-label={`Review of #${r().number}`}>
      <button
        type="button"
        class="btn ghost"
        title="The review stays as it is; open it again from the list at the top left"
        onClick={goBack}
      >
        <Icon name="chevron" size={14} class="turn-back" />
        <span class="truncate">Back to {backName()}</span>
      </button>
      <span class="review-rule" />
      <button type="button" class="review-name" title={r().title} onClick={showReview}>
        <Icon name="pull" size={16} />
        <span class="fg2">#{r().number}</span>
        <span class="strong truncate">{r().title || r().repo}</span>
      </button>
      <span class="grow" />
      <Show when={pullState(root()) !== "open"}>
        <span class="chip">{pullState(root())}</span>
      </Show>
      <Show when={r().newer}>
        <button
          type="button"
          class="btn"
          disabled={busy()}
          title="The author pushed since you opened it"
          onClick={() => void takeNews(root())}
        >
          Get {r().new_commits || ""} new {r().new_commits === 1 ? "commit" : "commits"}
        </button>
      </Show>
      <button
        type="button"
        class="review-far"
        title={next() ? "Open the next file you have not viewed" : "Every file is viewed"}
        onClick={() => {
          const f = next();
          if (f) openChanged(root(), f.path);
          else showReview();
        }}
      >
        <span class="review-meter" aria-hidden="true">
          <span style={{ width: `${(viewed() / Math.max(1, r().files.length)) * 100}%` }} />
        </span>
        <span class="num">
          {viewed()} of {r().files.length} viewed
        </span>
      </button>
      <button
        type="button"
        class="btn"
        classList={{ on: sheet() === "setup" }}
        aria-expanded={sheet() === "setup"}
        title="Copy your run settings and local files into this review"
        onClick={() => toggle("setup")}
      >
        Set up to run…
      </button>
      <button
        type="button"
        class="btn primary"
        aria-expanded={sheet() === "finish"}
        onClick={() => toggle("finish")}
      >
        Finish review
        <Show when={waiting()}>
          <span class="review-n num">{waiting()}</span>
        </Show>
      </button>
      <button type="button" class="icon-btn" title="More" aria-label="More" onClick={more}>
        <Icon name="more" size={16} />
      </button>
      <Show when={sheet()}>
        {(which) => (
          <Sheet title={which() === "finish" ? "Finish review" : "Set up to run"}>
            <Show
              when={which() === "finish"}
              fallback={<ReviewSetup root={root()} r={r()} close={() => setSheet(null)} />}
            >
              <Show
                when={wasSent(root()) && !waiting()}
                fallback={
                  <Finish
                    root={root()}
                    number={r().number}
                    head={r().head}
                    from={r().from}
                    close={() => setSheet(null)}
                    sent={() => noteSent(root())}
                  />
                }
              >
                <Sent root={root()} r={r()} />
              </Show>
            </Show>
          </Sheet>
        )}
      </Show>
    </div>
  );
}

/** What there is to do once a review is out. */
function Sent(props: { root: string; r: Review }) {
  return (
    <>
      <p>
        <Icon name="check" size={16} class="ok" /> Your review of #{props.r.number} is sent.
      </p>
      <p class="fg2">
        {props.r.changed
          ? "This copy holds changes of yours, so it stays."
          : "You can keep the copy for the next round, or remove it now and open it again later."}
      </p>
      <div class="review-foot">
        <button
          type="button"
          class="btn"
          disabled={busy() || !!props.r.changed}
          onClick={() => void removeCopy(props.root)}
        >
          Remove the copy and go back
        </button>
        <button type="button" class="btn primary" onClick={goBack}>
          Back to {backName()}
        </button>
      </div>
    </>
  );
}

function Sheet(props: { title: string; children: JSX.Element }) {
  let box!: HTMLDivElement;
  onMount(() => {
    const was = document.activeElement as HTMLElement | null;
    if (!box.contains(was)) box.focus({ preventScroll: true });
    onCleanup(() => was?.isConnected && was.focus({ preventScroll: true }));
  });
  return (
    <>
      <div class="scrim" onPointerDown={() => setSheet(null)} />
      <div
        ref={box}
        class="menu pop review-sheet"
        role="dialog"
        aria-label={props.title}
        tabIndex={-1}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          setSheet(null);
        }}
      >
        <div class="review-sheet-top">
          <h2 class="grow">{props.title}</h2>
          <button
            type="button"
            class="icon-btn"
            title="Close"
            aria-label="Close"
            onClick={() => setSheet(null)}
          >
            <Icon name="close" size={14} />
          </button>
        </div>
        <div class="review-sheet-body">{props.children}</div>
      </div>
    </>
  );
}
