/**
 * Changes (U4): every repository of the workspace with work in it; tick files
 * to stage them, write the message, commit and push. Discarding says what is
 * lost, asks, and can be undone.
 */
import { createMemo, createResource, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import type { RepoState } from "../core/estate";
import { ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { compareWithHead } from "../editor/compare";
import { filesTick, setFilesTick } from "../editor/state";

export interface Changed {
  path: string;
  index: string;
  worktree: string;
  untracked: boolean;
  conflicted: boolean;
}
interface Status {
  root: string;
  branch: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  files: Changed[];
}
interface Reply {
  seq?: number;
  subject?: string;
  blocked?: string;
  problems?: { message?: string }[];
  confirm_required?: boolean;
  will_lose?: { path: string }[];
}

/** How much of a file is staged: all, none, or part of it. */
export const staged = (f: Changed): "all" | "none" | "part" =>
  f.untracked || f.index === "." ? "none" : f.worktree === "." ? "all" : "part";

const WORD: Record<string, string> = {
  A: "added",
  M: "changed",
  D: "deleted",
  R: "renamed",
  C: "copied",
  T: "type changed",
};
export const changeWord = (f: Changed) =>
  f.conflicted
    ? "in conflict"
    : f.untracked
      ? "new"
      : (WORD[f.index !== "." ? f.index : f.worktree] ?? "changed");

const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function Changes() {
  const [repos, { refetch }] = createResource(
    () => {
      const w = ws();
      return w?.root ? { root: w.root, space: w.space } : null;
    },
    async (w) => {
      const found = w.space
        ? await call<{ repos: RepoState[] }>("repo.dashboard", { ws: w.space }, 60_000)
        : await call<{ repos: RepoState[] }>("repo.scan", { path: w.root }, 60_000);
      const busy = found.repos
        .flatMap((r) => r.worktrees)
        .filter((c) => c.status.dirty || c.status.ahead || c.status.unpushed);
      return Promise.all(busy.map((c) => call<Status>("git.status", { root: c.path })));
    },
  );
  const [picked, setPicked] = createSignal("");
  const [message, setMessage] = createSignal("");
  const [busy, setBusy] = createSignal("");
  const current = createMemo(
    () => (repos.latest ?? []).find((r) => r.root === picked()) ?? repos.latest?.[0],
  );
  const ready = () => (current()?.files ?? []).filter((f) => staged(f) !== "none").length;

  onMount(() => {
    const again = () => void refetch();
    window.addEventListener("focus", again);
    onCleanup(() => window.removeEventListener("focus", again));
  });

  const run = async (what: string, job: () => Promise<void>) => {
    setBusy(what);
    try {
      await job();
    } catch (e) {
      notify({ kind: "error", text: text(e) });
    } finally {
      setBusy("");
      await refetch();
    }
  };
  const stage = (r: Status, files: Changed[], on: boolean) =>
    run("", async () => {
      setPicked(r.root);
      await call(on ? "git.stage" : "git.unstage", {
        root: r.root,
        paths: files.map((f) => f.path),
      });
    });
  const discard = async (r: Status, f: Changed) => {
    const ask = { root: r.root, paths: [f.path] };
    const first = await call<Reply>("git.discard", ask).catch((e) => {
      notify({ kind: "error", text: text(e) });
      return null;
    });
    if (!first?.confirm_required) return;
    openPicker({
      title: `Discard the changes in ${f.path}?`,
      placeholder: f.untracked ? "The new file is deleted" : "It goes back to the last commit",
      items: () => [
        {
          id: "go",
          label: "Discard changes",
          description: "can be undone from the notice",
          run: () =>
            void run("", async () => {
              const done = await call<Reply>("git.discard", { ...ask, confirm: true });
              setFilesTick(filesTick() + 1);
              notify({
                kind: "success",
                text: `Discarded the changes in ${f.path}.`,
                actions: done.seq
                  ? [
                      {
                        label: "Undo",
                        run: () =>
                          void run("", async () => {
                            await call("git.undo", { root: r.root, seq: done.seq });
                            setFilesTick(filesTick() + 1);
                          }),
                      },
                    ]
                  : undefined,
              });
            }),
        },
      ],
    });
  };
  const push = async (r: Status) => {
    await call("git.push", { root: r.root }, 180_000);
    notify({ kind: "success", text: `Pushed ${r.branch}.` });
  };
  const commit = (r: Status, andPush: boolean) =>
    run(andPush ? "Committing and pushing…" : "Committing…", async () => {
      const done = await call<Reply>("git.commit", { root: r.root, message: message().trim() });
      if (done.blocked) {
        const why = (done.problems ?? []).map((p) => p.message).filter(Boolean);
        throw new Error(`Not committed: ${why.join("; ") || "the commit rules refuse it"}`);
      }
      setMessage("");
      notify({ kind: "success", text: `Committed “${done.subject ?? ""}”.` });
      if (andPush) await push(r);
    });

  return (
    <div class="home changes">
      <div class="scroll grow">
        <For
          each={repos.latest ?? []}
          fallback={
            <div class="view-empty">
              {repos.loading ? "Looking for changes…" : "Nothing changed and nothing to push."}
            </div>
          }
        >
          {(r) => (
            <section class="space">
              <div class="space-head" classList={{ on: current()?.root === r.root }}>
                <Show when={r.files.length}>
                  <input
                    type="checkbox"
                    aria-label="Stage all"
                    title="Stage all or none"
                    checked={r.files.every((f) => staged(f) === "all")}
                    onChange={(e) => void stage(r, r.files, e.currentTarget.checked)}
                  />
                </Show>
                <button type="button" class="space-toggle" onClick={() => setPicked(r.root)}>
                  <span class="strong truncate">{r.root.split(/[\\/]/).pop()}</span>
                  <span class="meta truncate">{r.branch ?? "no branch"}</span>
                </button>
                <Show when={r.ahead || !r.upstream}>
                  <button
                    type="button"
                    class="btn sm"
                    disabled={!!busy()}
                    onClick={() => void run("Pushing…", () => push(r))}
                  >
                    {r.ahead ? `Push ${r.ahead}` : "Push"}
                  </button>
                </Show>
              </div>
              <For each={r.files}>
                {(f) => (
                  // biome-ignore lint/a11y/noStaticElementInteractions: the row's menu repeats what its button and checkbox do
                  <div
                    class="row change-row"
                    onContextMenu={(e) => {
                      e.preventDefault();
                      openContextMenu(e.clientX, e.clientY, [
                        { label: "Compare with HEAD", run: () => compareWithHead(r.root, f.path) },
                        "-",
                        {
                          label: "Discard changes…",
                          danger: true,
                          run: () => void discard(r, f),
                        },
                      ]);
                    }}
                  >
                    <input
                      type="checkbox"
                      aria-label={`Stage ${f.path}`}
                      checked={staged(f) === "all"}
                      ref={(el) => {
                        el.indeterminate = staged(f) === "part";
                      }}
                      onChange={(e) => void stage(r, [f], e.currentTarget.checked)}
                    />
                    <button
                      type="button"
                      class="change-name"
                      title={f.path}
                      onClick={() => compareWithHead(r.root, f.path)}
                    >
                      <span class="truncate">{f.path.split("/").pop()}</span>
                      <span class="meta truncate">{f.path.split("/").slice(0, -1).join("/")}</span>
                    </button>
                    <span
                      class="change-mark"
                      classList={{
                        "s-danger": f.conflicted,
                        "df-add": changeWord(f) === "new" || changeWord(f) === "added",
                        "df-del": changeWord(f) === "deleted",
                        fg3: changeWord(f) === "changed",
                      }}
                    >
                      {changeWord(f)}
                    </span>
                  </div>
                )}
              </For>
            </section>
          )}
        </For>
      </div>
      <Show when={current()}>
        {(r) => (
          <div class="commit-box">
            <textarea
              class="input commit-message"
              rows={3}
              placeholder={`Message for ${r().root.split(/[\\/]/).pop()}`}
              value={message()}
              onInput={(e) => setMessage(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && ready() && message().trim())
                  void commit(r(), false);
              }}
            />
            <div class="commit-row">
              <span class="meta grow truncate" role="status">
                {busy() || (ready() ? `${ready()} staged` : "Tick files to stage them")}
              </span>
              <button
                type="button"
                class="btn sm"
                disabled={!!busy() || !ready() || !message().trim()}
                onClick={() => void commit(r(), true)}
              >
                Commit and push
              </button>
              <button
                type="button"
                class="btn primary sm"
                disabled={!!busy() || !ready() || !message().trim()}
                onClick={() => void commit(r(), false)}
              >
                Commit
              </button>
            </div>
          </div>
        )}
      </Show>
    </div>
  );
}
