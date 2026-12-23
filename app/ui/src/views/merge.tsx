/** How a pull request stands before it is merged, and the merge itself (ADR-0060). */
import { createEffect, createSignal, For, on, Show } from "solid-js";
import { text } from "../core/access";
import { notify } from "../core/notify";
import { plain, remedy, type Trouble } from "../core/pulls";
import { call } from "../core/rpc";
import { filesChanged } from "../editor/state";
import { Icon } from "../kit/icons";

export type How = "merge" | "squash" | "rebase";
export interface Stands {
  problem?: Trouble;
  state: "open" | "closed" | "merged";
  head: string;
  branch: string;
  base: string;
  draft: boolean;
  /** It can be merged this moment; `why` says what is in the way, or worth knowing. */
  now: boolean;
  why: string | null;
  unknown: boolean;
  ways: How[];
  usual: How | null;
  texts: Record<"merge" | "squash", { title: string; body: string }>;
  queue: boolean;
  queued: boolean;
  later: boolean;
  waiting: { how: How | null; by: string | null } | null;
  can_stop: boolean;
  can_update: boolean;
  can_change: boolean;
  can_close: boolean;
  can_reopen: boolean;
  deletes: boolean;
  can_delete: boolean;
}
export type Turn = "ready" | "draft" | "close" | "reopen" | "update" | "wait";

const WAYS: Record<How, [string, string]> = {
  merge: ["Merge commit", "Merge"],
  squash: ["Squash", "Squash and merge"],
  rebase: ["Rebase", "Rebase and merge"],
};
const DONE: Record<Turn, string> = {
  ready: "is ready for review.",
  draft: "is a draft again.",
  close: "is closed without a merge.",
  reopen: "is open again.",
  update: "has the newest of its base.",
  wait: "waits for you to merge it.",
};

export interface Which {
  root: string;
  number: number;
}
/** Changes its state; `true` when the server did it. */
export async function turn(p: Which, head: string, to: Turn, after: () => void) {
  try {
    const a = await call<{ problem?: Trouble }>("pulls.change", { ...p, head, to }, 60_000);
    if (a.problem) return void notify({ kind: "error", text: plain(a.problem.message) });
    notify({
      kind: "success",
      text: `#${p.number} ${DONE[to]}`,
      actions:
        to === "close"
          ? [{ label: "Reopen", run: () => void turn(p, head, "reopen", after) }]
          : undefined,
    });
    after();
  } catch (e) {
    notify({ kind: "error", text: text(e) });
  }
}

