/**
 * Beside the tree of a review copy (U4e): what was ticked, what the author
 * added since, settings to copy in so it runs, and removing it when done.
 */
import { createEffect, createMemo, createSignal, For, on, onMount, Show } from "solid-js";
import { remote } from "../core/access";
import { closeWorkspace, openView, ws } from "../core/layout";
import { notify } from "../core/notify";
import { type PullAnswer, pullsTick, showPull } from "../core/pulls";
import {
  loadReview,
  openChanged,
  type Review,
  reviewOf,
  reviewView,
  setViewed,
} from "../core/review";
import { call } from "../core/rpc";
import { type Comment, setSeek, type Thread } from "../core/talk";
import { isTrusted, trust, trusted, untrust } from "../core/trust";
import { dirtyFiles, setFilesTick, setGitTick } from "../editor/state";
import { openTerminalAt } from "../editor/terminal";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Choice } from "./Choice";
import { fileKind, KIND } from "./fileKinds";
import { TalkList } from "./talk";

interface Settings {
  fork: boolean;
  from: string | null;
  sources: { path: string; branch: string | null }[];
  files: { path: string; secret: boolean; state: "new" | "same" | "differs" | "link" }[];
}
const STATE = { new: "", same: "here already", differs: "differs here", link: "a link is there" };

