/**
 * The commit box under the changed files: for which project and branch, the
 * message (one's own or an agent's), and the next step. A message stays with
 * its project while one looks at another.
 */
import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { keysTick, type RepoAccess } from "../core/access";
import { commitAgent, used } from "../core/agentPrefs";
import { openAccounts, openSettings } from "../core/commands";
import { NOBODY, stopWriting, type Writer, writersFor } from "../core/commitAgent";
import { doingOf } from "../core/gitNews";
import { hint, nextStep, standing } from "../core/gitNext";
import { askProtected, pushNow, syncNow, takeStep } from "../core/gitSync";
import { type IdCheck, idTick, setIdTick, whoText } from "../core/identity";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { openWho } from "../core/whoMenu";
import { short } from "../editor/branches";
import type { Changed, Status } from "../editor/gitStatus";
import { gitTick } from "../editor/state";
import { Icon } from "../kit/icons";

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

const [drafts, setDrafts] = createSignal<Record<string, string>>({});
const messageOf = (root: string) => drafts()[root] ?? "";
const setMessage = (root: string, text: string) => setDrafts((all) => ({ ...all, [root]: text }));
const [amends, setAmends] = createSignal<Record<string, boolean>>({});
const amendOf = (root: string) => !!amends()[root];
const setAmend = (root: string, on: boolean) => setAmends((all) => ({ ...all, [root]: on }));

export type Run = (what: string, job: () => Promise<void>) => Promise<boolean>;

