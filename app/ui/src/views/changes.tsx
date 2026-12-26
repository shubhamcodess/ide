/**
 * Changes (U4): every repository of the workspace with work in it; tick files
 * to stage them, write the message, commit and push. Discarding says what is
 * lost, asks, and can be undone.
 */

import {
  createEffect,
  createMemo,
  createRenderEffect,
  createSignal,
  For,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { failed, keysTick, type RepoAccess, remote } from "../core/access";
import { commitAgent, used } from "../core/agentPrefs";
import { openAccounts, openSettings } from "../core/commands";
import { NOBODY, stopWriting, type Writer, writersFor } from "../core/commitAgent";
import { type IdCheck, idTick, setIdTick, whoText } from "../core/identity";
import { openView, ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { openNewPull } from "../core/newPull";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { openBranches, short } from "../editor/branches";
import { compareWithHead } from "../editor/compare";
import { startWork } from "../editor/gitActions";
import { BUILD, type Changed, type Status, workIn } from "../editor/gitStatus";
import { openConflicts } from "../editor/replay";
import { filesTick, gitTick, setFilesTick, setGitTick } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { Rows } from "../kit/Rows";
import { fileKind } from "./fileKinds";
import { HalfDoneAt } from "./halfDone";

interface Problem {
  level: "error" | "warning";
  message: string;
}
/** The words of a title without the ticket in front, which the rules put there again. */
export const ownWords = (message: string) =>
  (message.trim().split("\n")[0] ?? "").replace(/^\[?[A-Z][A-Z0-9]*-\d+\]?[\s:–-]*/, "").trim();

interface Drafted {
  message: string;
  title: string;
  trailers: string[];
  note?: string;
  /** The person did not want to wait. */
  stopped?: boolean;
  summary_source?: string;
}
/** The drafted title over the person's own text, with the trailers that the rules want. */
export function fitted(before: string, d: Omit<Drafted, "note">): string {
  const own = before.trim().split("\n").slice(1).join("\n").trim();
  if (!own) return d.message.trim();
  const missing = d.trailers.filter((t) => !own.includes(t));
  // Trailers are one block: a new one joins those that are there.
  const block = /(^|\n\n)([\w-]+: .+\n?)+$/.test(own);
  return (
    [d.title, own].join("\n\n") +
    (missing.length ? (block ? "\n" : "\n\n") : "") +
    missing.join("\n")
  );
}

interface Reply {
  protected?: string;
  seq?: number;
  subject?: string;
  blocked?: string;
  problems?: Problem[];
  confirm_required?: boolean;
  reason?: string;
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

export interface Group {
  id: "conflicts" | "changed" | "new" | "build";
  title: string;
  files: Changed[];
}
/** A repository's files by what they are; build output apart, so it hides nothing and is not staged by accident. */
export function groupsOf(files: Changed[]): Group[] {
  const by = (id: Group["id"], title: string, want: (f: Changed) => boolean): Group => ({
    id,
    title,
    files: files.filter(want),
  });
  const built = (f: Changed) => f.untracked && BUILD.test(f.path);
  return [
    by("conflicts", "In conflict", (f) => f.conflicted),
    by("changed", "Changed", (f) => !f.conflicted && !f.untracked),
    by("new", "New files", (f) => f.untracked && !built(f)),
    by("build", "Build output", built),
  ].filter((g) => g.files.length);
}

const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function Changes() {
  const [repos, { refetch, mutate }] = createRead(() => {
    const w = ws();
    return w?.root ? { root: w.root, space: w.space, tick: gitTick() } : null;
  }, workIn);
  const [picked, setPicked] = createSignal("");
  const [message, setMessage] = createSignal("");
  const [busy, setBusy] = createSignal("");
  const [amend, setAmend] = createSignal(false);
  /** Open or closed, as the person left it; build output starts closed. */
  const [folds, setFolds] = createSignal<Record<string, boolean>>({});
  const isOpen = (key: string, otherwise = true) => folds()[key] ?? otherwise;
  const fold = (key: string, otherwise = true) =>
    setFolds({ ...folds(), [key]: !isOpen(key, otherwise) });
  const current = createMemo(
    () => (repos.latest ?? []).find((r) => r.root === picked()) ?? repos.latest?.[0],
  );
  const ready = () => (current()?.files ?? []).filter((f) => staged(f) !== "none").length;

  onMount(() => {
    const again = () => void refetch();
    window.addEventListener("focus", again);
    onCleanup(() => window.removeEventListener("focus", again));
  });

  const sources = (r: Status) =>
    groupsOf(r.files)
      .filter((g) => g.id !== "build")
      .flatMap((g) => g.files);

  const run = async (what: string, job: () => Promise<void>): Promise<boolean> => {
    setBusy(what);
    try {
      await job();
      return true;
    } catch (e) {
      failed(e);
      return false;
    } finally {
      setBusy("");
      // This view reads again on it too.
      setGitTick(gitTick() + 1);
    }
  };
  const stage = (r: Status, files: Changed[], on: boolean) =>
    run("", async () => {
      setPicked(r.root);
      await call(on ? "git.stage" : "git.unstage", {
        root: r.root,
        paths: files.map((f) => f.path),
      });
      // This repository's answer at once; the look at all of them follows.
      const now = await call<Status>("git.status", { root: r.root });
      mutate((all) => all?.map((x) => (x.root === r.root ? now : x)));
    });
  /** A tick shows at once, and goes back when git said no. */
  const tick = (box: HTMLInputElement, r: Status, files: Changed[]) =>
    void stage(r, files, box.checked).then((ok) => {
      if (!ok) box.checked = !box.checked;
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
  /** The branch rules ask before work goes straight to this branch. */
  const askProtected = (r: Status, verb: string, go: () => void) =>
    openPicker({
      title: `${verb} straight on ${r.branch}?`,
      placeholder: "The branch rules protect it",
      items: () => [
        {
          id: "work",
          label: "Start a branch for this work",
          description: "your changes come along",
          icon: "branch",
          run: () => void startWork(r.root, true),
        },
        { id: "go", label: `${verb} on ${r.branch} anyway`, icon: "check", run: go },
      ],
    });
  // What the key may do is known before the push; asked quietly, and again when keys change.
  const [access] = createRead(
    () => ({ root: current()?.root, tick: keysTick() }),
    async (q) =>
      q.root
        ? {
            root: q.root,
            ...(await call<RepoAccess>("access.repo", { root: q.root, quiet: true }, 30_000)),
          }
        : null,
  );
  const mayNot = (r: Status) => {
    const a = access.error ? null : access.latest;
    return a?.root === r.root && a.push === false ? a.why : null;
  };
  const push = async (r: Status, sure = false) => {
    const done = await remote<Reply>(
      "git.push",
      { root: r.root, protected_ok: sure },
      () => void run("Pushing…", () => push(r, sure)),
    );
    if (done.protected) {
      askProtected(r, "Push", () => void run("Pushing…", () => push(r, true)));
      return;
    }
    const branch = r.branch;
    notify({
      kind: "success",
      text: `Pushed ${branch}.`,
      actions: branch
        ? [{ label: "Pull request…", run: () => openNewPull(r.root, branch) }]
        : undefined,
    });
  };
  /** The last commit takes the ticked files and this message; its message is there to start from. */
  const setAmending = async (r: Status, on: boolean) => {
    setAmend(on);
    const last = await call<{ message: string }>("git.show", { root: r.root, context: 0 })
      .then((s) => s.message)
      .catch(() => "");
    if (on && !message().trim()) setMessage(last);
    else if (!on && message().trim() === last.trim()) setMessage("");
  };
  // Whose name the commit gets, known before it is made.
  const [who] = createRead(
    () => ({ root: current()?.root, tick: idTick(), git: gitTick() }),
    async (q) => (q.root ? await call<IdCheck>("git.identity.check", { root: q.root }) : null),
  );
  const author = () => {
    const w = who.error ? null : who.latest;
    return w && w.root === current()?.root ? w : null;
  };
  // The rules are asked while the message is written, a moment after the last key.
  const [found, setFound] = createSignal<{ of: string; ok: boolean; problems: Problem[] } | null>(
    null,
  );
  const asked = () => `${current()?.root ?? ""}\n${current()?.branch ?? ""}\n${message()}`;
  createEffect(() => {
    const of = asked();
    const root = current()?.root;
    const said = message().trim();
    if (!root || !said) return void setFound(null);
    const wait = setTimeout(() => {
      call<{ ok: boolean; problems: Problem[] }>("git.commit_validate", { root, message: said })
        .then((r) => of === asked() && setFound({ of, ...r }))
        // A rule file that cannot be read is told when committing.
        .catch(() => of === asked() && setFound(null));
    }, 300);
    onCleanup(() => clearTimeout(wait));
  });
  // Who can write a message here; the first one does unless another is picked.
  const [writers] = createRead(
    () => ({ root: current()?.root, set: commitAgent(), used: used() }),
    async (q) => (q.root ? await writersFor(q.root).catch((): Writer[] => []) : []),
  );
  const writer = () =>
    commitAgent() === NOBODY || writers.error ? undefined : writers.latest?.[0];
  const [writing, setWriting] = createSignal("");
  /** An agent writes the message from the staged files; what is there is its beginning. */
  const write = (r: Status, by: Writer) => {
    const before = message();
    return run("Writing a message…", async () => {
      setWriting(r.root);
      try {
        const d = await call<Drafted>(
          "ai.commit.draft",
          { root: r.root, agent: by.id, begun: before.trim() || undefined },
          300_000,
        );
        if (d.stopped) return;
        const now = d.message.trim();
        const use = () => setMessage(now);
        // Typed on, or another repository by now: what is there stays.
        if (current()?.root !== r.root) return;
        if (message() !== before) {
          notify({
            kind: "info",
            text: `${by.name} has a message: ${d.title}`,
            actions: [{ label: "Use it", run: use }],
          });
          return;
        }
        // Without the agent only the rules spoke: one's own words are better.
        if (d.summary_source !== "agent" && before.trim()) {
          if (d.note) notify({ kind: "error", text: d.note });
          return;
        }
        use();
        if (d.note) notify({ kind: "info", text: d.note });
        else if (before.trim())
          notify({
            kind: "info",
            text: "The message is written anew.",
            actions: [{ label: "Put mine back", run: () => setMessage(before) }],
          });
      } finally {
        setWriting("");
      }
    });
  };
  const waysToWrite = (r: Status, el: HTMLElement) => {
    const at = el.getBoundingClientRect();
    openContextMenu(
      at.left,
      at.bottom + 3,
      [
        ...(writers.latest ?? []).map((w) => ({
          label: `${message().trim() ? "Write anew" : "Write"} with ${w.name}`,
          run: () => void write(r, w),
        })),
        {
          label: message().trim()
            ? "Fit my words to the commit rules"
            : "Fill in from the commit rules",
          run: () => void draft(r),
        },
        "-",
        { label: "How messages are written…", run: () => openSettings("Agents") },
      ],
      { back: el, above: at.top - 3 },
    );
  };
  /** A first message from the branch, the staged files and the rules; own words stay in it. */
  const draft = (r: Status) => {
    const before = message();
    return run("Writing a message…", async () => {
      const d = await call<Drafted>(
        "ai.commit.draft",
        { root: r.root, summary: ownWords(before) || undefined },
        180_000,
      );
      // Typed on, or another repository by now: what is there stays.
      if (message() !== before || current()?.root !== r.root) return;
      const now = fitted(before, d);
      setMessage(now);
      if (before.trim() && before.trim() !== now)
        notify({
          kind: "info",
          text: "The message follows the rules now.",
          actions: [{ label: "Put mine back", run: () => setMessage(before) }],
        });
      else if (d.note) notify({ kind: "info", text: d.note });
    });
  };
  const canCommit = () => !busy() && !!message().trim() && (ready() > 0 || amend());
  const commit = (r: Status, andPush: boolean, confirm = false, sure = false): Promise<boolean> =>
    run(andPush ? "Committing and pushing…" : "Committing…", async () => {
      const amending = amend();
      const done = await call<Reply>("git.commit", {
        root: r.root,
        message: message().trim(),
        amend: amending,
        confirm,
        protected_ok: sure,
      });
      if (done.protected) {
        askProtected(r, "Commit", () => void commit(r, andPush, confirm, true));
        return;
      }
      if (done.confirm_required) {
        openPicker({
          title: "Change a commit that is already pushed?",
          placeholder: "Others may have it: the next push has to replace it",
          items: () => [
            {
              id: "go",
              label: "Amend it anyway",
              description: "can be undone from the notice",
              run: () => void commit(r, false, true, sure),
            },
          ],
        });
        return;
      }
      if (done.blocked) {
        const why = (done.problems ?? []).map((p) => p.message).filter(Boolean);
        throw new Error(`Not committed: ${why.join("; ") || "the commit rules refuse it"}`);
      }
      setMessage("");
      setAmend(false);
      notify({
        kind: "success",
        text: `${amending ? "Amended" : "Committed"} “${done.subject ?? ""}”.`,
        actions: done.seq
          ? [
              {
                label: "Undo",
                run: () =>
                  void run("", async () => {
                    await call("git.undo", { root: r.root, seq: done.seq });
                  }),
              },
            ]
          : undefined,
      });
      if (andPush) await push(r, sure);
    });

  return (
    <div class="home changes">
      <div class="scroll grow">
        <Rows
          each={repos.latest ?? []}
          by={(r) => r.root}
          fallback={
            <div class="view-empty">
              {repos.loading ? "Looking for changes…" : "Nothing changed and nothing to push."}
            </div>
          }
        >
          {(r) => (
            <section class="space">
              <div class="space-head" classList={{ on: current()?.root === r().root }}>
                <Show when={sources(r()).length}>
                  <input
                    type="checkbox"
                    aria-label="Stage all"
                    title="Stage all or none (not build output)"
                    checked={
                      sources(r()).length > 0 && sources(r()).every((f) => staged(f) === "all")
                    }
                    onChange={(e) => tick(e.currentTarget, r(), sources(r()))}
                  />
                </Show>
                <button
                  type="button"
                  class="space-toggle"
                  aria-expanded={isOpen(r().root)}
                  onClick={() => {
                    // The first click on another repository chooses it; the next folds it.
                    if (current()?.root === r().root || !isOpen(r().root)) fold(r().root);
                    setPicked(r().root);
                  }}
                >
                  <Icon name="chevron" size={12} class={isOpen(r().root) ? "" : "rot"} />
                  <Mid text={short(r().root)} class="strong" />
                  <Show when={!isOpen(r().root) && r().files.length}>
                    <span class="meta num">{r().files.length}</span>
                  </Show>
                </button>
                <button
                  type="button"
                  class="fbox-btn words change-branch"
                  title="Branches"
                  onClick={() => void openBranches(r().root)}
                >
                  <Icon name="branch" size={12} />
                  <span class="truncate">{r().branch ?? "no branch"}</span>
                </button>
                <button
                  type="button"
                  class="fbox-btn"
                  title="Branches and history"
                  aria-label={`Branches and history of ${r().root.split(/[\\/]/).pop()}`}
                  onClick={() => openView("git", { singleton: true, props: { root: r().root } })}
                >
                  <Icon name="commit" size={13} />
                </button>
                <Show when={r().ahead || !r().upstream}>
                  <button
                    type="button"
                    class="btn sm"
                    disabled={!!busy() || !!mayNot(r())}
                    title={mayNot(r()) ?? undefined}
                    onClick={() => void run("Pushing…", () => push(r()))}
                  >
                    {r().ahead ? `Push ${r().ahead}` : "Push"}
                  </button>
                </Show>
              </div>
              <HalfDoneAt root={r().root} />
              <Show when={isOpen(r().root)}>
                <Rows each={groupsOf(r().files)} by={(g) => g.id}>
                  {(g) => {
                    const key = `${r().root}|${g().id}`;
                    const first = g().id !== "build";
                    return (
                      <>
                        <div class="change-group">
                          <input
                            type="checkbox"
                            aria-label={`Stage ${g().title.toLowerCase()}`}
                            checked={g().files.every((f) => staged(f) === "all")}
                            ref={(el) => {
                              createRenderEffect(() => {
                                el.indeterminate =
                                  g().files.some((f) => staged(f) !== "none") &&
                                  !g().files.every((f) => staged(f) === "all");
                              });
                            }}
                            onChange={(e) => tick(e.currentTarget, r(), g().files)}
                          />
                          <button
                            type="button"
                            class="space-toggle"
                            aria-expanded={isOpen(key, first)}
                            onClick={() => fold(key, first)}
                          >
                            <Icon
                              name="chevron"
                              size={12}
                              class={isOpen(key, first) ? "" : "rot"}
                            />
                            <span>{g().title}</span>
                            <span class="num fg3">{g().files.length}</span>
                          </button>
                        </div>
                        <Show when={isOpen(key, first)}>
                          <Rows each={g().files} by={(f) => f.path}>
                            {(f) => (
                              // biome-ignore lint/a11y/noStaticElementInteractions: the row's menu repeats what its button and checkbox do
                              <div
                                class="row change-row"
                                onContextMenu={(e) => {
                                  e.preventDefault();
                                  openContextMenu(e.clientX, e.clientY, [
                                    {
                                      label: "Compare with HEAD",
                                      run: () => compareWithHead(r().root, f().path),
                                    },
                                    "-",
                                    {
                                      label: "Discard changes…",
                                      danger: true,
                                      run: () => void discard(r(), f()),
                                    },
                                  ]);
                                }}
                              >
                                <input
                                  type="checkbox"
                                  aria-label={`Stage ${f().path}`}
                                  checked={staged(f()) === "all"}
                                  ref={(el) => {
                                    createRenderEffect(() => {
                                      el.indeterminate = staged(f()) === "part";
                                    });
                                  }}
                                  onChange={(e) => tick(e.currentTarget, r(), [f()])}
                                />
                                <button
                                  type="button"
                                  class="change-name"
                                  title={f().path}
                                  onClick={() =>
                                    f().conflicted
                                      ? openConflicts(r().root, f().path)
                                      : compareWithHead(r().root, f().path)
                                  }
                                >
                                  <FileIcon kind={fileKind(f().path)} />
                                  <span class="truncate">{f().path.split("/").pop()}</span>
                                  <span class="meta truncate">
                                    {f().path.split("/").slice(0, -1).join("/")}
                                  </span>
                                </button>
                                <span
                                  class="change-mark"
                                  classList={{
                                    "s-danger": f().conflicted,
                                    "df-add":
                                      changeWord(f()) === "new" || changeWord(f()) === "added",
                                    "df-del": changeWord(f()) === "deleted",
                                    fg3: changeWord(f()) === "changed",
                                  }}
                                >
                                  {changeWord(f())}
                                </span>
                              </div>
                            )}
                          </Rows>
                        </Show>
                      </>
                    );
                  }}
                </Rows>
              </Show>
            </section>
          )}
        </Rows>
      </div>
      <Show when={current()}>
        {(r) => (
          <div class="commit-box">
            <textarea
              class="input commit-message"
              rows={Math.max(3, Math.min(10, message().split("\n").length))}
              placeholder={`Message for ${r().root.split(/[\\/]/).pop()}`}
              value={message()}
              onInput={(e) => setMessage(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && canCommit())
                  void commit(r(), false);
              }}
            />
            <Show when={message().trim() && found()?.problems.length}>
              <ul class="commit-says">
                <For each={found()?.problems}>
                  {(p) => (
                    <li>
                      <Icon
                        name="warning"
                        size={12}
                        class={p.level === "error" && !found()?.ok ? "s-danger" : "key-warn"}
                      />
                      <span>{p.message}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show when={author()}>
              {(a) => (
                <div class="commit-row">
                  <span
                    class="grow truncate"
                    classList={{ meta: a().ok, "key-warn": !a().ok }}
                    title={whoText(a().effective)}
                  >
                    {a().effective.email
                      ? `As ${whoText(a().effective)}`
                      : "Git has no name for your commits yet"}
                  </span>
                  <Show when={!a().ok}>
                    <button
                      type="button"
                      class="btn sm"
                      disabled={!!busy()}
                      title={a().expected ? `Commit as ${whoText(a().expected ?? {})}` : undefined}
                      onClick={() =>
                        a().expected
                          ? void run("", async () => {
                              await call("git.identity.apply", {
                                root: r().root,
                                identity: a().expected?.id,
                              });
                              setIdTick(idTick() + 1);
                            })
                          : openAccounts()
                      }
                    >
                      {a().expected ? `Use ${a().expected?.email}` : "Set it up…"}
                    </button>
                  </Show>
                </div>
              )}
            </Show>
            <div class="commit-row">
              <span class="meta grow truncate" role="status">
                {busy() ||
                  (ready()
                    ? `${ready()} ${ready() === 1 ? "file" : "files"} selected`
                    : "No files selected")}
              </span>
              <Show
                when={!writing()}
                fallback={
                  <button type="button" class="btn sm" onClick={() => void stopWriting(writing())}>
                    Stop
                  </button>
                }
              >
                <button
                  type="button"
                  class="btn ghost sm"
                  disabled={!!busy() || !ready()}
                  title={
                    writer()
                      ? `${writer()?.name} writes it from the selected files`
                      : message().trim()
                        ? "Fit your words to the commit rules"
                        : "Write a first message from the branch and the selected files"
                  }
                  onClick={() => {
                    const by = writer();
                    void (by ? write(r(), by) : draft(r()));
                  }}
                >
                  {!message().trim() ? "Draft" : writer() ? "Rewrite" : "Fit to rules"}
                </button>
                <Show when={writers.latest?.length}>
                  <button
                    type="button"
                    class="icon-btn commit-ways"
                    disabled={!!busy() || !ready()}
                    title="Other ways to write it"
                    aria-label="Other ways to write the message"
                    aria-haspopup="menu"
                    onClick={(e) => waysToWrite(r(), e.currentTarget)}
                  >
                    <Icon name="chevron" size={12} />
                  </button>
                </Show>
              </Show>
              <label
                class="commit-amend"
                title="Add to the last commit instead of making a new one"
              >
                <input
                  type="checkbox"
                  checked={amend()}
                  onChange={(e) => void setAmending(r(), e.currentTarget.checked)}
                />
                Amend
              </label>
            </div>
            <div class="commit-row end">
              <button
                type="button"
                class="btn sm"
                disabled={!canCommit() || amend()}
                onClick={() => void commit(r(), true)}
              >
                Commit and push
              </button>
              <button
                type="button"
                class="btn primary sm"
                disabled={!canCommit()}
                onClick={() => void commit(r(), false)}
              >
                {amend() ? "Amend" : "Commit"}
              </button>
            </div>
          </div>
        )}
      </Show>
    </div>
  );
}
