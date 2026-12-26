/** Split, Unified or the whole file: how one touched file of a review is read. */
import { For, Show } from "solid-js";
import { closeComparison, openChanged, type ReviewView, reviewOf, setViewed } from "../core/review";
import { Icon } from "../kit/icons";
import { setUnified } from "./diffLayout";

const VIEWS: [ReviewView, string][] = [
  ["split", "Split"],
  ["unified", "Unified"],
  ["file", "Whole file"],
];

export function ReviewViews(props: {
  root: string;
  path: string;
  now: ReviewView;
  /** The comparison's tab, closed when the file is read as code. */
  diff?: string;
}) {
  const choose = (to: ReviewView) => {
    if (to === props.now) return;
    // The same comparison, laid out the other way.
    if (props.now !== "file" && to !== "file") return setUnified(to === "unified");
    openChanged(props.root, props.path, to);
    if (props.diff && to === "file") closeComparison(props.diff);
  };
  return (
    <div class="segmented">
      <For each={VIEWS}>
        {([id, label]) => (
          <button
            type="button"
            class="btn sm"
            classList={{ on: props.now === id }}
            aria-pressed={props.now === id}
            onClick={() => choose(id)}
          >
            {label}
          </button>
        )}
      </For>
    </div>
  );
}

/** Which of the touched files this is, the ones beside it, and whether it is read. */
export function ReviewSteps(props: { root: string; path: string; now: ReviewView }) {
  const files = () => reviewOf(props.root)?.files ?? [];
  const at = () => files().findIndex((f) => f.path === props.path);
  const go = (by: 1 | -1) => {
    const f = files()[at() + by];
    if (f) openChanged(props.root, f.path, props.now);
  };
  return (
    <Show when={files()[at()]}>
      {(f) => (
        <div class="review-steps">
          <label class="review-check" title="Ticked files are counted at the top">
            <input
              type="checkbox"
              checked={f().viewed}
              onChange={(e) => void setViewed(props.root, [props.path], e.currentTarget.checked)}
            />
            Viewed
          </label>
          <button
            type="button"
            class="icon-btn"
            title="Previous file"
            aria-label="Previous file of the review"
            disabled={at() <= 0}
            onClick={() => go(-1)}
          >
            <Icon name="chevron" size={14} class="turn-back" />
          </button>
          <span class="meta num">
            File {at() + 1} of {files().length}
          </span>
          <button
            type="button"
            class="icon-btn"
            title="Next file"
            aria-label="Next file of the review"
            disabled={at() >= files().length - 1}
            onClick={() => go(1)}
          >
            <Icon name="chevron" size={14} class="turn-on" />
          </button>
        </div>
      )}
    </Show>
  );
}

const SAYS = {
  added: "New file",
  modified: "Changed",
  deleted: "Deleted file",
  renamed: "Renamed",
  copied: "Copied",
};

/** Over a touched file that is read as a whole: the same bar its comparison has. */
export function ReviewFileBar(props: { root: string; path: string }) {
  const file = () => reviewOf(props.root)?.files.find((f) => f.path === props.path);
  return (
    <Show when={file()}>
      {(f) => (
        <div class="diff-bar">
          <span class="strong truncate" title={props.path}>
            {props.path.split("/").pop()}
          </span>
          <span class="fg3">{SAYS[f().status]}</span>
          <span class="grow" />
          <ReviewSteps root={props.root} path={props.path} now="file" />
          <ReviewViews root={props.root} path={props.path} now="file" />
        </div>
      )}
    </Show>
  );
}