export function CommitBox(props: {
  at: Status;
  /** The projects one can turn to. */
  all: Status[];
  busy: string;
  run: Run;
  onPick: (root: string) => void;
  onTickAll: () => void;
}) {
  const r = () => props.at;
  const { run } = props;
  const message = () => messageOf(r().root);
  const amend = () => amendOf(r().root);
  const busy = () => props.busy || doingOf(r().root);
  const ready = () => r().files.filter((f) => staged(f) !== "none").length;
  // What the key may do is known before the push; asked quietly, and again when keys change.
  const [access] = createRead(
    () => ({ root: r().root, tick: keysTick() }),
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
  /** The last commit takes the ticked files and this message; its message is there to start from. */
  const setAmending = async (r: Status, on: boolean) => {
    setAmend(r.root, on);
    const last = await call<{ message: string }>("git.show", { root: r.root, context: 0 })
      .then((s) => s.message)
      .catch(() => "");
    if (on && !messageOf(r.root).trim()) setMessage(r.root, last);
    else if (!on && messageOf(r.root).trim() === last.trim()) setMessage(r.root, "");
  };
  // Whose name the commit gets, known before it is made.
  const [who] = createRead(
    () => ({ root: r().root, tick: idTick(), git: gitTick() }),
    async (q) => (q.root ? await call<IdCheck>("git.identity.check", { root: q.root }) : null),
  );
  const author = () => {
    const w = who.error ? null : who.latest;
    return w && w.root === r().root ? w : null;
  };
  // The rules are asked while the message is written, a moment after the last key.
  const [found, setFound] = createSignal<{ of: string; ok: boolean; problems: Problem[] } | null>(
    null,
  );
  const asked = () => `${r().root ?? ""}\n${r().branch ?? ""}\n${message()}`;
  createEffect(() => {
    const of = asked();
    const { root } = r();
    const said = message().trim();
    if (!said) return void setFound(null);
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
    () => ({ root: r().root, set: commitAgent(), used: used() }),
    async (q) => (q.root ? await writersFor(q.root).catch((): Writer[] => []) : []),
  );
  const writer = () =>
    commitAgent() === NOBODY || writers.error ? undefined : writers.latest?.[0];
  const [writing, setWriting] = createSignal("");
  /** An agent writes the message from the staged files; what is there is its beginning. */
  const write = (r: Status, by: Writer) => {
    const before = messageOf(r.root);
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
        const use = () => setMessage(r.root, now);
        // Typed on: what is there stays.
        if (messageOf(r.root) !== before) {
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
            actions: [{ label: "Put mine back", run: () => setMessage(r.root, before) }],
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
          label: `${messageOf(r.root).trim() ? "Write anew" : "Write"} with ${w.name}`,
          run: () => void write(r, w),
        })),
        {
          label: messageOf(r.root).trim()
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
    const before = messageOf(r.root);
    return run("Writing a message…", async () => {
      const d = await call<Drafted>(
        "ai.commit.draft",
        { root: r.root, summary: ownWords(before) || undefined },
        180_000,
      );
      // Typed on: what is there stays.
      if (messageOf(r.root) !== before) return;
      const now = fitted(before, d);
      setMessage(r.root, now);
      if (before.trim() && before.trim() !== now)
        notify({
          kind: "info",
          text: "The message follows the rules now.",
          actions: [{ label: "Put mine back", run: () => setMessage(r.root, before) }],
        });
      else if (d.note) notify({ kind: "info", text: d.note });
    });
  };
  const canCommit = () => !busy() && !!message().trim() && (ready() > 0 || amend());
  const commit = (r: Status, andPush: boolean, confirm = false, sure = false): Promise<boolean> => {
    let made = false;
    return run("Committing…", async () => {
      const amending = amendOf(r.root);
      const done = await call<Reply>("git.commit", {
        root: r.root,
        message: messageOf(r.root).trim(),
        amend: amending,
        confirm,
        protected_ok: sure,
      });
      if (done.protected) {
        askProtected(r.root, r.branch, "Commit", () => void commit(r, andPush, confirm, true));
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
      made = true;
      setMessage(r.root, "");
      setAmend(r.root, false);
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
    }).then(async (ok) => {
      if (!ok || !made || !andPush) return ok;
      // What is newer there comes first, as the button said.
      const s = await call<Status>("git.status", { root: r.root }).catch(() => r);
      return s.behind && !s.rewritten ? syncNow(r.root, sure) : pushNow(r.root, sure);
    });
  };

  const step = () => nextStep(r());
  /** Nothing is ticked and nothing written: the box offers what is left to do. */
  const done = () => !ready() && !amend() && !message().trim();
  const stuck = () => {
    const s = step();
    return s && s.do !== "pull" ? mayNot(r()) : null;
  };
  const line = () =>
    busy() ||
    hint(r(), {
      ticked: ready(),
      message: !!message().trim(),
      amend: amend(),
      mayNot: mayNot(r()),
    });
  const turnTo = (el: HTMLElement) => {
    const at = el.getBoundingClientRect();
    openContextMenu(
      at.left,
      at.bottom + 3,
      props.all.map((x) => ({
        label: short(x.root),
        meta: x.files.length ? `${x.files.length} changed` : undefined,
        about: `${x.branch ?? "no branch"}, ${standing(x)}`,
        checked: x.root === r().root,
        run: () => props.onPick(x.root),
      })),
      { back: el, above: at.top - 3 },
    );
  };

  return (
    <div class="commit-box">
      <div class="commit-row commit-line">
        <span class="grow" role="status">
          {line()}
        </span>
        <Show when={!busy() && !ready() && !amend() && r().files.some((f) => !f.conflicted)}>
          <button type="button" class="btn ghost sm" onClick={() => props.onTickAll()}>
            Tick all
          </button>
        </Show>
      </div>
      <div class="commit-frame">
        <div class="commit-in">
          <textarea
            class="commit-message"
            rows={Math.max(2, Math.min(10, message().split("\n").length))}
            placeholder={`What changed in ${short(r().root)}?`}
            aria-label={`Message for ${short(r().root)}`}
            value={message()}
            onInput={(e) => setMessage(r().root, e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && canCommit())
                void commit(r(), e.shiftKey && !amend());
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
          <div class="commit-foot">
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
                  !ready()
                    ? "Tick files first"
                    : writer()
                      ? `${writer()?.name} writes it from the ticked files`
                      : message().trim()
                        ? "Fit your words to the commit rules"
                        : "Write a first message from the branch and the ticked files"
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
            <span class="grow" />
            <Show
              when={done() && step()}
              fallback={
                <>
                  <button
                    type="button"
                    class="btn sm"
                    disabled={!canCommit() || amend() || r().remote === false || !r().branch}
                    title={
                      r().behind
                        ? "Commits, gets what is newer on the server, then pushes"
                        : "Commits, then pushes (Shift with the key of Commit)"
                    }
                    onClick={() => void commit(r(), true)}
                  >
                    {r().behind ? "Commit and sync" : "Commit and push"}
                  </button>
                  <button
                    type="button"
                    class="btn primary sm"
                    disabled={!canCommit()}
                    onClick={() => void commit(r(), false)}
                  >
                    {amend() ? "Amend" : "Commit"}
                  </button>
                </>
              }
            >
              {(s) => (
                <button
                  type="button"
                  class="btn primary sm"
                  disabled={!!busy() || !!stuck()}
                  title={stuck() ?? s().title}
                  onClick={() => takeStep(r().root, s().do)}
                >
                  {s().label}
                </button>
              )}
            </Show>
          </div>
        </div>
        <div class="commit-tray">
          <button
            type="button"
            class="pick commit-where"
            title={`You commit in ${r().root}`}
            aria-label={`Project: ${short(r().root)}`}
            aria-haspopup="menu"
            disabled={props.all.length < 2}
            onClick={(e) => turnTo(e.currentTarget)}
          >
            <Icon name="folder" size={13} />
            <span class="truncate strong">{short(r().root)}</span>
            <Icon name="branch" size={12} />
            <span class="truncate">{r().branch ?? "no branch"}</span>
            <Show when={props.all.length > 1}>
              <Icon name="chevron" size={12} />
            </Show>
          </button>
          <span class="grow" />
          <label class="commit-amend" title="Add to the last commit instead of making a new one">
            <input
              type="checkbox"
              checked={amend()}
              onChange={(e) => void setAmending(r(), e.currentTarget.checked)}
            />
            Amend
          </label>
        </div>
      </div>
      <Show when={author()}>
        {(a) => (
          <div class="commit-row commit-who">
            <button
              type="button"
              class="commit-as"
              classList={{ meta: a().ok, "key-warn": !a().ok }}
              title={`${whoText(a().effective)}\nClick to commit under another name`}
              aria-haspopup="menu"
              onClick={(e) => void openWho(r().root, e.currentTarget)}
            >
              <span class="truncate">
                {a().effective.email
                  ? `As ${whoText(a().effective)}`
                  : "Git has no name for your commits yet"}
              </span>
              <Icon name="chevron" size={12} />
            </button>
            <span class="grow" />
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
    </div>
  );
}