export function MergeBox(
  props: Which & { s: Stands; repo: string; server: string; after: () => void },
) {
  const s = () => props.s;
  const [open, setOpen] = createSignal(false);
  const [how, setHow] = createSignal<How>("merge");
  const [title, setTitle] = createSignal("");
  const [body, setBody] = createSignal("");
  const [drop, setDrop] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [fault, setFault] = createSignal<Trouble | null>(null);
  const words = (h: How) => {
    setHow(h);
    if (h === "rebase") return;
    setTitle(s().texts[h].title);
    setBody(s().texts[h].body);
  };
  // Another commit or another state is another decision.
  createEffect(
    on(
      () => `${s().head} ${s().state} ${s().now}`,
      () => {
        setOpen(false);
        setFault(null);
        words(s().usual ?? "merge");
      },
    ),
  );
  const queued = () => s().queue && s().now;
  const later = () => !s().now;
  const verb = () =>
    queued()
      ? "Put it into the merge queue"
      : later()
        ? "Merge when the rules are met"
        : WAYS[how()][1];
  const change = async (to: Turn) => {
    setBusy(true);
    await turn({ root: props.root, number: props.number }, s().head, to, props.after);
    setBusy(false);
  };
  const merge = async () => {
    setBusy(true);
    setFault(null);
    try {
      const a = await call<{
        problem?: Trouble;
        merged: boolean;
        waits?: "rules" | "queue";
        deleted?: boolean;
        left?: string[];
      }>(
        "pulls.merge",
        {
          root: props.root,
          number: props.number,
          head: s().head,
          how: how(),
          title: title(),
          body: body(),
          later: later(),
          delete_branch: drop(),
        },
        120_000,
      );
      if (a.problem) setFault(a.problem);
      else {
        for (const w of a.left ?? []) notify({ kind: "error", text: w });
        notify({
          kind: "success",
          text: a.merged
            ? `Merged #${props.number} into ${s().base}.${a.deleted ? ` ${s().branch} is deleted on the server.` : ""}`
            : a.waits === "queue"
              ? `#${props.number} is in the merge queue.`
              : `#${props.number} merges by itself once the rules are met.`,
        });
        setOpen(false);
        filesChanged();
        props.after();
      }
    } catch (e) {
      notify({ kind: "error", text: text(e) });
    }
    setBusy(false);
  };
  const line = () => {
    if (s().queued) return "In the merge queue.";
    const w = s().waiting;
    if (w) return `Merges by itself once the rules are met${w.by ? `, asked for by ${w.by}` : ""}.`;
    if (s().state === "closed") return "Closed without a merge.";
    return s().why ?? `Ready to go into ${s().base}.`;
  };
  return (
    <section class="merge" aria-label="Merge">
      <div class="merge-line">
        <Icon
          name={s().now && !s().why ? "check" : "pull"}
          size={14}
          class={s().now && !s().why ? "merge-ok" : "fg3"}
        />
        <span class="grow">{line()}</span>
        <Show when={s().state === "closed" && s().can_reopen}>
          <button
            type="button"
            class="btn sm"
            disabled={busy()}
            onClick={() => void change("reopen")}
          >
            Reopen
          </button>
        </Show>
        <Show when={s().state === "open"}>
          <Show when={s().draft && s().can_change}>
            <button
              type="button"
              class="btn sm"
              disabled={busy()}
              onClick={() => void change("ready")}
            >
              Ready for review
            </button>
          </Show>
          <Show when={s().can_update}>
            <button
              type="button"
              class="btn sm"
              title={`Merges ${s().base} into ${s().branch} on the server`}
              disabled={busy()}
              onClick={() => void change("update")}
            >
              Update the branch
            </button>
          </Show>
          <Show when={s().waiting && s().can_stop}>
            <button
              type="button"
              class="btn sm"
              disabled={busy()}
              onClick={() => void change("wait")}
            >
              Do not merge by itself
            </button>
          </Show>
          <Show
            when={
              !open() && !s().queued && !s().waiting && s().ways.length && (s().now || s().later)
            }
          >
            <button type="button" class="btn sm" onClick={() => setOpen(true)}>
              {s().now ? "Merge…" : "Merge later…"}
            </button>
          </Show>
        </Show>
      </div>
      <Show when={open()}>
        <div class="merge-form">
          <Show
            when={!queued()}
            fallback={<div class="meta">The queue decides how it is merged.</div>}
          >
            <Show when={s().ways.length > 1}>
              <div class="segmented">
                <For each={s().ways}>
                  {(w) => (
                    <button
                      type="button"
                      class="btn sm"
                      classList={{ on: how() === w }}
                      aria-pressed={how() === w}
                      onClick={() => words(w)}
                    >
                      {WAYS[w][0]}
                    </button>
                  )}
                </For>
              </div>
            </Show>
            <Show
              when={how() !== "rebase"}
              fallback={
                <div class="meta">
                  Its commits go on top of {s().base}, each with its own message.
                </div>
              }
            >
              <input
                class="input"
                aria-label="Title of the commit"
                value={title()}
                onInput={(e) => setTitle(e.currentTarget.value)}
              />
              <textarea
                class="input talk-field"
                rows={4}
                aria-label="Message of the commit"
                placeholder="More about it, if you like"
                value={body()}
                onInput={(e) => setBody(e.currentTarget.value)}
              />
            </Show>
          </Show>
          <Show
            when={!s().deletes}
            fallback={
              <div class="meta">
                The repository deletes {s().branch} on the server after a merge.
              </div>
            }
          >
            <Show when={s().now && !queued() && s().can_delete}>
              <label class="newpull-tick">
                <input
                  type="checkbox"
                  checked={drop()}
                  onChange={(e) => setDrop(e.currentTarget.checked)}
                />
                Delete {s().branch} on the server afterwards
              </label>
            </Show>
          </Show>
          <Show when={fault()}>
            {(t) => {
              const fix = () => remedy(t(), props.server, () => void merge());
              return (
                <div class="pull-trouble">
                  <Icon name="warning" size={14} />
                  <span class="grow">{plain(t().message)}</span>
                  <Show when={t().kind !== "refused"}>
                    <button type="button" class="btn sm" onClick={() => fix().run()}>
                      {fix().label}
                    </button>
                  </Show>
                </div>
              );
            }}
          </Show>
          <div class="merge-line">
            <span class="grow meta">
              {props.repo} #{props.number}, {s().branch} at {s().head.slice(0, 8)}, into {s().base}
            </span>
            <button type="button" class="btn ghost sm" onClick={() => setOpen(false)}>
              Not yet
            </button>
            <button
              type="button"
              class="btn primary sm"
              disabled={busy() || (!queued() && how() !== "rebase" && !title().trim())}
              onClick={() => void merge()}
            >
              {busy() ? "Working…" : verb()}
            </button>
          </div>
        </div>
      </Show>
    </section>
  );
}