const said = (e: unknown) =>
  notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });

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
  const [busy, setBusy] = createSignal(false);
  /** What the server says: `open`, `merged` or `closed`; unknown without it. */
  const [state, setState] = createSignal("open");

  const changedOnDisk = async () => {
    await loadReview(root());
    setGitTick((n) => n + 1);
    setFilesTick((n) => n + 1);
  };
  /** Asks the server whether the author went on; `asked` fetches in any case. */
  const look = async (asked: boolean) => {
    setBusy(true);
    try {
      const now = r();
      const a = await call<PullAnswer>(
        "pulls.get",
        { root: root(), number: now.number },
        60_000,
      ).catch(() => undefined);
      const p = a?.pull;
      if (p) setState(p.state);
      if (asked || (p && p.sha !== now.head && p.sha !== now.newer))
        await remote(
          "git.fetch.pull",
          {
            root: root(),
            number: now.number,
            remote: now.remote,
            base: p?.base ?? (now.base || undefined),
            base_sha: p?.base_sha,
          },
          () => void look(true),
        );
    } catch (e) {
      if (asked) said(e);
    }
    await loadReview(root());
    setBusy(false);
  };
  onMount(() => void look(false));
  // Merged, or with a new commit, from here.
  createEffect(on(pullsTick, () => void look(false), { defer: true }));

  const update = async () => {
    setBusy(true);
    try {
      // New build files are somebody else's code again: asked about once more.
      if (r().newer_risky && !(await untrust(root()))) return setBusy(false);
      await call("git.review.update", { root: root() }, 120_000);
      await changedOnDisk();
    } catch (e) {
      said(e);
    }
    setBusy(false);
  };

  const remove = async () => {
    const under = `${root()}/`;
    if (Object.entries(dirtyFiles).some(([f, d]) => d && f.startsWith(under)))
      return notify({ kind: "info", text: "Save or close the changed files first." });
    setBusy(true);
    try {
      const id = ws()?.id;
      await call("git.review.remove", { root: root() }, 120_000);
      // Opened again, it is untrusted again.
      await untrust(root());
      if (id) closeWorkspace(id);
    } catch (e) {
      said(e);
    }
    setBusy(false);
  };

  const [sent, setSent] = createSignal(false);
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
  const risky = () => r().files.filter((f) => f.risky);

  // ----------------------------------------------------- settings to copy in
  const [copying, setCopying] = createSignal<Settings | null>(null);
  const [ticked, setTicked] = createSignal<ReadonlySet<string>>(new Set<string>());
  const readSettings = async (from?: string) => {
    try {
      const q = await call<Settings>("git.review.settings", { root: root(), from }, 60_000);
      // Nothing secret goes to a fork's code unless the person ticks it.
      setTicked(
        new Set(
          q.files.filter((f) => f.state === "new" && !(q.fork && f.secret)).map((f) => f.path),
        ),
      );
      setCopying(q);
    } catch (e) {
      said(e);
    }
  };
  const tick = (path: string, on: boolean) => {
    const next = new Set(ticked());
    if (on) next.add(path);
    else next.delete(path);
    setTicked(next);
  };
  const copy = async () => {
    const q = copying();
    if (!q?.from) return;
    try {
      const done = await call<{ copied: string[]; left: { path: string; why: string }[] }>(
        "git.review.copy",
        { root: root(), from: q.from, files: [...ticked()] },
        60_000,
      );
      setCopying(null);
      notify({
        kind: done.left.length ? "info" : "success",
        text: [
          `Copied ${done.copied.length} ${done.copied.length === 1 ? "file" : "files"}.`,
          ...done.left.map((l) => `${l.path}: ${l.why}.`),
        ].join(" "),
      });
      await changedOnDisk();
    } catch (e) {
      said(e);
    }
  };

  return (
    <div class="review scroll">
      <div class="review-part">
        <div class="review-line">
          <span class="chip warn">Review</span>
          <span class="strong truncate grow" title={r().title}>
            {r().title || `Pull request #${r().number}`}
          </span>
          <button
            type="button"
            class="icon-btn"
            title="Ask the server again"
            aria-label="Look for new commits"
            disabled={busy()}
            onClick={() => void look(true)}
          >
            <Icon name="reload" size={14} />
          </button>
        </div>
        <div class="review-line meta">
          <span class="truncate grow">
            {r().repo} #{r().number} into {r().base}
            {r().fork ? " · from a fork" : ""}
          </span>
          <button
            type="button"
            class="log-ref"
            onClick={() => showPull({ root: root(), number: r().number, repo: r().repo })}
          >
            Pull request page
          </button>
        </div>
        <div class="review-line">
          <button type="button" class="btn sm" onClick={() => void readSettings()}>
            Copy settings from…
          </button>
          <button type="button" class="btn sm" onClick={() => openTerminalAt(root())}>
            Terminal
          </button>
          <span class="grow" />
          <button
            type="button"
            class="btn ghost sm"
            title="Removed only when nothing of yours is in it"
            disabled={busy()}
            onClick={() => void remove()}
          >
            Remove copy
          </button>
        </div>
      </div>

      <Show when={state() !== "open"}>
        <div class="review-note">
          This pull request is {state()}.{" "}
          <Show
            when={!r().changed}
            fallback={<span>The copy holds changes of yours, so it stays.</span>}
          >
            <button type="button" class="log-ref" onClick={() => void remove()}>
              Remove the review copy
            </button>
          </Show>
        </div>
      </Show>
      <Show when={sent() && state() === "open"}>
        <div class="review-note">
          Your review is sent.{" "}
          <Show when={!r().changed}>
            <button type="button" class="log-ref" onClick={() => void remove()}>
              Remove the review copy
            </button>
          </Show>
        </div>
      </Show>
      <Show when={r().newer}>
        <div class="review-note">
          {r().new_commits === 1
            ? "1 new commit from the author."
            : `${r().new_commits} new commits from the author.`}{" "}
          <button type="button" class="log-ref" disabled={busy()} onClick={() => void update()}>
            Get them
          </button>
        </div>
      </Show>
      <Show when={trusted() !== null && !isTrusted(root())}>
        <div class="review-note">
          Somebody else's code: nothing of it runs by itself.{" "}
          <button type="button" class="log-ref" onClick={() => void trust(root())}>
            Trust this folder
          </button>
        </div>
      </Show>
      <Show when={risky().length}>
        <div class="review-note">
          Read these before running anything, they decide what runs:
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

      <Show when={copying()}>
        {(q) => (
          <div class="review-part">
            <div class="review-line">
              <span class="strong grow">Copy settings</span>
              <button
                type="button"
                class="icon-btn"
                title="Close"
                aria-label="Close copy settings"
                onClick={() => setCopying(null)}
              >
                <Icon name="close" size={14} />
              </button>
            </div>
            <Show
              when={q().sources.length}
              fallback={<div class="meta">This repository has no other worktree.</div>}
            >
              <Choice
                label="Copy from"
                value={q().from ?? ""}
                choose={(v) => void readSettings(v)}
                options={q().sources.map((s) => ({
                  value: s.path,
                  label: s.path.split("/").pop() ?? s.path,
                  meta: s.branch ?? undefined,
                }))}
              />
              <For
                each={q().files}
                fallback={<div class="meta">No settings files that git leaves out.</div>}
              >
                {(f) => (
                  <label class="review-line" title={f.path}>
                    <input
                      type="checkbox"
                      checked={ticked().has(f.path)}
                      disabled={f.state !== "new"}
                      onChange={(e) => tick(f.path, e.currentTarget.checked)}
                    />
                    <span class="truncate grow">{f.path}</span>
                    <Show when={f.secret}>
                      <span class="chip warn">secrets</span>
                    </Show>
                    <span class="meta">{STATE[f.state]}</span>
                  </label>
                )}
              </For>
              <div class="review-line">
                <span class="grow" />
                <button
                  type="button"
                  class="btn primary sm"
                  disabled={!ticked().size}
                  onClick={() => void copy()}
                >
                  Copy {ticked().size || ""}
                </button>
              </div>
            </Show>
          </div>
        )}
      </Show>

      <div class="review-line review-head">
        <span class="grow">
          {done()} of {r().files.length} viewed
        </span>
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
      </div>
      <For each={files()} fallback={<div class="pull-none">No files.</div>}>
        {(f) => (
          <div class="row review-file">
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
              <span class={`log-kind ${f.status}`}>{KIND[f.status]}</span>
              <FileIcon kind={fileKind(f.path)} />
              <span class="truncate" classList={{ fg3: f.viewed }}>
                {f.path.split("/").pop()}
              </span>
              <span class="meta truncate grow">{f.path.split("/").slice(0, -1).join("/")}</span>
            </button>
          </div>
        )}
      </For>
      <TalkList
        root={root()}
        number={r().number}
        head={r().head}
        from={r().from}
        go={go}
        sent={() => setSent(true)}
      />
    </div>
  );
}
